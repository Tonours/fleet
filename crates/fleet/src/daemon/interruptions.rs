//! Notifies the owner once of what needs them, a question escalated to them and
//! a ready PR, and tracks since when each pane is blocked for the board.

use super::call_guard::named_loop;
use super::notification_groups::{event_subject, question_subject};
use super::orders::left_to_read;
use super::panes::{PaneStateFn, PaneStatus};
use super::slack::quiet::zone_of;
use super::socket::CallError;
use super::tasks::{Done, spawn_eager};
use super::threads::cost::{DaySpend, day_spend};
use crate::harness::transcripts::{Budget, Homes};
use crate::json::sha256_hex;
use crate::runtime::{AgentStatus, PaneRuntime, Sound};
use crate::storage::db::{
    EventChanges, EventKind, NewEvent, ORDER_SUBJECT, OwnerEvent, ProposalStatus, QuestionFrom,
    QuestionRecord, ROUTINE_SUBJECT, SessionKind, SessionRecord, Storage, StorageError, ThreadKind,
    ThreadRecord, ThreadState, TicketRecord,
};
use crate::time::{iso_string, now_ms, parse_ms};
use regex::Regex;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::LazyLock;
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout_at};

const DEFAULT_SWEEP_MS: u64 = 60_000;
/// The wait between new PR events and the pass that shows them. A read of GitHub stores all
/// its events in one commit, so this only has to cover the thread link and the close that can
/// follow at once.
const SETTLE_MS: u64 = 2_000;
const MAX_BODY_CHARS: usize = 200;
const TITLE_CHARS: usize = 60;
const WAIT_MS: i64 = 15 * 60_000;
pub(super) const WINDOW_MS: i64 = 24 * 60 * 60_000;
const PANE_MS: i64 = 5 * 60_000;
const IDLE_MS: i64 = 30 * 60_000;
const STARTING_MS: i64 = 10 * 60_000;
const BUDGET_MS: i64 = 4 * 60 * 60_000;
const SPEND_EVERY_MS: i64 = 10 * 60_000;
/// How many of the requests that wait a phone hears of: the newest, so that a new one always rings.
const MAX_WAITING: usize = 100;

static BLANKS: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"[\s\p{Cc}]+").expect("valid pattern")
});

/// What the daily token alert needs: where the transcripts are, the local day and
/// the threshold; `0` turns it off.
pub struct SpendOptions {
    pub homes: Homes,
    pub timezone: String,
    pub threshold: u64,
    /// The bytes one folder's read may take; `Budget::default()` in the daemon.
    pub budget: Budget,
    /// The lock `thread-cost` reads transcripts under.
    pub lock: Rc<Mutex<()>>,
}

pub struct InterruptionsOptions {
    pub storage: Rc<Storage>,
    pub herdr: Rc<dyn PaneRuntime>,
    pub pane_state: PaneStateFn,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub sweep_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub spend: Option<SpendOptions>,
    pub has_interlocutor: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stuck {
    Blocked,
    Idle,
}

impl Stuck {
    fn of(event: &OwnerEvent) -> Self {
        if event.text("why") == "idle" {
            Self::Idle
        } else {
            Self::Blocked
        }
    }

    fn after(self) -> i64 {
        match self {
            Self::Blocked => PANE_MS,
            Self::Idle => IDLE_MS,
        }
    }
}

struct Seen {
    name: String,
    thread: Option<String>,
    read: bool,
    stuck: Option<Stuck>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Reads panes, tokens and deadlines, then shows everything pending.
    Sweep,
    /// Shows the subjects with a new PR event and leaves the rest to the sweep.
    PrEvents,
}

struct Item {
    operational: bool,
    pr_event: bool,
    key: String,
    subject: String,
    title: String,
    native_title: String,
    native_subtitle: String,
    body: String,
    sound: Sound,
    /// The PR a click on the native banner opens.
    link: Option<String>,
}

pub struct Interruptions {
    storage: Rc<Storage>,
    herdr: Rc<dyn PaneRuntime>,
    pane_state: PaneStateFn,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    sweep_ms: u64,
    now: Rc<dyn Fn() -> i64>,
    spend: Option<SpendOptions>,
    has_interlocutor: bool,
    spend_checked: Cell<Option<i64>>,
    spend_logged: RefCell<HashSet<String>>,
    stuck: RefCell<HashMap<String, (Stuck, i64)>>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
    /// The last delivery failed: only the timer retries it.
    failing: Cell<bool>,
}

fn one_line(text: &str) -> String {
    crate::config::schema::js_trim(&BLANKS.replace_all(text, " "))
        .chars()
        .take(MAX_BODY_CHARS)
        .collect()
}

pub fn create_interruptions(options: InterruptionsOptions) -> Rc<Interruptions> {
    Rc::new(Interruptions {
        storage: options.storage,
        herdr: options.herdr,
        pane_state: options.pane_state,
        log: options.log,
        on_fatal: options.on_fatal,
        sweep_ms: options.sweep_ms.unwrap_or(DEFAULT_SWEEP_MS),
        now: options.now.unwrap_or_else(|| Rc::new(now_ms)),
        spend: options.spend,
        has_interlocutor: options.has_interlocutor,
        spend_checked: Cell::new(None),
        spend_logged: RefCell::new(HashSet::new()),
        stuck: RefCell::new(HashMap::new()),
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
        failing: Cell::new(false),
    })
}

pub(crate) fn topic_root(
    storage: &Storage,
    thread: &ThreadRecord,
) -> Result<(ThreadRecord, Option<TicketRecord>), StorageError> {
    let root = match &thread.parent {
        Some(parent) if !storage.is_orphan(thread)? => storage.thread(parent)?,
        _ => None,
    }
    .unwrap_or_else(|| thread.clone());
    let ticket = storage.thread_ticket(&root.id)?;
    Ok((root, ticket))
}

pub(crate) fn topic_name(storage: &Storage, thread: &ThreadRecord) -> Result<String, StorageError> {
    let (root, ticket) = topic_root(storage, thread)?;
    Ok(match ticket {
        Some(ticket) => format!(
            "{} {}",
            ticket.identifier,
            ticket.title.chars().take(TITLE_CHARS).collect::<String>()
        ),
        None => root.slug,
    })
}

pub struct Selection {
    pub questions: Vec<QuestionRecord>,
    pub events: Vec<OwnerEvent>,
    /// Routine reports Slack has not taken, whatever their age, one per routine name and
    /// label, in insertion order. Never in `events`: their own queue, never a digest line.
    pub routine_reports: Vec<OwnerEvent>,
}

pub fn select(storage: &Storage, now: i64) -> Result<Selection, StorageError> {
    let since = iso_string(now - WINDOW_MS);
    let quiet = storage.desktop_quiet()?;
    let mut questions = storage.escalated_questions()?;
    let paused = storage.paused()?;
    for waiting in storage.waiting_questions(&since, &iso_string(now - WAIT_MS))? {
        if paused || !storage.question_retrying_in_decider(&waiting.id, waiting.opened)? {
            questions.push(waiting);
        }
    }
    if quiet {
        let mut incidents = Vec::new();
        for question in questions {
            if storage
                .question_chain(&question.id)?
                .as_deref()
                .is_some_and(super::attention::incident)
            {
                incidents.push(question);
            }
        }
        questions = incidents;
    }
    Ok(Selection {
        questions,
        events: storage
            .events_to_show(&since)?
            .into_iter()
            .filter(|event| !quiet || super::attention::operational(event))
            .filter(|event| !expired_report(event, now) && !is_routine_report(event))
            .collect(),
        routine_reports: storage.routine_reports_to_post()?,
    })
}

/// The requests that wait for the owner, by the rules of Slack for each kind and with the coordinated silence: the
/// questions, the proposals left to them, the effects whose outcome is unknown and the orders held for them. They come
/// in the order in which they reached the owner: an old question can have waited for the decider until now, or for its
/// quarter of an hour. Fleet does not keep when an effect got lost, so those always come last, as the newest.
///
/// Each one is an id of 16 hexadecimal digits that says nothing of the request. It stays the same while the request
/// waits, and changes when the owner has to be told again: a question asked again, an effect that got lost, an order
/// held for another reason.
pub fn waiting_for_owner(storage: &Storage, now: i64) -> Result<Vec<String>, StorageError> {
    let selection = select(storage, now)?;
    let quiet = storage.desktop_quiet()?;
    let mut waiting: Vec<(String, String)> = Vec::new();
    for question in selection.questions {
        let key = format!("question:{}:{}", question.id, question.opened);
        let at = question.escalated_at.unwrap_or_else(|| {
            let asked = parse_ms(&question.created_at).unwrap_or(now);
            iso_string(asked + WAIT_MS)
        });
        waiting.push((at, key));
    }
    for proposal in storage.owner_proposals()? {
        if proposal.status == ProposalStatus::Unknown {
            waiting.push((iso_string(now), format!("unknown:{}", proposal.id)));
        } else if !quiet {
            let at = proposal.decider_at.unwrap_or(proposal.created_at);
            waiting.push((at, format!("proposal:{}", proposal.id)));
        }
    }
    for event in selection.events {
        if event.kind == EventKind::Thread && event.subject.starts_with(ORDER_SUBJECT) {
            waiting.push((event.created_at, format!("event:{}", event.id)));
        }
    }
    waiting.sort_unstable();
    waiting.drain(..waiting.len().saturating_sub(MAX_WAITING));
    Ok(waiting
        .into_iter()
        .map(|(_, key)| sha256_hex(&key)[..16].to_string())
        .collect())
}

/// A report the routines' incident rule recorded.
pub fn is_routine_report(event: &OwnerEvent) -> bool {
    event.kind == EventKind::Report && event.subject.starts_with(ROUTINE_SUBJECT)
}

/// A report past its `expires` (milliseconds) is never sent: a PR recap is only true for a
/// while. A report already posted is not read from this list.
pub fn expired_report(event: &OwnerEvent, now: i64) -> bool {
    event.kind == EventKind::Report && event.body["expires"].as_i64().is_some_and(|at| now >= at)
}

fn event_item(event: &OwnerEvent, subject: String) -> Option<Item> {
    let body = &event.body;
    let pr = format!("PR #{} · {}", body["number"], event.text("repo"));
    let (title, text, sound) = match event.kind {
        EventKind::Approved => (
            format!("fleet: {pr} approved"),
            format!(
                "{} approved {}: {}",
                event.text("reviewer"),
                event.text("head"),
                event.text("url")
            ),
            Sound::Done,
        ),
        EventKind::Ready => (
            format!("fleet: {pr} ready for review{}", left_to_read(event)),
            format!("{}: {}", event.text("title"), event.text("url")),
            Sound::Done,
        ),
        EventKind::Feedback => {
            let items = body["items"].as_array().map_or(0, Vec::len)
                + usize::try_from(body["more"].as_u64().unwrap_or(0)).unwrap_or(0);
            let first = &body["items"][0];
            (
                format!("fleet: review feedback on {pr}"),
                if items > 1 {
                    format!("{items} new items: {}", event.text("url"))
                } else {
                    format!(
                        "{}: {}",
                        first["who"].as_str().unwrap_or_default(),
                        first["text"].as_str().unwrap_or_default()
                    )
                },
                Sound::Request,
            )
        }
        EventKind::Red => (
            format!("fleet: CI failed on {pr}"),
            match event.checks().join(", ") {
                checks if checks.is_empty() => event.text("url").to_string(),
                checks => checks,
            },
            Sound::Request,
        ),
        EventKind::Conflict => (
            format!("fleet: merge conflict on {pr}"),
            event.text("url").to_string(),
            Sound::Request,
        ),
        EventKind::Ended => (
            format!(
                "fleet: {pr} {}",
                if body["merged"].as_bool() == Some(true) {
                    "merged"
                } else {
                    "closed"
                }
            ),
            event.text("title").to_string(),
            Sound::Done,
        ),
        EventKind::Pane if Stuck::of(event) == Stuck::Idle => (
            format!("fleet: thread idle · {}", event.text("name")),
            format!(
                "Idle for over {} min while its thread is working",
                IDLE_MS / 60_000
            ),
            Sound::Request,
        ),
        EventKind::Pane => (
            format!("fleet: pane blocked · {}", event.text("name")),
            format!("Blocked for over {} min", PANE_MS / 60_000),
            Sound::Request,
        ),
        EventKind::Thread if event.text("why") == "order" => (
            format!("fleet: order waits for you · {}", event.text("slug")),
            event.text("error").to_string(),
            Sound::Request,
        ),
        EventKind::Thread => (
            format!("fleet: thread failed · {}", event.text("slug")),
            event.text("error").to_string(),
            Sound::Request,
        ),
        EventKind::Ticket => (
            format!(
                "fleet: ticket {} · {}",
                event.text("state"),
                event.text("identifier")
            ),
            event.text("title").to_string(),
            Sound::Request,
        ),
        EventKind::Budget => (
            format!("fleet: thread over budget · {}", event.text("slug")),
            format!("Its panes have run for over {} h", BUDGET_MS / 3_600_000),
            Sound::Request,
        ),
        EventKind::Spend => (
            format!(
                "fleet: thread over its daily tokens · {}",
                event.text("slug")
            ),
            format!(
                "{} fresh tokens today, threshold {}{}",
                body["tokens"].as_u64().unwrap_or(0),
                body["threshold"].as_u64().unwrap_or(0),
                if body["partial"].as_bool() == Some(true) {
                    " (partial read)"
                } else {
                    ""
                }
            ),
            Sound::Request,
        ),
        EventKind::Report => return None,
    };
    let (native_title, native_subtitle) = match event.kind {
        EventKind::Approved => ("✅ PR approved".to_string(), pr),
        EventKind::Ready => (format!("👀 Ready for review{}", left_to_read(event)), pr),
        EventKind::Feedback => ("💬 Review feedback".to_string(), pr),
        EventKind::Red => ("❌ CI failed".to_string(), pr),
        EventKind::Conflict => ("⚠️ Merge conflict".to_string(), pr),
        EventKind::Ended => (
            if body["merged"].as_bool() == Some(true) {
                "🎉 PR merged"
            } else {
                "📪 PR closed"
            }
            .to_string(),
            pr,
        ),
        EventKind::Pane => (
            if Stuck::of(event) == Stuck::Idle {
                "⏳ Thread idle"
            } else {
                "🚧 Pane blocked"
            }
            .to_string(),
            event.text("name").to_string(),
        ),
        EventKind::Thread if event.text("why") == "order" => (
            "✋ Order waits for you".to_string(),
            event.text("slug").to_string(),
        ),
        EventKind::Thread => (
            "❌ Thread failed".to_string(),
            event.text("slug").to_string(),
        ),
        EventKind::Ticket => (
            format!("⚠️ Ticket {}", event.text("state")),
            event.text("identifier").to_string(),
        ),
        EventKind::Budget => (
            "⏱️ Thread over budget".to_string(),
            event.text("slug").to_string(),
        ),
        EventKind::Spend => (
            "📈 Thread over its daily tokens".to_string(),
            event.text("slug").to_string(),
        ),
        EventKind::Report => return None,
    };
    Some(Item {
        operational: super::attention::operational(event),
        pr_event: event.kind.is_pr(),
        key: format!("event:{}", event.id),
        subject,
        title: one_line(&title),
        native_title: one_line(&native_title),
        native_subtitle: one_line(&native_subtitle),
        body: one_line(&text),
        sound,
        link: Some(event.text("url"))
            .filter(|url| {
                event.kind.is_pr()
                    && url.starts_with("https://")
                    && !url.contains(char::is_whitespace)
            })
            .map(str::to_string),
    })
}

impl Interruptions {
    fn asker_topic(&self, from: &QuestionFrom) -> Result<String, StorageError> {
        match from {
            QuestionFrom::Thread(id) => match self.storage.thread(id)? {
                Some(thread) => topic_name(&self.storage, &thread),
                None => self.storage.asker_label(from),
            },
            QuestionFrom::Agent(_) => self.storage.asker_label(from),
        }
    }

    fn items(&self, now: i64) -> Result<Vec<Item>, StorageError> {
        let selection = select(&self.storage, now)?;
        let mut found = Vec::new();
        for question in selection.questions {
            let topic = self.asker_topic(&question.from)?;
            found.push(Item {
                operational: self
                    .storage
                    .question_chain(&question.id)?
                    .as_deref()
                    .is_some_and(super::attention::incident),
                pr_event: false,
                key: format!("question:{}", question.id),
                subject: question_subject(&self.storage, &question.from)?,
                title: one_line(&format!("fleet: question for you · {}", topic)),
                native_title: "❓ Question for you".to_string(),
                native_subtitle: one_line(&topic),
                body: one_line(question.escalation.as_deref().unwrap_or(&question.text)),
                sound: Sound::Request,
                link: None,
            });
        }
        for question in self
            .storage
            .reminded_questions(&iso_string(now - WINDOW_MS))?
        {
            let topic = self.asker_topic(&question.from)?;
            found.push(Item {
                operational: self
                    .storage
                    .question_chain(&question.id)?
                    .as_deref()
                    .is_some_and(super::attention::incident),
                pr_event: false,
                key: format!("reminder:{}", question.id),
                subject: question_subject(&self.storage, &question.from)?,
                title: one_line(&format!("fleet: still waiting for you · {}", topic)),
                native_title: "⏰ Still waiting for you".to_string(),
                native_subtitle: one_line(&topic),
                body: one_line(question.escalation.as_deref().unwrap_or(&question.text)),
                sound: Sound::Request,
                link: None,
            });
        }
        for event in &selection.events {
            if let Some(item) = event_item(event, event_subject(&self.storage, event)?) {
                found.push(item);
            }
        }
        Ok(found)
    }

    async fn track_blocked(&self, now: i64) -> Result<HashMap<String, Seen>, StorageError> {
        let panes: HashMap<String, Seen> = self
            .storage
            .open_sessions()?
            .into_iter()
            .filter(|session| session.kind == SessionKind::Pane && session.agent_name.is_some())
            .map(|session| {
                let name = session.agent_name.clone().unwrap_or_default();
                (
                    session.id,
                    Seen {
                        name,
                        thread: session.thread,
                        read: false,
                        stuck: None,
                    },
                )
            })
            .collect();
        let mut seen = panes;
        self.stuck
            .borrow_mut()
            .retain(|id, _| seen.contains_key(id));
        let ids: Vec<String> = seen.keys().cloned().collect();
        let statuses =
            futures_util::future::join_all(ids.iter().map(|id| (self.pane_state)(id))).await;
        for (id, status) in ids.into_iter().zip(statuses) {
            let status = match status {
                Ok(status) => status,
                Err(CallError::Storage(error)) => return Err(error),
                Err(_) => continue,
            };
            let Some(pane) = seen.get_mut(&id) else {
                continue;
            };
            pane.read = true;
            pane.stuck = match status {
                PaneStatus::Agent(AgentStatus::Blocked) => Some(Stuck::Blocked),
                PaneStatus::Agent(AgentStatus::Idle | AgentStatus::Done)
                    if self.working(pane.thread.as_deref())? =>
                {
                    Some(Stuck::Idle)
                }
                _ => None,
            };
            match pane.stuck {
                Some(stuck) => {
                    let mut tracked = self.stuck.borrow_mut();
                    let entry = tracked.entry(id).or_insert((stuck, now));
                    if entry.0 != stuck {
                        *entry = (stuck, now);
                    }
                }
                None => {
                    self.stuck.borrow_mut().remove(&id);
                }
            }
        }
        Ok(seen)
    }

    fn working(&self, thread: Option<&str>) -> Result<bool, StorageError> {
        let Some(thread) = thread else {
            return Ok(false);
        };
        let working = self.storage.thread(thread)?.is_some_and(|thread| {
            thread.state == ThreadState::Working && thread.kind != ThreadKind::Discussion
        });
        // Fleet itself wakes the agent of an order, or holds the order.
        Ok(working && self.storage.open_order_of(thread)?.is_none())
    }

    /// The local day of `now`: its midnight in milliseconds and its date.
    fn local_day(spend: &SpendOptions, now: i64) -> Option<(i64, String)> {
        let local = jiff::Timestamp::from_millisecond(now)
            .ok()?
            .to_zoned(zone_of(&spend.timezone));
        let midnight = local.start_of_day().ok()?.timestamp().as_millisecond();
        Some((midnight, local.strftime("%Y-%m-%d").to_string()))
    }

    /// The `spend` events to raise: a thread whose fresh tokens since local midnight pass the
    /// threshold, once per local day. Runs at most every `SPEND_EVERY_MS`; the transcripts are
    /// read off the runtime thread, under the lock `thread-cost` shares.
    async fn spend_alerts(&self, now: i64) -> Result<Vec<NewEvent>, StorageError> {
        let Some(spend) = self.spend.as_ref().filter(|spend| spend.threshold > 0) else {
            return Ok(Vec::new());
        };
        if self
            .spend_checked
            .get()
            .is_some_and(|last| now - last < SPEND_EVERY_MS)
        {
            return Ok(Vec::new());
        }
        self.spend_checked.set(Some(now));
        let Some((midnight, day)) = Self::local_day(spend, now) else {
            return Ok(Vec::new());
        };
        self.spend_logged
            .borrow_mut()
            .retain(|subject| subject.ends_with(&day));
        let sessions = self.storage.pane_sessions_since(&iso_string(midnight))?;
        let mut open = HashMap::new();
        let mut seen = HashSet::new();
        for id in sessions
            .iter()
            .filter_map(|session| session.thread.as_deref())
        {
            if !seen.insert(id)
                || self
                    .storage
                    .has_event(EventKind::Spend, &format!("{id}:{day}"))?
            {
                continue;
            }
            if let Some(thread) = self.storage.thread(id)?.filter(|thread| {
                !matches!(thread.state, ThreadState::Resolved | ThreadState::Failed)
                    && thread.kind != ThreadKind::Discussion
            }) {
                open.insert(id.to_string(), thread);
            }
        }
        let mut folders: std::collections::BTreeMap<String, Vec<SessionRecord>> =
            std::collections::BTreeMap::new();
        for session in sessions {
            if let Some(cwd) = session.cwd.clone() {
                folders.entry(cwd).or_default().push(session);
            }
        }
        let mut measured: std::collections::BTreeMap<String, DaySpend> =
            std::collections::BTreeMap::new();
        for group in folders.into_values() {
            let wanted = group.iter().any(|session| {
                session
                    .thread
                    .as_ref()
                    .is_some_and(|id| open.contains_key(id))
            });
            if !wanted {
                continue;
            }
            let covered: Vec<String> = group
                .iter()
                .filter_map(|session| session.thread.clone())
                .collect();
            let read = {
                let _held = spend.lock.lock().await;
                let homes = spend.homes.clone();
                let budget = spend.budget.clone();
                tokio::task::spawn_blocking(move || {
                    day_spend(&group, now, midnight, &homes, &budget)
                })
                .await
            };
            match read {
                Ok(read) => {
                    for (id, spent) in read {
                        let total = measured.entry(id).or_default();
                        total.tokens += spent.tokens;
                        total.partial |= spent.partial;
                    }
                }
                Err(error) => {
                    (self.log)(&format!("interruptions: spend read failed: {error}"));
                    for id in covered {
                        measured.entry(id).or_default().partial = true;
                    }
                }
            }
        }
        let mut raised = Vec::new();
        for (id, spent) in measured {
            let Some(thread) = open.get(&id) else {
                continue;
            };
            let subject = format!("{id}:{day}");
            if spent.tokens <= spend.threshold {
                if spent.partial && self.spend_logged.borrow_mut().insert(subject) {
                    (self.log)(&format!(
                        "interruptions: spend of {} not fully read, {} fresh tokens seen",
                        thread.slug, spent.tokens
                    ));
                }
                continue;
            }
            raised.push(NewEvent {
                kind: EventKind::Spend,
                subject,
                body: json!({
                    "slug": thread.slug,
                    "project": thread.project,
                    "tokens": spent.tokens,
                    "threshold": spend.threshold,
                    "day": day,
                    "partial": spent.partial,
                }),
                thread: Some(id),
            });
        }
        Ok(raised)
    }

    fn produce(
        &self,
        now: i64,
        panes: &HashMap<String, Seen>,
        spent: Vec<NewEvent>,
    ) -> Result<(), StorageError> {
        let mut changes = EventChanges::default();
        changes.events.extend(spent);
        let mut kept = HashSet::new();
        for event in self.storage.open_events()? {
            let outcome = match event.kind {
                EventKind::Pane => match panes.get(&event.subject) {
                    None => Some("Session ended".to_string()),
                    Some(_)
                        if Stuck::of(&event) == Stuck::Idle
                            && !self.working(event.thread.as_deref())? =>
                    {
                        Some("No longer idle".to_string())
                    }
                    Some(pane) if pane.read && pane.stuck != Some(Stuck::of(&event)) => {
                        Some(match Stuck::of(&event) {
                            Stuck::Blocked => "Unblocked".to_string(),
                            Stuck::Idle => "No longer idle".to_string(),
                        })
                    }
                    Some(_) => None,
                },
                EventKind::Thread if event.subject.starts_with(ORDER_SUBJECT) => None,
                EventKind::Thread => match self.storage.thread(&event.subject)? {
                    None => Some("Thread gone".to_string()),
                    Some(thread) if thread.state != ThreadState::Failed => {
                        Some(format!("Thread {}", thread.state))
                    }
                    Some(_) => None,
                },
                EventKind::Budget => match self.storage.thread(&event.subject)? {
                    None => Some("Thread gone".to_string()),
                    Some(thread)
                        if matches!(thread.state, ThreadState::Resolved | ThreadState::Failed) =>
                    {
                        Some(format!("Thread {}", thread.state))
                    }
                    Some(_) => None,
                },
                EventKind::Spend => match event
                    .thread
                    .as_deref()
                    .map(|id| self.storage.thread(id))
                    .transpose()?
                    .flatten()
                {
                    None => Some("Thread gone".to_string()),
                    Some(thread)
                        if matches!(thread.state, ThreadState::Resolved | ThreadState::Failed) =>
                    {
                        Some(format!("Thread {}", thread.state))
                    }
                    Some(_)
                        if self
                            .spend
                            .as_ref()
                            .and_then(|spend| Self::local_day(spend, now))
                            .is_some_and(|(_, today)| event.text("day") < today.as_str()) =>
                    {
                        Some("Day ended".to_string())
                    }
                    Some(_) => None,
                },
                EventKind::Ticket => match self.storage.ticket(&event.subject)? {
                    None => Some("Ticket gone".to_string()),
                    Some(ticket) if ticket.state.as_str() != event.text("state") => {
                        Some(format!("Ticket {}", ticket.state))
                    }
                    Some(_) => None,
                },
                _ => None,
            };
            match outcome {
                Some(outcome) => changes.closes.push((event.id, outcome)),
                None => {
                    kept.insert((event.kind, event.subject));
                }
            }
        }
        for (id, (stuck, since)) in self.stuck.borrow().iter() {
            let Some(pane) = panes.get(id).filter(|_| now - since >= stuck.after()) else {
                continue;
            };
            if *stuck == Stuck::Idle && !self.working(pane.thread.as_deref())? {
                continue;
            }
            let thread = match &pane.thread {
                Some(thread) => self.storage.thread(thread)?.map(|thread| thread.slug),
                None => None,
            };
            changes.events.push(NewEvent {
                kind: EventKind::Pane,
                subject: id.clone(),
                body: match stuck {
                    Stuck::Blocked => json!({ "name": pane.name, "thread": thread }),
                    Stuck::Idle => json!({ "name": pane.name, "thread": thread, "why": "idle" }),
                },
                thread: pane.thread.clone(),
            });
        }
        let since = iso_string(now - WINDOW_MS);
        if !self.has_interlocutor {
            for thread in self.storage.failed_threads(&since)? {
                changes.events.push(NewEvent {
                    kind: EventKind::Thread,
                    subject: thread.id.clone(),
                    body: json!({
                        "slug": thread.slug,
                        "project": thread.project,
                        "error": thread.error,
                    }),
                    thread: Some(thread.id),
                });
            }
        }
        for thread in self
            .storage
            .threads_over_budget(&iso_string(now), BUDGET_MS)?
        {
            changes.events.push(NewEvent {
                kind: EventKind::Budget,
                subject: thread.id.clone(),
                body: json!({
                    "slug": thread.slug,
                    "project": thread.project,
                    "hours": BUDGET_MS / 3_600_000,
                }),
                thread: Some(thread.id),
            });
        }
        for ticket in self
            .storage
            .stuck_tickets(&since, &iso_string(now - STARTING_MS))?
        {
            changes.events.push(NewEvent {
                kind: EventKind::Ticket,
                subject: ticket.id,
                body: json!({
                    "identifier": ticket.identifier,
                    "title": ticket.title,
                    "url": ticket.url,
                    "state": ticket.state.as_str(),
                    "note": ticket.note,
                }),
                thread: None,
            });
        }
        changes
            .events
            .retain(|event| !kept.contains(&(event.kind, event.subject.clone())));
        if !changes.closes.is_empty() || !changes.events.is_empty() {
            self.storage.apply_events(&changes, &iso_string(now))?;
        }
        Ok(())
    }

    async fn run(&self, pass: Pass) -> Result<(), StorageError> {
        let now = (self.now)();
        if pass == Pass::Sweep {
            self.failing.set(false);
            super::attention::check_watches(
                &self.storage,
                self.herdr.as_ref(),
                self.now.as_ref(),
                &self.stopped,
            )
            .await?;
            let seen = self.track_blocked(now).await?;
            let spent = self.spend_alerts(now).await?;
            self.produce(now, &seen, spent)?;
        }
        let mut pending = Vec::new();
        for item in self.items(now)? {
            if !self.storage.interrupted(&item.key)? {
                pending.push(item);
            }
        }
        let mut groups: Vec<Vec<Item>> = Vec::new();
        let mut positions = HashMap::new();
        for item in pending {
            let index = *positions.entry(item.subject.clone()).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[index].push(item);
        }
        if pass == Pass::PrEvents {
            groups.retain(|group| group.iter().any(|item| item.pr_event));
        }
        let mut groups = groups.into_iter();
        while let Some(mut group) = groups.next() {
            if self.storage.desktop_quiet()? {
                group.retain(|item| item.operational);
                if group.is_empty() {
                    continue;
                }
            }
            if self.stopped.get() {
                return Ok(());
            }
            let first = &group[0];
            let title = if group.len() == 1 {
                first.title.clone()
            } else {
                format!("fleet: {} updates", group.len())
            };
            let body = if group.len() == 1 {
                first.body.clone()
            } else {
                one_line(
                    &group
                        .iter()
                        .map(|item| {
                            format!(
                                "{}: {}",
                                item.title.strip_prefix("fleet: ").unwrap_or(&item.title),
                                item.body
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" · "),
                )
            };
            let sound = if group.iter().any(|item| item.sound == Sound::Request) {
                Sound::Request
            } else {
                Sound::Done
            };
            let (native_title, native_subtitle) = if group.len() == 1 {
                (first.native_title.clone(), first.native_subtitle.as_str())
            } else {
                let subtitle = if group
                    .iter()
                    .all(|item| item.native_subtitle == first.native_subtitle)
                {
                    first.native_subtitle.as_str()
                } else {
                    ""
                };
                (format!("📬 {} updates", group.len()), subtitle)
            };
            // A click opens a PR only when the whole group is about that one PR.
            let link = first
                .link
                .as_deref()
                .filter(|link| group.iter().all(|item| item.link.as_deref() == Some(*link)));
            if let Err(error) = self
                .herdr
                .notification_show_with_heading(
                    &title,
                    &body,
                    sound,
                    Some((&native_title, native_subtitle)),
                    link,
                )
                .await
            {
                self.failing.set(true);
                let quiet = self.storage.desktop_quiet()?;
                let remaining = group
                    .into_iter()
                    .chain(groups.flatten())
                    .filter(|item| !quiet || item.operational)
                    .count();
                if remaining == 0 {
                    (self.log)(&format!(
                        "interruptions: delivery failed, now muted: {}",
                        error.message
                    ));
                    return Ok(());
                }
                (self.log)(&format!(
                    "interruptions: {} not shown, retried next sweep: {}",
                    remaining, error.message
                ));
                return Ok(());
            }
            self.storage.record_interruptions(
                &group
                    .iter()
                    .map(|item| item.key.as_str())
                    .collect::<Vec<_>>(),
                &iso_string(now),
            )?;
        }
        Ok(())
    }

    /// One sweep at a time: a call during a sweep waits for it.
    pub async fn sweep(self: &Rc<Self>) {
        self.pass(Pass::Sweep).await;
    }

    async fn pass(self: &Rc<Self>, pass: Pass) {
        let existing = self.inflight.borrow().clone();
        let done = match existing {
            Some(done) => done,
            None => {
                let this = Rc::clone(self);
                let done = spawn_eager(async move {
                    if let Err(error) = this.run(pass).await {
                        this.stopped.set(true);
                        (this.on_fatal)(&error);
                    }
                    *this.inflight.borrow_mut() = None;
                });
                if !done.is_done() {
                    *self.inflight.borrow_mut() = Some(done.clone());
                }
                done
            }
        };
        done.wait().await;
    }

    pub fn blocked_since(&self, session: &str) -> Option<i64> {
        match self.stuck.borrow().get(session) {
            Some((Stuck::Blocked, since)) => Some(*since),
            _ => None,
        }
    }

    /// Waits for new PR events and for `SETTLE_MS` after them; never ends while deliveries fail.
    async fn pr_events_settled(&self) {
        loop {
            self.storage.pr_events_stored().await;
            tokio::time::sleep(Duration::from_millis(SETTLE_MS)).await;
            if !self.failing.get() {
                return;
            }
        }
    }

    pub fn start(self: &Rc<Self>) {
        let this = Rc::clone(self);
        let mut task: Pin<Box<dyn Future<Output = ()>>> = Box::pin(async move {
            loop {
                this.sweep().await;
                if this.stopped.get() {
                    return;
                }
                let due = Instant::now() + Duration::from_millis(this.sweep_ms);
                while timeout_at(due, this.pr_events_settled()).await.is_ok() {
                    this.pass(Pass::PrEvents).await;
                    if this.stopped.get() {
                        return;
                    }
                }
            }
        });
        // TS `loop()` calls `run()` at once: the first sweep starts before
        // `start` returns.
        let mut context = Context::from_waker(Waker::noop());
        if task.as_mut().poll(&mut context).is_pending() {
            *self.timer.borrow_mut() =
                Some(tokio::task::spawn_local(named_loop("interruptions", task)));
        }
    }

    pub async fn stop(&self) {
        self.stopped.set(true);
        if let Some(handle) = self.timer.borrow_mut().take() {
            handle.abort();
        }
        let pending = self.inflight.borrow().clone();
        if let Some(done) = pending {
            done.wait().await;
        }
    }
}
