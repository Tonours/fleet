//! The cockpit Journal: the `timeline` poll, its state and its panel.

use super::frame::Line;
use super::picture::seconds_clock;
use crate::board::model::Snapshot;
use crate::board::render::clean;
use crate::board::style::{Part, Tone, tone};
use crate::board::topic::thread_name;
use crate::time::parse_ms;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;
use tokio::task::JoinHandle;

pub const TIMELINE_EVERY_MS: u64 = 1_000;
pub const TIMELINE_DEADLINE_MS: u64 = 5_000;
/// Events kept on screen, and asked per page.
pub const KEPT: usize = 500;

pub type TimelineFuture = Pin<Box<dyn Future<Output = Result<Value, String>>>>;
/// One `timeline` call: the socket and its params.
pub type TimelineFn = Rc<dyn Fn(&Path, &Value) -> TimelineFuture>;

pub fn default_timeline() -> TimelineFn {
    Rc::new(|socket, params| {
        crate::board::run::call_daemon_within(socket, "timeline", params, TIMELINE_DEADLINE_MS)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at: String,
    pub kind: String,
    pub thread: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Event(Event),
    /// `... N earlier events not shown`.
    Skipped(i64),
}

#[derive(Default)]
struct Held {
    epoch: Option<String>,
    next: Option<i64>,
    entries: Vec<Entry>,
    /// Why the last call failed, until one succeeds.
    problem: Option<String>,
}

/// The Journal of one cockpit: its cursor, its events and its one call in flight.
pub struct Journal {
    call: TimelineFn,
    inflight: Cell<bool>,
    held: RefCell<Held>,
}

impl Journal {
    pub fn new(call: TimelineFn) -> Self {
        Self {
            call,
            inflight: Cell::new(false),
            held: RefCell::default(),
        }
    }

    /// Starts one call unless one is in flight; `done` runs once the reply is
    /// applied. The task is none when nothing was started.
    pub fn poll(
        self: &Rc<Self>,
        socket: PathBuf,
        done: impl Fn() + 'static,
    ) -> Option<JoinHandle<()>> {
        if self.inflight.replace(true) {
            return None;
        }
        let journal = self.clone();
        Some(tokio::task::spawn_local(async move {
            let params = journal.params();
            let asked = (journal.call)(&socket, &params);
            let reply = tokio::time::timeout(Duration::from_millis(TIMELINE_DEADLINE_MS), asked)
                .await
                .unwrap_or_else(|_| Err(format!("no timeline within {TIMELINE_DEADLINE_MS} ms")));
            journal.inflight.set(false);
            journal.apply(reply);
            done();
        }))
    }

    fn params(&self) -> Value {
        let held = self.held.borrow();
        let mut params = json!({ "limit": KEPT });
        if let Some(epoch) = &held.epoch {
            params["epoch"] = json!(epoch);
            params["after"] = json!(held.next.unwrap_or(0));
        }
        params
    }

    fn apply(&self, reply: Result<Value, String>) {
        let mut held = self.held.borrow_mut();
        let page = match reply.and_then(|value| parse(&value)) {
            Ok(page) => page,
            Err(problem) => {
                held.problem = Some(problem);
                return;
            }
        };
        let foreign = held
            .epoch
            .as_ref()
            .is_some_and(|epoch| *epoch != page.epoch);
        if page.reset || foreign {
            held.entries.clear();
        }
        held.problem = None;
        if page.skipped > 0 {
            held.entries.push(Entry::Skipped(page.skipped));
        }
        held.entries
            .extend(page.events.into_iter().map(Entry::Event));
        let mut over = held
            .entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Event(_)))
            .count()
            .saturating_sub(KEPT);
        let mut drop = 0;
        let mut evicted = 0;
        for entry in &held.entries {
            if over == 0 {
                break;
            }
            drop += 1;
            match entry {
                Entry::Event(_) => {
                    over -= 1;
                    evicted += 1;
                }
                Entry::Skipped(count) => evicted += count,
            }
        }
        held.entries.drain(..drop);
        if evicted > 0 {
            match held.entries.first_mut() {
                Some(Entry::Skipped(count)) => *count += evicted,
                _ => held.entries.insert(0, Entry::Skipped(evicted)),
            }
        }
        held.epoch = Some(page.epoch);
        held.next = page.next;
    }

    /// The panel lines: the title, then the newest `content` entries, newest
    /// last. When some do not fit, the first row counts every earlier event
    /// left out, so a skip never scrolls away.
    pub fn lines(&self, snapshot: Option<&Snapshot>, content: Option<usize>) -> Vec<Line> {
        let held = self.held.borrow();
        let title = if held.problem.is_some() {
            "Journal · stale"
        } else {
            "Journal"
        };
        let mut out = vec![Line::Title(vec![tone(Tone::Bold, title)])];
        let timezone = snapshot.map(|snapshot| snapshot.timezone.as_str());
        let entries = &held.entries;
        let room = content.unwrap_or(usize::MAX);
        let mut cut = entries.len().saturating_sub(room);
        if cut > 0 {
            cut = (cut + 1).min(entries.len());
            while matches!(entries.get(cut), Some(Entry::Skipped(_))) {
                cut += 1;
            }
        }
        let hidden: i64 = entries[..cut]
            .iter()
            .map(|entry| match entry {
                Entry::Skipped(count) => *count,
                Entry::Event(_) => 1,
            })
            .sum();
        let mut rows: Vec<Vec<Part>> = Vec::new();
        if cut > 0 {
            rows.push(skipped_row(hidden));
        }
        rows.extend(entries[cut..].iter().map(|entry| match entry {
            Entry::Skipped(count) => skipped_row(*count),
            Entry::Event(event) => event_row(event, snapshot, timezone),
        }));
        if rows.is_empty() {
            rows.push(vec![tone(
                Tone::Dim,
                match &held.problem {
                    Some(problem) => format!("journal: {}", clean(problem)),
                    None => "no event yet".to_string(),
                },
            )]);
        }
        out.extend(rows.into_iter().take(room).map(Line::Body));
        out
    }

    /// Recent retained events for one thread, newest first, with the heading when it fits.
    pub(super) fn thread_lines(&self, snapshot: &Snapshot, id: &str, room: usize) -> Vec<Line> {
        if room == 0 {
            return Vec::new();
        }
        let held = self.held.borrow();
        let title = if held.problem.is_some() {
            "Recent events · stale"
        } else {
            "Recent events"
        };
        let mut lines = Vec::new();
        if room > 1 {
            lines.push(Line::Title(vec![tone(Tone::Bold, title)]));
        }
        let clock = crate::board::render::clock(&snapshot.timezone);
        let mut events = held
            .entries
            .iter()
            .rev()
            .filter_map(|entry| match entry {
                Entry::Event(event) if event.thread.as_deref() == Some(id) => Some(event),
                _ => None,
            })
            .peekable();
        let event_room = room - lines.len();
        if events.peek().is_none() {
            let message = match (&held.epoch, &held.problem) {
                (_, Some(_)) => "Journal unavailable",
                (None, None) => "Waiting for first journal read",
                (Some(_), None) => "No recent events recorded for this thread",
            };
            lines.push(Line::Body(vec![tone(Tone::Dim, message)]));
        }
        let prefix = if room == 1 && held.problem.is_some() {
            "stale · "
        } else {
            ""
        };
        lines.extend(events.take(event_room).map(|event| {
            Line::Body(vec![
                tone(Tone::Dim, format!("{prefix}{}  ", clock.at(&event.at))),
                Part::Plain(clean(&event.text)),
            ])
        }));
        lines
    }

    /// Lines `lines` would use with all the room it wants.
    pub fn wanted(&self) -> usize {
        1 + self.held.borrow().entries.len().max(1)
    }
}

fn skipped_row(count: i64) -> Vec<Part> {
    vec![tone(
        Tone::Dim,
        format!("... {count} earlier events not shown"),
    )]
}

fn event_row(event: &Event, snapshot: Option<&Snapshot>, timezone: Option<&str>) -> Vec<Part> {
    let clock = parse_ms(&event.at)
        .map_or_else(|| "--:--:--".to_string(), |ms| seconds_clock(timezone, ms));
    let thread = event.thread.as_deref().map(|id| {
        snapshot
            .and_then(|snapshot| {
                snapshot
                    .threads
                    .items
                    .iter()
                    .chain(&snapshot.recent.items)
                    .chain(&snapshot.needs_you.kept.items)
                    .find(|thread| thread.id == id)
            })
            .map_or_else(|| clean(id), thread_name)
    });
    let mut text = format!("{clock} {:<8}", clean(&event.kind));
    if let Some(thread) = thread {
        text.push_str(&format!(" {thread}"));
    }
    text.push_str(&format!(" {}", clean(&event.text)));
    vec![Part::Plain(text)]
}

struct Page {
    epoch: String,
    events: Vec<Event>,
    next: Option<i64>,
    skipped: i64,
    reset: bool,
}

fn parse(value: &Value) -> Result<Page, String> {
    let bad = || "malformed timeline".to_string();
    let epoch = value["epoch"].as_str().ok_or_else(bad)?.to_string();
    let events = value["events"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|event| {
            Some(Event {
                at: event["at"].as_str()?.to_string(),
                kind: event["kind"].as_str()?.to_string(),
                thread: event["thread"].as_str().map(str::to_string),
                text: event["text"].as_str()?.to_string(),
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    Ok(Page {
        epoch,
        events,
        next: value["next"].as_i64(),
        skipped: value["skipped"].as_i64().unwrap_or(0),
        reset: value["reset"].as_bool().unwrap_or(false),
    })
}
