//! Port of `src/board/keys.ts`: the pure state machine behind the board keys.
//!
//! Differences: keys are split on `char`s, not UTF-16 units, so the paste
//! limit counts UTF-16 units but never cuts a surrogate pair; a reply the
//! board cannot read makes `land` return `Err` instead of throwing later.

use super::detail::{exact, tail, wrap};
use super::model::BoardItem;
use super::style::{Part, cut, plain, visible, width};
use regex::Regex;
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::LazyLock;

pub const MAX_ANSWER: usize = 4096;
const WAITING: &str = "waiting for the daemon…";
const ESC: char = '\x1b';
const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";
const MAX_PASTE: usize = 64 * 1024;
const ESC_WAIT_MS: u64 = 50;
const PASTE_WAIT_MS: u64 = 1000;
const CTRL_C: &str = "\u{3}";
const CTRL_D: &str = "\u{4}";
const CTRL_U: &str = "\u{15}";
const PAGE: i64 = 8;
const MIN_WIDTH: i64 = 20;
/// A cut answer line when not even an empty preview fits: its keys only.
const KEYS_ONLY: [&str; 2] = ["y confirms · v view", "y · v view"];
const BROKEN: &str = "cannot decide: the cockpit could not draw this item whole";
/// The answer of a daemon whose `item` carries no `seen`.
pub const PREDATES: &str = "this daemon predates fleet control decisions; run fleet-service update";
/// Characters of an outgoing text or label a Confirm line shows.
const PREVIEW: usize = 60;

static NEWLINES: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"\r\n|[\r\n\t]").expect("valid pattern")
});
static CONTROLS: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"[\p{Cc}\p{Cf}]").expect("valid pattern")
});

fn reason_of(key: &str) -> Option<&'static str> {
    match key {
        "w" => Some("wrong"),
        "u" => Some("unneeded"),
        "s" => Some("style"),
        "o" => Some("other"),
        _ => None,
    }
}

fn is_enter(key: &str) -> bool {
    matches!(key, "\r" | "\n" | "\r\n")
}
fn is_backspace(key: &str) -> bool {
    matches!(key, "\x7f" | "\u{8}")
}
pub(crate) fn is_up(key: &str) -> bool {
    matches!(key, "\x1b[A" | "\x1bOA")
}
pub(crate) fn is_down(key: &str) -> bool {
    matches!(key, "\x1b[B" | "\x1bOB")
}
fn is_right(key: &str) -> bool {
    matches!(key, "\x1b[C" | "\x1bOC")
}
fn is_left(key: &str) -> bool {
    matches!(key, "\x1b[D" | "\x1bOD")
}
fn is_home(key: &str) -> bool {
    matches!(key, "\x1b[H" | "\x1bOH" | "\x1b[1~")
}
pub(crate) fn is_end(key: &str) -> bool {
    matches!(key, "\x1b[F" | "\x1bOF" | "\x1b[4~")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Unknown,
    Proposal,
    Question,
    Blocked,
    Trust,
    Pane,
    Topic,
    Decided,
    /// A list the daemon cut: `question: 3 more not listed`.
    More,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: EntryKind,
    pub id: String,
    pub name: String,
    pub session: Option<String>,
    pub group: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListScreen {
    pub cursor: usize,
    pub selected: Option<Entry>,
    pub below: Option<usize>,
}

// Deleted with `fleet control`: not worth boxing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// Waiting for a reason key.
    Reject,
    /// The one prompt a write goes through: only `y` sends `call`. `full` is
    /// the whole outgoing text `line` may show cut, for `v view`.
    Confirm {
        call: Call,
        line: Said,
        full: Option<String>,
    },
}

/// A Confirm line: fixed, or an answer whose preview is cut to keep it on one
/// footer row at the frame width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// The forms of one line, longest first: the first that fits is drawn,
    /// else the last one cut with `…`.
    Fixed(Vec<String>),
    Answer(Ask),
}

/// `lead`, then `shown` (quoted when `quote`, with `…` when `cut`), then
/// `rest`, then ` · v view` when `view` or when the preview is cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    lead: String,
    shown: String,
    quote: bool,
    cut: bool,
    rest: String,
    view: bool,
}

impl Ask {
    fn with(&self, shown: &str, cut: bool) -> String {
        let shown = if self.quote {
            exact(&crate::json::js_stringify(&Value::String(
                shown.to_string(),
            )))
        } else {
            exact(shown)
        };
        format!(
            "{}{shown}{}{}{}",
            self.lead,
            if cut { "…" } else { "" },
            self.rest,
            if self.view || cut { " · v view" } else { "" },
        )
    }

    /// The line in `room` columns, never more: the whole preview when it
    /// fits, else its longest head that does, down to none, else the keys
    /// alone, so the way to read the whole text `y` sends always shows;
    /// below that, the shortest keys cut with `…`.
    fn fit(&self, room: i64) -> String {
        let whole = self.with(&self.shown, self.cut);
        if width(&whole) as i64 <= room {
            return whole;
        }
        let chars: Vec<char> = self.shown.chars().collect();
        let head = |n: usize| self.with(&chars[..n].iter().collect::<String>(), true);
        (0..chars.len())
            .rev()
            .map(head)
            .chain(KEYS_ONLY.map(str::to_string))
            .find(|line| width(line) as i64 <= room)
            .unwrap_or_else(|| plain(&cut(&[Part::Plain(KEYS_ONLY[1].into())], room.max(1))))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub layout: i64,
    pub ranges: Vec<(i64, i64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetailScreen {
    pub item: Rc<BoardItem>,
    pub offset: i64,
    pub read: Option<Read>,
    pub prompt: Option<Prompt>,
    pub answer: String,
    pub back: ListScreen,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    List(ListScreen),
    Detail(Box<DetailScreen>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub screen: Screen,
    pub status: Option<String>,
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landing {
    Open,
    Jumped,
    Decided { status: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub method: &'static str,
    pub params: Value,
    pub landing: Landing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pressed {
    pub view: View,
    pub call: Option<Call>,
    pub refresh: bool,
    pub quit: bool,
}

impl Pressed {
    fn of(view: View) -> Self {
        Self {
            view,
            call: None,
            refresh: false,
            quit: false,
        }
    }
    fn quit(view: View) -> Self {
        Self {
            quit: true,
            ..Self::of(view)
        }
    }
    fn refresh(view: View) -> Self {
        Self {
            refresh: true,
            ..Self::of(view)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub entries: Vec<Entry>,
    pub lines: i64,
    pub rows: i64,
    pub width: i64,
    pub layout: i64,
    pub broken: bool,
    pub hidden: Option<usize>,
    pub default_action: Option<String>,
}

fn listed(entries: &[Entry], cursor: usize, below: usize) -> ListScreen {
    ListScreen {
        cursor,
        selected: entries.get(cursor).cloned(),
        below: (below > 0).then_some(below),
    }
}

pub fn initial_view() -> View {
    View {
        screen: Screen::List(ListScreen {
            cursor: 0,
            selected: None,
            below: None,
        }),
        status: None,
        busy: false,
    }
}

fn list_of(screen: &Screen) -> &ListScreen {
    match screen {
        Screen::List(list) => list,
        Screen::Detail(detail) => &detail.back,
    }
}

pub fn sync(view: &View, entries: &[Entry]) -> View {
    let list = list_of(&view.screen);
    let found = list.selected.as_ref().and_then(|selected| {
        entries
            .iter()
            .position(|entry| entry.kind == selected.kind && entry.id == selected.id)
    });
    let cursor = found.unwrap_or_else(|| list.cursor.min(entries.len().saturating_sub(1)));
    let still = if list.selected.is_some() {
        found.is_some_and(|found| found + 1 == entries.len())
    } else {
        entries.is_empty()
    };
    let next = listed(
        entries,
        cursor,
        if still { list.below.unwrap_or(0) } else { 0 },
    );
    let mut out = view.clone();
    match &mut out.screen {
        Screen::List(list) => *list = next,
        Screen::Detail(detail) => detail.back = next,
    }
    out
}

fn asking(screen: &DetailScreen) -> bool {
    matches!(&*screen.item, BoardItem::Question { question } if question.status == "open")
}

fn action_text(view: &View, screen: &DetailScreen, frame: &Frame) -> String {
    view.status
        .clone()
        .or_else(|| prompt_text(screen, frame.width))
        .or_else(|| frame.default_action.clone())
        .unwrap_or_else(|| keys_text(screen))
}

fn footer_rows(view: &View, screen: &DetailScreen, frame: &Frame) -> i64 {
    (if asking(screen) { 2 } else { 1 })
        + wrap(&action_text(view, screen, frame), frame.width).len() as i64
}

pub fn window_size(view: &View, frame: &Frame) -> i64 {
    match &view.screen {
        Screen::List(_) => frame.rows,
        Screen::Detail(screen) => (frame.rows - footer_rows(view, screen, frame)).max(1),
    }
}

pub fn clamp(view: &View, frame: &Frame) -> View {
    let Screen::Detail(screen) = &view.screen else {
        return view.clone();
    };
    let window = window_size(view, frame);
    let mut next = screen.clone();
    next.offset = screen.offset.min(frame.lines - window).max(0);
    View {
        screen: Screen::Detail(next),
        ..view.clone()
    }
}

fn union(ranges: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|range| range.0);
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (from, to) in sorted {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

pub fn mark_read(view: &View, frame: &Frame) -> View {
    let Screen::Detail(screen) = &view.screen else {
        return view.clone();
    };
    if frame.broken {
        return view.clone();
    }
    let shown = (
        screen.offset,
        (screen.offset + window_size(view, frame)).min(frame.lines),
    );
    let ranges = match &screen.read {
        Some(read) if read.layout == frame.layout => {
            let mut all = read.ranges.clone();
            all.push(shown);
            union(&all)
        }
        _ => vec![shown],
    };
    let mut next = screen.clone();
    next.read = Some(Read {
        layout: frame.layout,
        ranges,
    });
    View {
        screen: Screen::Detail(next),
        ..view.clone()
    }
}

fn unread(screen: &DetailScreen, frame: &Frame) -> i64 {
    match &screen.read {
        Some(read) if read.layout == frame.layout => {
            frame.lines - read.ranges.iter().map(|(from, to)| to - from).sum::<i64>()
        }
        _ => frame.lines,
    }
}

fn refusal(view: &View, screen: &DetailScreen, frame: &Frame) -> Option<String> {
    if frame.broken {
        return Some(BROKEN.to_string());
    }
    if frame.width < MIN_WIDTH {
        return Some(format!("widen the pane to {MIN_WIDTH} columns to decide"));
    }
    let rows = footer_rows(view, screen, frame) + 1;
    (frame.rows < rows).then(|| format!("make the pane {rows} rows tall to decide"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Footer {
    pub position: String,
    pub answer: Option<String>,
    pub action: String,
}

pub fn footer(view: &View, frame: &Frame) -> Footer {
    let Screen::Detail(screen) = &view.screen else {
        return Footer {
            position: String::new(),
            answer: None,
            action: String::new(),
        };
    };
    let window = window_size(view, frame);
    let last = (screen.offset + window).min(frame.lines);
    let position = format!(
        "lines {}-{last} of {}",
        (screen.offset + 1).min(last),
        frame.lines
    );
    let answer = asking(screen)
        .then(|| format!("answer: {}", tail(&screen.answer, (frame.width - 8).max(1))));
    Footer {
        position,
        answer,
        action: action_text(view, screen, frame),
    }
}

fn prompt_text(screen: &DetailScreen, room: i64) -> Option<String> {
    let prompt = screen.prompt.as_ref()?;
    Some(match prompt {
        Prompt::Reject => "reject: w wrong · u unneeded · s style · o other · esc cancel".into(),
        Prompt::Confirm {
            line: Said::Fixed(forms),
            ..
        } => forms
            .iter()
            .find(|form| width(form) as i64 <= room)
            .cloned()
            .unwrap_or_else(|| {
                let last = forms.last().cloned().unwrap_or_default();
                plain(&cut(&[Part::Plain(last)], room.max(1)))
            }),
        Prompt::Confirm {
            line: Said::Answer(ask),
            ..
        } => ask.fit(room),
    })
}

fn keys_text(screen: &DetailScreen) -> String {
    match &*screen.item {
        BoardItem::Question { .. } => if asking(screen) {
            "type an option key or a text, enter to send · ↑/↓/end scroll · esc back"
        } else {
            "↑/↓/space/G scroll · esc back"
        }
        .to_string(),
        BoardItem::Proposal { proposal } => match proposal.status.as_str() {
            "pending" => "a approve · x reject · ↑/↓/space/G scroll · esc back",
            "unknown" => "d done · f failed · ↑/↓/space/G scroll · esc back",
            _ => "↑/↓/space/G scroll · esc back",
        }
        .to_string(),
    }
}

fn typed_text(chunk: &str) -> String {
    let spaced = NEWLINES.replace_all(chunk, " ");
    CONTROLS.replace_all(&spaced, "").into_owned()
}

fn pasted(body: &str) -> String {
    format!("{PASTE_START}{body}{PASTE_END}")
}

fn find(text: &[char], needle: &[char], from: usize) -> Option<usize> {
    if from > text.len() || needle.len() > text.len() {
        return None;
    }
    (from..=text.len() - needle.len()).find(|&at| text[at..at + needle.len()] == *needle)
}

fn truncate_units(text: &str, units: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for char in text.chars() {
        used += char.len_utf16();
        if used > units {
            break;
        }
        out.push(char);
    }
    out
}

/// `gather`: split a chunk of input into keys; the rest is held.
pub fn gather(held: &str, chunk: &str) -> (Vec<String>, String) {
    let mut keys: Vec<String> = Vec::new();
    let mut text: Vec<char> = format!("{held}{chunk}").chars().collect();
    if held == "\x1b" && !chunk.is_empty() && !chunk.starts_with(['[', 'O']) {
        keys.push("\x1b".to_string());
        text = chunk.chars().collect();
    }
    let start: Vec<char> = PASTE_START.chars().collect();
    let stop: Vec<char> = PASTE_END.chars().collect();
    let mut at = 0;
    while at < text.len() {
        if text[at..].starts_with(&start) {
            let body = at + start.len();
            if let Some(end) = find(&text, &stop, body) {
                if end > body {
                    keys.push(pasted(&text[body..end].iter().collect::<String>()));
                }
                at = end + stop.len();
                continue;
            }
            let mut keep = stop.len() - 1;
            while keep > 0 && !text.ends_with(&stop[..keep]) {
                keep -= 1;
            }
            let cut = body.max(text.len() - keep);
            let kept: String = text[body..cut]
                .iter()
                .filter(|char| **char != ESC)
                .collect();
            let kept = truncate_units(&kept, MAX_PASTE);
            let rest: String = text[cut..].iter().collect();
            return (keys, format!("{PASTE_START}{kept}{rest}"));
        }
        match key_end(&text, at) {
            None => return (keys, text[at..].iter().collect()),
            Some(end) => {
                keys.push(text[at..end].iter().collect());
                at = end;
            }
        }
    }
    (keys, String::new())
}

/// `heldWait`: how long to wait for the rest of a held key, in ms.
pub fn held_wait(held: &str) -> Option<u64> {
    if held == "\x1b" {
        Some(ESC_WAIT_MS)
    } else if held.starts_with(PASTE_START) {
        Some(PASTE_WAIT_MS)
    } else {
        None
    }
}

/// `letGo`: the keys a held text becomes when nothing more comes.
pub fn let_go(held: &str) -> Vec<String> {
    let Some(rest) = held.strip_prefix(PASTE_START) else {
        return vec![held.to_string()];
    };
    let body = rest.split(ESC).next().unwrap_or("");
    if body.is_empty() {
        Vec::new()
    } else {
        vec![pasted(body)]
    }
}

fn between(char: Option<&char>, low: u32, high: u32) -> bool {
    char.is_some_and(|char| (low..=high).contains(&(*char as u32)))
}

fn key_end(text: &[char], at: usize) -> Option<usize> {
    if text[at] != ESC {
        if text[at..].starts_with(&['\r', '\n']) {
            return Some(at + 2);
        }
        return Some(at + 1);
    }
    let next = *text.get(at + 1)?;
    if next == '[' {
        let mut end = at + 2;
        while between(text.get(end), 0x30, 0x3f) {
            end += 1;
        }
        while between(text.get(end), 0x20, 0x2f) {
            end += 1;
        }
        if end == text.len() {
            return None;
        }
        return Some(if between(text.get(end), 0x40, 0x7e) {
            end + 1
        } else {
            end
        });
    }
    if next == 'O' {
        if at + 2 == text.len() {
            return None;
        }
        return Some(if between(text.get(at + 2), 0x20, 0x7e) {
            at + 3
        } else {
            at + 2
        });
    }
    if between(Some(&next), 0x20, 0x7e) || next as u32 > 0x9f {
        return Some(at + 2);
    }
    Some(at + 1)
}

fn describe_error(message: &str) -> String {
    format!("fleet control: {}", visible(message))
}

pub fn press(view: &View, key: &str, frame: &Frame) -> Pressed {
    if key == CTRL_C {
        return Pressed::quit(view.clone());
    }
    if view.busy {
        return Pressed::of(View {
            status: view.status.clone().or_else(|| Some(WAITING.to_string())),
            ..view.clone()
        });
    }
    let fresh = View {
        status: None,
        ..view.clone()
    };
    match &view.screen {
        Screen::List(screen) => {
            if key == "\x1b" {
                return if view.status.is_none() {
                    Pressed::quit(fresh)
                } else {
                    Pressed::of(fresh)
                };
            }
            on_list(fresh, screen, key, frame)
        }
        Screen::Detail(screen) => on_detail(fresh, screen, key, frame),
    }
}

fn call(view: View, next: Call) -> Pressed {
    Pressed {
        view: View {
            busy: true,
            status: Some(WAITING.to_string()),
            ..view
        },
        call: Some(next),
        refresh: false,
        quit: false,
    }
}

fn on_list(view: View, screen: &ListScreen, key: &str, frame: &Frame) -> Pressed {
    let entries = &frame.entries;
    let hidden = frame.hidden.unwrap_or(0) as i64;
    let below = (screen.below.unwrap_or(0) as i64).min(hidden);
    let cursor = screen.cursor as i64;
    let last = cursor >= entries.len() as i64 - 1;
    let with = |screen: ListScreen, view: &View| {
        Pressed::of(View {
            screen: Screen::List(screen),
            ..view.clone()
        })
    };
    let move_to = |to: i64, view: &View| {
        let at = to.min(entries.len() as i64 - 1).max(0) as usize;
        with(listed(entries, at, 0), view)
    };
    let scroll = |lines: i64, view: &View| {
        with(
            listed(entries, screen.cursor, lines.min(hidden).max(0) as usize),
            view,
        )
    };
    if key == "q" {
        return Pressed::quit(view);
    }
    if key == "r" {
        return Pressed::refresh(view);
    }
    if key == "j" || is_down(key) {
        return if last {
            scroll(below + 1, &view)
        } else {
            move_to(cursor + 1, &view)
        };
    }
    if key == "k" || is_up(key) {
        return if below > 0 {
            scroll(below - 1, &view)
        } else {
            move_to(cursor - 1, &view)
        };
    }
    if key == CTRL_D {
        return if last {
            scroll(below + PAGE, &view)
        } else {
            move_to(cursor + PAGE, &view)
        };
    }
    if key == CTRL_U {
        return if below > 0 {
            scroll(below - PAGE, &view)
        } else {
            move_to(cursor - PAGE, &view)
        };
    }
    if is_home(key) {
        return move_to(0, &view);
    }
    if key == "G" || is_end(key) {
        return if last {
            scroll(hidden, &view)
        } else {
            move_to(entries.len() as i64 - 1, &view)
        };
    }
    let Some(entry) = entries.get(screen.cursor) else {
        return Pressed::of(view);
    };
    if is_right(key) || is_left(key) {
        let here = entry.group;
        let sections: Vec<u8> = entries.iter().map(|other| other.group).collect();
        let next = if is_right(key) {
            sections.iter().find(|section| **section > here)
        } else {
            sections.iter().rev().find(|section| **section < here)
        };
        return match next {
            None => Pressed::of(view),
            Some(next) => {
                let at = sections.iter().position(|section| section == next);
                move_to(at.unwrap_or(0) as i64, &view)
            }
        };
    }
    if !is_enter(key) {
        return Pressed::of(view);
    }
    let jump = |session: &str, view: View| {
        call(
            view,
            Call {
                method: "jump",
                params: json!({ "session": session }),
                landing: Landing::Jumped,
            },
        )
    };
    match entry.kind {
        EntryKind::Blocked => jump(&entry.id, view),
        EntryKind::Question | EntryKind::Proposal | EntryKind::Unknown => call(
            view,
            Call {
                method: "item",
                params: json!({ "id": entry.id }),
                landing: Landing::Open,
            },
        ),
        _ => Pressed::of(view),
    }
}

fn detail_view(
    view: &View,
    screen: DetailScreen,
    status: Option<String>,
    frame: &Frame,
) -> Pressed {
    Pressed::of(clamp(
        &View {
            status,
            screen: Screen::Detail(Box::new(screen)),
            ..view.clone()
        },
        frame,
    ))
}

fn unshown(screen: &DetailScreen, frame: &Frame, whole: bool) -> Option<String> {
    let left = if whole { unread(screen, frame) } else { 0 };
    (left > 0).then(|| {
        format!(
            "scroll through the whole effect before approving: {left} {} not shown",
            if left == 1 { "line" } else { "lines" }
        )
    })
}

/// The Confirm prompt for `call`, or the reason it cannot be asked.
fn confirm(
    view: &View,
    screen: &DetailScreen,
    frame: &Frame,
    call: Call,
    line: Said,
    full: Option<String>,
    whole: bool,
) -> Pressed {
    let mut asked = screen.clone();
    asked.prompt = Some(Prompt::Confirm { call, line, full });
    match refusal(view, &asked, frame).or_else(|| unshown(screen, frame, whole)) {
        None => detail_view(view, asked, None, frame),
        Some(reason) => {
            let mut back = screen.clone();
            back.prompt = None;
            detail_view(view, back, Some(reason), frame)
        }
    }
}

fn write(method: &'static str, params: Value, status: String) -> Call {
    Call {
        method,
        params,
        landing: Landing::Decided { status },
    }
}

/// The Confirm of an answer typed on a question, or why it is refused.
fn answer_confirm(
    view: &View,
    screen: &DetailScreen,
    frame: &Frame,
    question: &super::model::Question,
    option: Option<&super::model::QuestionOption>,
) -> Pressed {
    let id = &question.id;
    let answer = screen.answer.clone();
    let Some(seen) = &question.seen else {
        return detail_view(view, screen.clone(), Some(PREDATES.to_string()), frame);
    };
    let status = format!("answered {id}");
    if let Some(option) = option {
        let line = Said::Answer(Ask {
            lead: format!("answer {id} with {} (", exact(&option.key)),
            shown: option.label.chars().take(PREVIEW).collect(),
            quote: false,
            cut: option.label.chars().count() > PREVIEW,
            rest: ")? y confirms".into(),
            view: false,
        });
        return confirm(
            view,
            screen,
            frame,
            write(
                "answer-question",
                json!({ "id": id, "key": option.key, "seen": seen }),
                status,
            ),
            line,
            Some(option.label.clone()),
            false,
        );
    }
    let line = Said::Answer(Ask {
        lead: format!("answer {id} with text "),
        shown: answer.chars().take(PREVIEW).collect(),
        quote: true,
        cut: answer.chars().count() > PREVIEW,
        rest: format!(
            " ({} characters{})? y confirms",
            answer.chars().count(),
            if question.options.is_empty()
                || question.options.iter().any(|option| option.key == answer)
            {
                ""
            } else {
                ", not an option"
            },
        ),
        view: true,
    });
    confirm(
        view,
        screen,
        frame,
        write(
            "answer-question",
            json!({ "id": id, "text": answer, "seen": seen }),
            status,
        ),
        line,
        Some(answer),
        false,
    )
}

/// Prepares a structured Inbox answer using the same confirm and write checks.
pub(crate) fn prepare_answer(view: &View, frame: &Frame, selected: Option<usize>) -> Pressed {
    if view.busy {
        return Pressed::of(view.clone());
    }
    let Screen::Detail(screen) = &view.screen else {
        return Pressed::of(view.clone());
    };
    let BoardItem::Question { question } = &*screen.item else {
        return Pressed::of(view.clone());
    };
    if question.status != "open" || screen.prompt.is_some() {
        return Pressed::of(view.clone());
    }
    let option = match selected {
        Some(index) => match question.options.get(index) {
            Some(option) => Some(option),
            None => return Pressed::of(view.clone()),
        },
        None if !screen.answer.trim().is_empty() => None,
        None => return Pressed::of(view.clone()),
    };
    answer_confirm(
        &View {
            status: None,
            ..view.clone()
        },
        screen,
        frame,
        question,
        option,
    )
}

fn on_detail(view: View, screen: &DetailScreen, key: &str, frame: &Frame) -> Pressed {
    let id = screen.item.id().to_string();
    let set = |change: &dyn Fn(&mut DetailScreen)| {
        let mut next = screen.clone();
        change(&mut next);
        detail_view(&view, next, None, frame)
    };
    if let Some(prompt) = &screen.prompt {
        let cancel = || set(&|next| next.prompt = None);
        return match prompt {
            Prompt::Reject => match reason_of(key) {
                Some(reason) => confirm(
                    &view,
                    screen,
                    frame,
                    write(
                        "reject",
                        json!({ "id": id, "reason": reason, "via": "board" }),
                        format!("rejected {id} ({reason})"),
                    ),
                    Said::Fixed(vec![
                        format!("reject {id} as {reason}? y confirms, any other key cancels"),
                        format!("reject {id} as {reason}? y confirms"),
                    ]),
                    None,
                    false,
                ),
                None => cancel(),
            },
            Prompt::Confirm { call: next, .. } if key == "y" => {
                let whole = next.method == "approve";
                match refusal(&view, screen, frame).or_else(|| unshown(screen, frame, whole)) {
                    None => call(view.clone(), next.clone()),
                    Some(reason) => {
                        let mut cleared = screen.clone();
                        cleared.prompt = None;
                        detail_view(&view, cleared, Some(reason), frame)
                    }
                }
            }
            Prompt::Confirm { .. } => cancel(),
        };
    }
    let window = window_size(&view, frame);
    if key == "\x1b" {
        return Pressed::of(View {
            screen: Screen::List(screen.back.clone()),
            ..view
        });
    }
    if is_up(key) {
        return set(&|next| next.offset = screen.offset - 1);
    }
    if is_down(key) {
        return set(&|next| next.offset = screen.offset + 1);
    }
    if is_end(key) {
        return set(&|next| next.offset = frame.lines);
    }
    if let BoardItem::Question { question } = &*screen.item
        && asking(screen)
    {
        if is_backspace(key) {
            return set(&|next| {
                next.answer.pop();
            });
        }
        if is_enter(key) {
            if screen.answer.is_empty() {
                return Pressed::of(view);
            }
            let option = question
                .options
                .iter()
                .find(|option| option.key == screen.answer);
            return answer_confirm(&view, screen, frame, question, option);
        }
        let typed: String = if key.starts_with(PASTE_START) {
            let chars: Vec<char> = key.chars().collect();
            let from = PASTE_START.chars().count();
            let to = chars.len().saturating_sub(PASTE_END.chars().count());
            if to > from {
                chars[from..to].iter().collect()
            } else {
                String::new()
            }
        } else if key.starts_with(ESC) {
            String::new()
        } else {
            key.to_string()
        };
        if typed.is_empty() {
            return Pressed::of(view);
        }
        return set(&|next| {
            next.answer = format!("{}{}", screen.answer, typed_text(&typed))
                .chars()
                .take(MAX_ANSWER)
                .collect();
        });
    }
    if key == " " {
        return set(&|next| next.offset = screen.offset + window);
    }
    if key == "G" {
        return set(&|next| next.offset = frame.lines);
    }
    if let BoardItem::Proposal { proposal } = &*screen.item {
        if proposal.status == "pending" {
            if key == "a" {
                let tool = exact(&proposal.tool);
                let line = vec![
                    format!(
                        "approve {tool} {id} with these arguments? y confirms, any other key cancels"
                    ),
                    format!("approve {tool} {id}? y confirms"),
                    format!("approve {id}? y confirms"),
                ];
                let call = write(
                    "approve",
                    json!({ "id": id, "via": "board" }),
                    format!("approved {id}"),
                );
                return confirm(&view, screen, frame, call, Said::Fixed(line), None, true);
            }
            if key == "x" {
                return ask_reason(&view, screen, frame);
            }
        }
        if proposal.status == "unknown" {
            for (name, outcome) in [("d", "done"), ("f", "failed")] {
                if key == name {
                    let line = vec![
                        format!("settle {id} as {outcome}? y confirms, any other key cancels"),
                        format!("settle {id} as {outcome}? y confirms"),
                    ];
                    let call = write(
                        "settle",
                        json!({ "id": id, "outcome": outcome }),
                        format!("settled {id} {outcome}"),
                    );
                    return confirm(&view, screen, frame, call, Said::Fixed(line), None, false);
                }
            }
        }
    }
    Pressed::of(view)
}

fn ask_reason(view: &View, screen: &DetailScreen, frame: &Frame) -> Pressed {
    let mut asked = screen.clone();
    asked.prompt = Some(Prompt::Reject);
    match refusal(view, &asked, frame) {
        None => detail_view(view, asked, None, frame),
        Some(reason) => detail_view(view, screen.clone(), Some(reason), frame),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Landed {
    pub view: View,
    pub refresh: bool,
}

pub fn land(view: &View, pending: &Call, reply: Result<Value, String>) -> Result<Landed, String> {
    let idle = View {
        busy: false,
        ..view.clone()
    };
    let result = match reply {
        Err(error) => {
            let screen = match &view.screen {
                Screen::Detail(detail) => {
                    let mut next = detail.clone();
                    next.prompt = None;
                    Screen::Detail(next)
                }
                other => other.clone(),
            };
            return Ok(Landed {
                view: View {
                    screen,
                    status: Some(describe_error(&error)),
                    ..idle
                },
                refresh: false,
            });
        }
        Ok(result) => result,
    };
    let list = list_of(&view.screen).clone();
    match &pending.landing {
        Landing::Open => {
            let item = BoardItem::from_value(result)?;
            Ok(Landed {
                view: View {
                    status: None,
                    screen: Screen::Detail(Box::new(DetailScreen {
                        item: Rc::new(item),
                        offset: 0,
                        read: None,
                        prompt: None,
                        answer: String::new(),
                        back: list,
                    })),
                    ..idle
                },
                refresh: false,
            })
        }
        Landing::Jumped => {
            let name = result
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "jump reply has no name".to_string())?;
            Ok(Landed {
                view: View {
                    status: Some(format!("focused {}", visible(name))),
                    ..idle
                },
                refresh: false,
            })
        }
        Landing::Decided { status } => Ok(Landed {
            view: View {
                status: Some(status.clone()),
                screen: Screen::List(list),
                ..idle
            },
            refresh: true,
        }),
    }
}
