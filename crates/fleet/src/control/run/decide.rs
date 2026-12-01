//! The cockpit's decisions: the You list, an item's detail and the prompts
//! that decide it. Every call leaves through [`Control::send`], which refuses
//! a write when the last good snapshot is older than `STALE_MS`.

use super::inbox::{self, Inbox};
use super::{Control, FETCH_DEADLINE_MS, State, size_of};
use crate::board::detail::{
    DetailOptions, exact, overflows, render_detail, render_question_choices, wrap,
};
use crate::board::keys::{
    Call, DetailScreen, Entry, EntryKind, Frame, Prompt, Screen, View, clamp, footer, initial_view,
    is_down, is_end, is_up, land, mark_read, press, sync, window_size,
};
use crate::board::model::{BoardItem, Question, Snapshot};
use crate::board::render::{need_entries, need_fact};
use crate::board::run::{Gate, NOT_STARTED};
use crate::board::style::{Part, Tone, plain, shown, tone, visible};
use crate::control::picture::STALE_MS;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::time::Instant;

const LIST_FOOTER: &str = "enter decide · j/k move · q back";
const OUTGOING_FOOTER: &str = "↑/↓/space/G scroll · q back";
const LONG_WAIT: &str = "no answer from the daemon yet; the request is still open";

struct Cache {
    item: Rc<BoardItem>,
    width: i64,
    timezone: String,
    lines: Vec<Vec<Part>>,
    layout: i64,
    broken: bool,
    choices: Vec<usize>,
}

/// What the decision screens remember; `view` is `None` on the cockpit.
#[derive(Default)]
pub(super) struct Desk {
    view: Option<View>,
    cache: Option<Cache>,
    layouts: i64,
    /// The first row of the whole outgoing text while `v` shows it.
    outgoing: Option<usize>,
    /// A call is in flight: at most one at a time.
    calling: bool,
    inbox: Option<Inbox>,
    replies: std::collections::VecDeque<Question>,
}

/// The rows to draw and the frame to credit as read once they are written.
pub(super) struct Drawn {
    pub rows: Vec<Vec<Part>>,
    pub credit: Option<Frame>,
}

impl Desk {
    fn detail_lines(&mut self, timezone: &str, width: i64) {
        let Some(View {
            screen: Screen::Detail(screen),
            ..
        }) = &self.view
        else {
            return;
        };
        let item = screen.item.clone();
        let current = self.cache.as_ref().is_some_and(|cache| {
            Rc::ptr_eq(&cache.item, &item) && cache.width == width && cache.timezone == timezone
        });
        if current {
            return;
        }
        let options = DetailOptions {
            width,
            timezone: timezone.to_string(),
        };
        let result = match (&*item, &self.inbox) {
            (BoardItem::Question { question }, Some(_)) => {
                render_question_choices(question, &options)
                    .map(|layout| (layout.rows, layout.choices))
            }
            _ => render_detail(&item, &options).map(|lines| (lines, Vec::new())),
        };
        let (lines, choices, broken) = match result {
            Ok((lines, choices)) => {
                let broken = overflows(&lines, width);
                (lines, choices, broken)
            }
            Err(error) => (
                vec![vec![Part::Plain(format!(
                    "fleet control: cannot draw the item: {}",
                    visible(&error.to_string())
                ))]],
                Vec::new(),
                true,
            ),
        };
        self.layouts += 1;
        self.cache = Some(Cache {
            item,
            width,
            timezone: timezone.to_string(),
            lines,
            layout: self.layouts,
            broken,
            choices,
        });
    }

    fn frame(&mut self, snapshot: &Snapshot, columns: usize, rows: usize) -> Frame {
        let width = columns as i64;
        self.detail_lines(&snapshot.timezone, width);
        let detail = match self.view.as_ref().map(|view| &view.screen) {
            Some(Screen::Detail(_)) => self.cache.as_ref(),
            _ => None,
        };
        Frame {
            entries: self.entries(snapshot),
            lines: detail.map_or(0, |cache| cache.lines.len() as i64),
            rows: rows as i64,
            width,
            layout: detail.map_or(0, |cache| cache.layout),
            broken: detail.is_some_and(|cache| cache.broken),
            hidden: None,
            default_action: self
                .inbox
                .as_ref()
                .zip(self.view.as_ref())
                .and_then(|(inbox, view)| inbox.default_action(view)),
        }
    }

    fn entries(&self, snapshot: &Snapshot) -> Vec<Entry> {
        if self.inbox.is_some() {
            inbox::entries(snapshot)
        } else {
            need_entries(snapshot)
        }
    }

    fn close(&mut self) {
        self.view = None;
        self.outgoing = None;
        self.inbox = None;
    }

    fn remember(&mut self, question: &Question) {
        self.replies.retain(|previous| previous.id != question.id);
        self.replies.push_front(question.clone());
        self.replies.truncate(inbox::RECENT_REPLIES);
    }

    /// The whole outgoing text of the Confirm on screen, when its line cut it.
    fn full(&self) -> Option<String> {
        match &self.view.as_ref()?.screen {
            Screen::Detail(screen) => match &screen.prompt {
                Some(Prompt::Confirm { full, .. }) => full.clone(),
                _ => None,
            },
            Screen::List(_) => None,
        }
    }
}

fn entry_row(snapshot: &Snapshot, entry: &Entry, selected: bool) -> Vec<Part> {
    if entry.kind == EntryKind::More {
        return vec![tone(Tone::Dim, format!("  {}", entry.name))];
    }
    let word = match entry.kind {
        EntryKind::Question => "question",
        EntryKind::Proposal => "proposal",
        EntryKind::Unknown => "unknown",
        EntryKind::Blocked => "blocked",
        _ => "trust",
    };
    let (fact, age) = need_fact(snapshot, entry);
    let id = if entry.kind == EntryKind::Trust {
        String::new()
    } else {
        format!(" {}", entry.id)
    };
    let mut row = vec![
        Part::Plain(if selected { "> " } else { "  " }.to_string()),
        tone(Tone::Alert, format!("{word:<8}")),
        Part::Plain(format!("{id} · {}", entry.name)),
    ];
    if !fact.is_empty() {
        row.push(Part::Plain(format!(" · {fact}")));
    }
    row.extend(age.map(|age| tone(Tone::Dim, format!(" {age}"))));
    row
}

/// The You list: the window follows the cursor with no state of its own.
fn list_rows(
    snapshot: &Snapshot,
    frame: &Frame,
    cursor: usize,
    status: Option<&str>,
    replies: Option<&std::collections::VecDeque<Question>>,
) -> Vec<Vec<Part>> {
    let rows = frame.rows.max(1) as usize;
    let history = replies.map_or_else(Vec::new, |replies| inbox::history(snapshot, replies, rows));
    let in_inbox = replies.is_some();
    let header = in_inbox && rows >= 3;
    let room = rows
        .saturating_sub(1 + usize::from(header) + history.len())
        .max(1);
    let top = cursor.saturating_sub(room - 1);
    let mut out: Vec<Vec<Part>> = if frame.entries.is_empty() {
        let empty = if in_inbox {
            "No questions waiting for you."
        } else {
            "Nothing needs you."
        };
        vec![vec![tone(Tone::Dim, empty)]]
    } else {
        frame
            .entries
            .iter()
            .enumerate()
            .skip(top)
            .take(room)
            .map(|(at, entry)| shown(&entry_row(snapshot, entry, at == cursor), frame.width))
            .collect()
    };
    out.resize(room, Vec::new());
    if header {
        out.insert(
            0,
            shown(
                &[
                    tone(Tone::Title, "Inbox"),
                    tone(Tone::Dim, " · Questions waiting for you"),
                ],
                frame.width,
            ),
        );
    }
    out.extend(history.iter().map(|row| shown(row, frame.width)));
    let hints = if in_inbox {
        "enter open question · j/k move · esc back"
    } else {
        LIST_FOOTER
    };
    out.push(shown(
        &[tone(Tone::Dim, status.unwrap_or(hints))],
        frame.width,
    ));
    out
}

fn outgoing_rows(full: &str, offset: &mut usize, frame: &Frame) -> Vec<Vec<Part>> {
    let rows = frame.rows.max(1) as usize;
    let room = rows.saturating_sub(1).max(1);
    let lines = wrap(&exact(full), frame.width);
    *offset = (*offset).min(lines.len().saturating_sub(room));
    let mut out: Vec<Vec<Part>> = lines
        .iter()
        .skip(*offset)
        .take(room)
        .map(|line| vec![Part::Plain(line.clone())])
        .collect();
    out.resize(room, Vec::new());
    out.push(vec![tone(Tone::Dim, OUTGOING_FOOTER)]);
    out
}

fn detail_rows(desk: &Desk, screen: &DetailScreen, frame: &Frame) -> (Vec<Vec<Part>>, bool) {
    let view = desk.view.as_ref().expect("a detail has a view");
    let rows = frame.rows.max(1) as usize;
    let mut bottom = footer(view, frame);
    let selected = desk.inbox.as_ref().and_then(|inbox| inbox.choice(screen));
    if selected.is_some() {
        bottom.answer = Some(String::new());
    }
    let window = window_size(view, frame);
    let body: Vec<Vec<Part>> = desk
        .cache
        .as_ref()
        .map(|cache| {
            let marked = selected.and_then(|index| cache.choices.get(index)).copied();
            cache
                .lines
                .iter()
                .enumerate()
                .skip(screen.offset.max(0) as usize)
                .take(window.max(0) as usize)
                .map(|(index, row)| {
                    if marked == Some(index) {
                        let label = plain(row);
                        let marked = format!("›{}", label.strip_prefix(' ').unwrap_or(&label));
                        shown(&[tone(Tone::Lit, marked)], frame.width)
                    } else {
                        row.clone()
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let action = wrap(&bottom.action, frame.width);
    let mut tail = vec![bottom.position];
    tail.extend(bottom.answer);
    tail.extend(action.iter().cloned());
    if body.len() + tail.len() > rows {
        let rows = action
            .iter()
            .take(rows)
            .map(|text| vec![Part::Plain(text.clone())])
            .collect();
        return (rows, false);
    }
    let mut all = body;
    all.resize(rows - tail.len(), Vec::new());
    all.extend(tail.iter().map(|text| vec![Part::Plain(text.clone())]));
    (all, true)
}

/// The decision screen to draw, if one is open.
pub(super) fn picture(
    desk: &mut Desk,
    snapshot: Option<&Snapshot>,
    columns: usize,
    rows: usize,
) -> Option<Drawn> {
    let snapshot = snapshot?;
    let view = desk.view.clone()?;
    let frame = desk.frame(snapshot, columns, rows);
    let view = clamp(&view, &frame);
    desk.view = Some(view.clone());
    if let Some(full) = desk.full().filter(|_| desk.outgoing.is_some()) {
        let mut offset = desk.outgoing.unwrap_or(0);
        let drawn = outgoing_rows(&full, &mut offset, &frame);
        desk.outgoing = Some(offset);
        return Some(Drawn {
            rows: drawn,
            credit: None,
        });
    }
    desk.outgoing = None;
    Some(match &view.screen {
        Screen::Detail(screen) => {
            let (rows, whole) = detail_rows(desk, screen, &frame);
            Drawn {
                rows,
                credit: whole.then_some(frame),
            }
        }
        Screen::List(screen) => Drawn {
            rows: list_rows(
                snapshot,
                &frame,
                screen.cursor,
                view.status.as_deref(),
                desk.inbox.as_ref().map(|_| &desk.replies),
            ),
            credit: None,
        },
    })
}

/// A new snapshot landed: keep the cursor on its entry.
pub(super) fn landed(state: &mut State) {
    let Some(snapshot) = &state.snapshot else {
        return;
    };
    if let Some(view) = &state.desk.view {
        state.desk.view = Some(sync(view, &state.desk.entries(snapshot)));
    }
}

/// The size changed: a frame credited before may have been cut.
pub(super) fn resized(state: &mut State) {
    if let Some(View {
        screen: Screen::Detail(screen),
        ..
    }) = &mut state.desk.view
    {
        screen.read = None;
    }
}

fn scroll(offset: usize, key: &str, rows: usize) -> usize {
    if is_up(key) {
        offset.saturating_sub(1)
    } else if is_down(key) {
        offset + 1
    } else if key == " " {
        offset + rows
    } else if key == "G" || is_end(key) {
        usize::MAX / 2
    } else {
        offset
    }
}

impl Control {
    /// Enter on the cockpit opens the You list for all owner actions.
    pub(super) fn open_desk(self: &Rc<Self>) {
        self.open_decisions(None, None);
    }

    pub(super) fn open_inbox(self: &Rc<Self>, question: Option<&str>) {
        self.open_decisions(Some(Inbox::new(question.is_some())), question);
    }

    fn open_decisions(self: &Rc<Self>, inbox: Option<Inbox>, question: Option<&str>) {
        let mut state = self.state.borrow_mut();
        let State { snapshot, desk, .. } = &mut *state;
        let Some(snapshot) = snapshot else { return };
        desk.close();
        desk.inbox = inbox;
        let entries = desk.entries(snapshot);
        let mut view = initial_view();
        let position = question.and_then(|id| {
            entries
                .iter()
                .position(|entry| entry.kind == EntryKind::Question && entry.id == id)
        });
        if let (Some(at), Screen::List(list)) = (position, &mut view.screen) {
            list.cursor = at;
            list.selected = Some(entries[at].clone());
        }
        desk.view = Some(sync(&view, &entries));
        drop(state);
        if position.is_some() {
            self.desk_key("\r");
        } else {
            self.repaint();
        }
    }

    /// Handles a key while a decision screen is open; false when none is.
    pub(super) fn desk_key(self: &Rc<Self>, key: &str) -> bool {
        let (columns, rows) = size_of(self.output.as_ref());
        let (call, refresh) = {
            let mut state = self.state.borrow_mut();
            let Some(view) = state.desk.view.clone() else {
                return false;
            };
            if key == "\x03" {
                drop(state);
                self.stop(0);
                return true;
            }
            let State {
                snapshot,
                desk,
                terminal,
                ..
            } = &mut *state;
            let Some(snapshot) = snapshot else {
                return false;
            };
            if key == "\x14"
                && desk.inbox.is_some()
                && desk.outgoing.is_none()
                && let Some(id) = inbox::asking_thread(&view)
            {
                drop(state);
                self.inspect_asking_thread(id);
                return true;
            }
            let on_list = matches!(view.screen, Screen::List(_));
            let direct_back = key == "\x1b"
                && desk.inbox.as_ref().is_some_and(|inbox| inbox.from_thread)
                && matches!(&view.screen, Screen::Detail(screen) if screen.prompt.is_none());
            if let Some(offset) = desk.outgoing {
                desk.outgoing = if key == "q" || key == "\x1b" {
                    None
                } else {
                    Some(scroll(offset, key, rows))
                };
                (None, false)
            } else if !view.busy && (direct_back || (on_list && (key == "q" || key == "\x1b"))) {
                desk.close();
                (None, false)
            } else if key == "v" && !view.busy && desk.full().is_some() {
                desk.outgoing = Some(0);
                (None, false)
            } else {
                let frame = desk.frame(snapshot, columns, rows);
                let pressed = if let Some(inbox) = &mut desk.inbox {
                    let rows = desk
                        .cache
                        .as_ref()
                        .map_or(&[][..], |cache| cache.choices.as_slice());
                    inbox.key(&view, key, &frame, rows)
                } else {
                    press(&view, key, &frame)
                };
                if on_list
                    && pressed
                        .call
                        .as_ref()
                        .is_some_and(|call| call.method == "item")
                    && let Some(inbox) = &mut desk.inbox
                {
                    *inbox = Inbox::new(inbox.from_thread);
                }
                desk.view = Some(pressed.view);
                if pressed.refresh {
                    terminal.clear().expect("the fleet backend does not fail");
                }
                (pressed.call, pressed.refresh)
            }
        };
        self.repaint();
        if let Some(call) = call {
            self.send(call);
        }
        if refresh {
            self.fetch();
            self.poll_series();
        }
        true
    }

    fn inspect_asking_thread(&self, id: &str) {
        {
            let mut state = self.state.borrow_mut();
            let selected = state.snapshot.as_ref().and_then(|snapshot| {
                let topics = crate::board::topic::topics(snapshot);
                let topic = topics
                    .list
                    .iter()
                    .find(|topic| topic.members.iter().any(|member| member.thread.id == id))?;
                crate::control::inspect::Selection::for_topic(snapshot, topic, Some(id))
            });
            if let Some(selected) = selected {
                state.tab = crate::control::picture::Tab::Threads;
                state.thread = Some(selected);
                state.inspecting = true;
                state.desk.close();
            } else if let Some(view) = &mut state.desk.view {
                view.status = Some("The asking thread is not in the current snapshot".into());
            }
        }
        self.repaint();
    }

    /// Credits the rows a frame drew whole, unless the size moved meanwhile.
    pub(super) fn credit(&self, frame: &Frame) {
        let (columns, rows) = size_of(self.output.as_ref());
        let mut state = self.state.borrow_mut();
        if self.finished.get() || frame.rows != rows as i64 || frame.width != columns as i64 {
            return;
        }
        if let Some(view) = &state.desk.view {
            state.desk.view = Some(mark_read(view, frame));
        }
    }

    /// Why `call` may not leave now: every method but `item` is refused when
    /// there is no snapshot or the last good one is older than `STALE_MS`.
    fn stale(&self, state: &State, call: &Call) -> Option<String> {
        if call.method == "item" {
            return None;
        }
        if state.snapshot.is_none() {
            return Some("not sent: no snapshot yet; refreshing, confirm again".to_string());
        }
        let age = (self.now)() - state.fresh_at;
        (age > STALE_MS).then(|| {
            format!(
                "not sent: the snapshot is {} s old; refreshing, confirm again",
                age / 1000
            )
        })
    }

    /// Drops the prompt, shows `text`, repaints and asks for a snapshot.
    fn refuse(self: &Rc<Self>, text: String) {
        {
            let mut state = self.state.borrow_mut();
            if let Some(view) = state.desk.view.take() {
                let screen = match view.screen {
                    Screen::Detail(mut detail) => {
                        detail.prompt = None;
                        Screen::Detail(detail)
                    }
                    other => other,
                };
                state.desk.view = Some(View {
                    screen,
                    status: Some(text),
                    busy: false,
                });
            }
        }
        self.repaint();
        self.fetch();
    }

    /// What the transport asks right before the request leaves: the session
    /// is still open and, but for `item`, the snapshot is still within
    /// `STALE_MS`.
    fn gate(&self, state: &State, call: &Call) -> Gate {
        let open = Arc::clone(&self.open);
        let age = (call.method != "item").then(|| (self.now)() - state.fresh_at);
        let checked = Instant::now();
        Arc::new(move || {
            let since = i64::try_from(checked.elapsed().as_millis()).unwrap_or(i64::MAX);
            open.load(Ordering::SeqCst)
                && age.is_none_or(|age| age.saturating_add(since) <= STALE_MS)
        })
    }

    /// The call outlived its deadline but its exchange may still be open on
    /// the transport's thread: say so and keep the slot until it ends.
    fn still_waiting(&self) {
        {
            let mut state = self.state.borrow_mut();
            if let Some(view) = &mut state.desk.view {
                view.status = Some(LONG_WAIT.to_string());
            }
        }
        self.repaint();
    }

    /// The only place a call leaves. The age is checked on `y`, again when
    /// the task runs and last on the transport's thread right before the
    /// request leaves, so a call that starts late or after a stop sends
    /// nothing; nothing is deferred and one call is in flight at most, kept
    /// past the deadline until the transport ends the exchange.
    pub(super) fn send(self: &Rc<Self>, call: Call) {
        if self.finished.get() {
            return;
        }
        let refused = {
            let mut state = self.state.borrow_mut();
            if state.desk.calling {
                return;
            }
            let refused = self.stale(&state, &call);
            if refused.is_none() {
                state.desk.calling = true;
            }
            refused
        };
        if let Some(text) = refused {
            self.refuse(text);
            return;
        }
        let control = self.clone();
        let task = tokio::task::spawn_local(async move {
            if control.finished.get() {
                return;
            }
            let (late, gate) = {
                let mut state = control.state.borrow_mut();
                let late = control.stale(&state, &call);
                if late.is_some() {
                    state.desk.calling = false;
                }
                (late, control.gate(&state, &call))
            };
            if let Some(text) = late {
                control.refuse(text);
                return;
            }
            let mut asked = (control.call)(&control.socket, call.method, &call.params, gate);
            let deadline = std::time::Duration::from_millis(FETCH_DEADLINE_MS * 3);
            let reply = match tokio::time::timeout(deadline, &mut asked).await {
                Ok(reply) => reply,
                Err(_) => {
                    control.still_waiting();
                    asked.await
                }
            };
            if reply.as_ref().err().map(String::as_str) == Some(NOT_STARTED) {
                control.state.borrow_mut().desk.calling = false;
                if !control.finished.get() {
                    control.refuse(format!(
                        "not sent: the snapshot turned {} s old; refreshing, confirm again",
                        STALE_MS / 1000
                    ));
                }
                return;
            }
            let refresh = {
                let mut state = control.state.borrow_mut();
                state.desk.calling = false;
                if control.finished.get() {
                    return;
                }
                let Some(view) = state.desk.view.clone() else {
                    return;
                };
                let receipt = if state.desk.inbox.is_some() && call.method == "answer-question" {
                    reply
                        .as_ref()
                        .ok()
                        .and_then(|reply| inbox::receipt(&view, reply))
                } else {
                    None
                };
                match land(&view, &call, reply) {
                    Ok(mut landed) => {
                        if let Some(receipt) = receipt {
                            if let BoardItem::Question { question } = &*receipt.item {
                                state.desk.remember(question);
                            }
                            landed.view.screen = Screen::Detail(Box::new(receipt));
                        }
                        state.desk.view = Some(landed.view);
                        landed.refresh
                    }
                    Err(error) => {
                        state.desk.view = Some(View {
                            busy: false,
                            status: Some(format!("fleet control: {}", visible(&error))),
                            ..view
                        });
                        false
                    }
                }
            };
            control.repaint();
            if refresh {
                control.fetch();
            }
        });
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }
}
