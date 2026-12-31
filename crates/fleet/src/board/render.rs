//! The plain topo text, the interactive screen as sections (the grid and stack
//! layout is `layout.rs`), plus the helpers the daemon uses (`clean`,
//! `askerOf`, `hoursAway`, `clock`).
//!
//! Differences: a time zone Intl rejects makes the rendering functions return
//! a [`RenderError`] (the TS throws a `RangeError`); the daemon's [`clock`]
//! keeps falling back to UTC. Widths are `i64` where the TS arithmetic can go
//! negative.

use super::keys::{Entry, EntryKind};
use super::model::{
    BoardAgent, BoardBrief, BoardPane, LastRun, PrGroup, PrOverview, PrRow, ProposalsElsewhere,
    ReviewPr, ReviewRecord, ReviewRequest, ReviewWatch, RoutineRow, Routines, Snapshot,
    WatcherHealth,
};
use super::style::{PaintOptions, Part, Tone, cut, paint, plain, tone, width};
use super::topic::{PANES_GROUP, Stage, Topic, Topics, matches, topics};
use crate::config::schema::js_trim;
use crate::storage::db::QuestionFrom;
use crate::time::parse_ms;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use regex::Regex;
use std::fmt;
use std::sync::LazyLock;

const MB: f64 = 1024.0 * 1024.0;
const GAP: i64 = 2;
const MAX_COLUMN: i64 = 32;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// What Intl throws for a time zone it does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError(pub String);

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RenderError {}

static BLANKS: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"[\s\p{Cc}\p{Cf}]+").expect("valid pattern")
});

/// `clean`: runs of whitespace and control characters become one space.
pub fn clean(text: &str) -> String {
    js_trim(&BLANKS.replace_all(text, " ")).to_string()
}

/// `askerOf`: the agent or thread a question comes from.
pub fn asker_of(from: &QuestionFrom) -> &str {
    match from {
        QuestionFrom::Agent(name) | QuestionFrom::Thread(name) => name,
    }
}

/// The label the owner reads for a question's asker: the daemon's display
/// label when it sent one, else the agent or thread name.
pub fn asker_label(question: &super::model::Question) -> &str {
    question
        .asker
        .as_deref()
        .unwrap_or_else(|| asker_of(&question.from))
}

/// `hoursAway`: whole hours from `since` to `until` (ISO strings).
pub fn hours_away(since: &str, until: &str) -> i64 {
    let since = parse_ms(since).unwrap_or(0);
    let until = parse_ms(until).unwrap_or(0);
    (until - since).div_euclid(3_600_000)
}

/// `clock(timezone)`: `en-GB` wall-clock formatting in a time zone.
pub struct Clock {
    zone: TimeZone,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec",
];

pub fn clock(timezone: &str) -> Clock {
    Clock {
        zone: TimeZone::get(timezone).unwrap_or(TimeZone::UTC),
    }
}

/// `clock(timezone)` as the board needs it: an unknown zone is an error.
pub fn try_clock(timezone: &str) -> Result<Clock, RenderError> {
    TimeZone::get(timezone)
        .map(|zone| Clock { zone })
        .map_err(|_| RenderError(format!("Invalid time zone specified: {timezone}")))
}

impl Clock {
    fn zoned(&self, iso: &str) -> Option<jiff::Zoned> {
        let ms = parse_ms(iso)?;
        Some(
            Timestamp::from_millisecond(ms)
                .ok()?
                .to_zoned(self.zone.clone()),
        )
    }

    /// `HH:MM`.
    pub fn at(&self, iso: &str) -> String {
        match parse_ms(iso) {
            Some(ms) => self.at_ms(ms),
            None => "Invalid Date".to_string(),
        }
    }

    /// `HH:MM` for epoch milliseconds.
    pub fn at_ms(&self, ms: i64) -> String {
        match Timestamp::from_millisecond(ms) {
            Ok(timestamp) => timestamp
                .to_zoned(self.zone.clone())
                .strftime("%H:%M")
                .to_string(),
            Err(_) => "Invalid Date".to_string(),
        }
    }

    /// `12 Oct, 08:30`.
    pub fn day(&self, iso: &str) -> String {
        match self.zoned(iso) {
            Some(zoned) => format!(
                "{} {}, {}",
                zoned.day(),
                MONTHS[usize::try_from(zoned.month() - 1).unwrap_or(0)],
                zoned.strftime("%H:%M")
            ),
            None => "Invalid Date".to_string(),
        }
    }
}

pub(crate) fn home_path(home: Option<&str>) -> impl Fn(&str) -> String {
    let root = home.map(|home| home.trim_end_matches('/').to_string());
    move |raw: &str| {
        let shown = match &root {
            Some(root)
                if !root.is_empty()
                    && (raw == root
                        || raw
                            .strip_prefix(root.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))) =>
            {
                format!("~{}", &raw[root.len()..])
            }
            _ => raw.to_string(),
        };
        clean(&shown)
    }
}

/// JS template interpolation of a nullable value.
fn js_opt<T: fmt::Display>(value: &Option<T>) -> String {
    value
        .as_ref()
        .map_or_else(|| "null".to_string(), ToString::to_string)
}

fn head8(text: &str) -> String {
    text.chars().take(8).collect()
}

pub(crate) fn hidden_needs(snapshot: &Snapshot) -> usize {
    let needs = &snapshot.needs_you;
    needs.unknown.more
        + needs.proposals.more
        + needs.questions.more
        + needs.blocked.more
        + needs.trust.more
}

/// A row's state; a skipped one carries its reason.
pub(crate) fn state_text(pr: &ReviewPr) -> String {
    match (pr.state.as_str(), &pr.reason) {
        ("skipped", Some(reason)) => format!("skipped {}", clean(reason)),
        _ => clean(&pr.state),
    }
}

/// The watchers worth a word on the header.
pub(crate) fn watchers_text(watchers: &[WatcherHealth]) -> String {
    watchers
        .iter()
        .map(|w| format!(" · {} {}", clean(&w.name), clean(&w.health)))
        .collect()
}

pub(crate) fn pr_detail(pr: &ReviewPr) -> String {
    let mut text = String::new();
    if matches!(pr.source.as_deref(), Some("watcher")) {
        if let Some(sha) = &pr.sha {
            text.push_str(&format!(" @{}", head8(sha)));
        }
        text.push_str(" · watcher");
        return text;
    }
    if let Some(sha) = &pr.sha {
        text.push_str(&format!(
            " @{} {} attempt {}",
            head8(sha),
            js_opt(&pr.mode),
            js_opt(&pr.attempt)
        ));
    } else if let Some(seen) = &pr.seen_sha {
        text.push_str(&format!(" @{}", head8(seen)));
    }
    if let Some(code) = pr.exit_code {
        text.push_str(&format!(" exit {code}"));
    }
    if pr.approval_pending {
        text.push_str(" · approval pending");
    }
    if let Some(too_big) = &pr.too_big {
        text.push_str(&format!(" · too big @{too_big}"));
    }
    if pr.clean {
        text.push_str(" · clean");
    }
    text
}

pub(crate) fn review_detail(review: &ReviewRecord) -> String {
    let mut text = format!("@{}", head8(&review.head));
    if let Some(verdict) = &review.verdict {
        text.push_str(&format!(" {verdict}"));
    }
    if let Some(note) = &review.note {
        text.push_str(&format!(" · {}", clean(note)));
    }
    text
}

/// A Slack review request still moving or needing attention, as the
/// dashboard's Code reviews section counts it.
pub(crate) fn request_active(request: &ReviewRequest) -> bool {
    matches!(request.delivery.as_str(), "pending" | "unavailable")
        || request.verdict.as_deref() == Some("inconclusive")
        || request.thread_state.as_deref() == Some("failed")
}

/// The stage of a review request in words; only enum-like fields, never text.
pub(crate) fn request_stage(request: &ReviewRequest) -> String {
    if request.verifying {
        return "verifying".to_string();
    }
    if let Some(verdict) = &request.verdict {
        let delivery = match request.delivery.as_str() {
            "pending" => " · reactions pending",
            "unavailable" => " · reactions unavailable",
            _ => "",
        };
        return format!("{}{delivery}", clean(verdict));
    }
    if request.executor == "thread" {
        return format!(
            "worker {}",
            request
                .thread_state
                .as_deref()
                .map_or("unknown".to_string(), clean)
        );
    }
    match request.intake.as_str() {
        "accepted" => "accepted".to_string(),
        "rejected" => "rejected".to_string(),
        _ => "awaiting watcher".to_string(),
    }
}

/// The Slack requests a reader lists, after the watcher rows absorb theirs.
pub(crate) struct ListedRequests<'a> {
    /// Per watcher row, the pending watcher request on its head it shows.
    pub absorbed: Vec<Option<&'a ReviewRequest>>,
    /// The active requests no watcher row shows.
    pub active: Vec<&'a ReviewRequest>,
    /// Requests past the loaded page, unknown here.
    pub more: usize,
}

fn watched_prs(snapshot: &Snapshot) -> &[ReviewPr] {
    match &snapshot.reviews {
        Some(ReviewWatch::Watch { prs, .. }) => prs,
        _ => &[],
    }
}

pub(crate) fn listed_requests(snapshot: &Snapshot) -> ListedRequests<'_> {
    let watched = watched_prs(snapshot);
    let absorbed: Vec<Option<&ReviewRequest>> = vec![None; watched.len()];
    let mut active = Vec::new();
    let page = snapshot.review_requests.as_ref();
    for request in page.iter().flat_map(|page| page.items.iter()) {
        if request_active(request) {
            active.push(request);
        }
    }
    ListedRequests {
        absorbed,
        active,
        more: page.map_or(0, |page| page.more),
    }
}

/// A watcher row's stage, the absorbed request's first, as the dashboard shows.
pub(crate) fn watched_stage(pr: &ReviewPr, request: Option<&ReviewRequest>) -> String {
    match request.map(request_stage) {
        // The request's stage hides the run's state: keep a warning in words.
        Some(stage) if stage != "accepted" => {
            if matches!(
                pr.state.as_str(),
                "failed" | "interrupted" | "unreadable" | "inconclusive"
            ) {
                format!("{stage} · run {}", clean(&pr.state))
            } else {
                stage
            }
        }
        _ => state_text(pr),
    }
}

/// The headline count of Slack requests, with the ones not loaded.
pub(crate) fn requests_count(listed: &ListedRequests) -> String {
    let mut text = format!("{} active", listed.active.len());
    if listed.more > 0 {
        text.push_str(&format!(" · {} not loaded", listed.more));
    }
    text
}

pub(crate) fn request_detail(request: &ReviewRequest) -> String {
    format!("@{}", head8(&request.head))
}

pub(crate) fn review_count(reviews: &[ReviewRecord]) -> String {
    if reviews.is_empty() {
        "no PR awaits your review".to_string()
    } else {
        format!("{} recent", reviews.len())
    }
}

pub(crate) fn rounded_mb(snapshot: &Snapshot) -> i64 {
    (snapshot.daemon.rss_bytes / MB).round() as i64
}

pub(crate) fn brief_text(brief: &BoardBrief) -> Vec<String> {
    match (&brief.synthesis, &brief.note) {
        (Some(lines), _) => lines.iter().map(|line| clean(line)).collect(),
        (None, Some(note)) => vec![clean(note)],
        (None, None) => Vec::new(),
    }
}

type Dot = (&'static str, Tone);

const UNKNOWN: Dot = ("·", Tone::Dim);

pub(super) fn pane_dot(state: &str) -> Dot {
    match state {
        "working" => ("●", Tone::Yellow),
        "blocked" => ("●", Tone::Red),
        "done" => ("●", Tone::Cyan),
        "idle" => ("○", Tone::Green),
        "unreadable" => ("·", Tone::Red),
        _ => UNKNOWN,
    }
}

pub(super) fn dotted((glyph, color): Dot, label: &str) -> Vec<Part> {
    vec![tone(color, glyph), Part::Plain(format!(" {label}"))]
}

/// An agent's last run: `none`, `running`, `ok` or `error`.
/// An agent by its last tick.
#[derive(Clone, Copy)]
pub(crate) enum AgentState {
    None,
    Running,
    Ok,
    Error,
}

impl AgentState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Running => "running",
            Self::Ok => "ok",
            Self::Error => "error",
        }
    }
}

/// The agent's last run; a snapshot without `lastRun` gives its last tick.
pub(crate) fn last_run(agent: &BoardAgent) -> Option<LastRun> {
    agent.last_run.clone().or_else(|| {
        agent.last_tick.as_ref().map(|tick| LastRun {
            kind: "tick".to_string(),
            at: tick.admitted_at.clone(),
            outcome: tick.outcome.clone(),
        })
    })
}

pub(crate) fn agent_state(agent: &BoardAgent) -> AgentState {
    match last_run(agent) {
        None => AgentState::None,
        Some(run) => match run.outcome.as_deref() {
            None => AgentState::Running,
            Some("ok") => AgentState::Ok,
            Some(_) => AgentState::Error,
        },
    }
}

pub(super) fn agent_dot(agent: &BoardAgent) -> Dot {
    match agent_state(agent) {
        AgentState::None => UNKNOWN,
        AgentState::Running => ("●", Tone::Yellow),
        AgentState::Ok => ("○", Tone::Green),
        AgentState::Error => ("●", Tone::Red),
    }
}

/// `1 needs you`, `2 need you`.
pub fn needs_you(count: usize) -> String {
    format!("{count} {} you", if count == 1 { "needs" } else { "need" })
}

type Row = Vec<Vec<Part>>;

pub(super) fn cell_width(cell: &[Part]) -> i64 {
    width(&plain(cell)) as i64
}

fn align(rows: Vec<Row>, count: usize) -> Vec<Vec<Part>> {
    let capped: Vec<Row> = rows
        .into_iter()
        .map(|row| {
            let last = row.len();
            row.into_iter()
                .enumerate()
                .map(|(index, cell)| {
                    if index < count && index + 1 < last {
                        cut(&cell, MAX_COLUMN)
                    } else {
                        cell
                    }
                })
                .collect()
        })
        .collect();
    let widths: Vec<i64> = (0..count)
        .map(|index| {
            capped
                .iter()
                .filter(|row| index + 1 < row.len())
                .map(|row| cell_width(&row[index]))
                .max()
                .unwrap_or(0)
                .max(0)
        })
        .collect();
    capped
        .into_iter()
        .map(|row| {
            let last = row.len();
            row.into_iter()
                .enumerate()
                .flat_map(|(index, cell)| {
                    if index + 1 == last {
                        cell
                    } else {
                        let pad = (widths.get(index).copied().unwrap_or(0) - cell_width(&cell))
                            .max(0)
                            + GAP;
                        let mut padded = cell;
                        padded.push(Part::Plain(" ".repeat(pad as usize)));
                        padded
                    }
                })
                .collect()
        })
        .collect()
}

pub(super) fn lit(parts: &[Part]) -> Vec<Part> {
    parts
        .iter()
        .map(|part| match part {
            Part::Plain(text) => {
                if js_trim(text).is_empty() {
                    part.clone()
                } else {
                    tone(Tone::Bold, text.as_str())
                }
            }
            Part::Tone(Tone::Dim, text) => tone(Tone::Bold, text.as_str()),
            other => other.clone(),
        })
        .collect()
}

pub(super) fn words(text: &str, room: i64) -> Vec<String> {
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut used: i64 = 0;
    for word in text.split(' ') {
        let size = width(word) as i64;
        if !row.is_empty() && used + 1 + size > room {
            rows.push(std::mem::replace(&mut row, word.to_string()));
            used = size;
        } else {
            used = if row.is_empty() {
                size
            } else {
                used + 1 + size
            };
            if row.is_empty() {
                row = word.to_string();
            } else {
                row = format!("{row} {word}");
            }
        }
    }
    rows.push(row);
    rows
}

pub(super) fn at_most(mut rows: Vec<String>, count: usize) -> Vec<String> {
    if rows.len() > count {
        let tail = rows.split_off(count - 1).join(" ");
        rows.push(tail);
    }
    rows
}

pub(super) fn span(ms: i64) -> String {
    if ms < MINUTE {
        "<1m".to_string()
    } else if ms < HOUR {
        format!("{}m", ms / MINUTE)
    } else if ms < DAY {
        format!("{}h", ms / HOUR)
    } else {
        format!("{}d", ms / DAY)
    }
}

pub(crate) fn ms_of(iso: &str) -> i64 {
    parse_ms(iso).unwrap_or(0)
}

pub(super) fn age(now: i64, iso: &str) -> String {
    span((now - ms_of(iso)).max(0))
}

fn hints(enter: Option<&str>, switch: Option<&str>, room: i64) -> Vec<Part> {
    let pair = |key: &str, label: &str| -> Vec<Part> {
        vec![
            Part::Plain(key.to_string()),
            tone(Tone::Dim, format!(" {label}")),
        ]
    };
    let open: Vec<Vec<Part>> = enter.map(|verb| pair("enter", verb)).into_iter().collect();
    let with = |rest: Vec<Vec<Part>>| -> Vec<Vec<Part>> {
        let mut pairs = open.clone();
        pairs.extend(rest);
        pairs
    };
    let view = |at: usize, mut pairs: Vec<Vec<Part>>| -> Vec<Vec<Part>> {
        if let Some(label) = switch {
            pairs.insert(at, pair("v", label));
        }
        pairs
    };
    let tiers: Vec<Vec<Part>> = vec![
        with(view(
            2,
            vec![
                pair("↑↓ j/k", "move"),
                pair("←→", "section"),
                pair("i", "inspect"),
                pair("r", "refresh"),
                pair("q/esc", "quit"),
            ],
        )),
        with(view(1, vec![pair("j/k", "move"), pair("q", "quit")])),
        with(vec![pair("q", "quit")]),
    ]
    .into_iter()
    .map(|pairs| {
        let mut parts = Vec::new();
        for (index, pair) in pairs.into_iter().enumerate() {
            if index > 0 {
                parts.push(tone(Tone::Dim, " · "));
            }
            parts.extend(pair);
        }
        parts
    })
    .collect();
    let at = tiers
        .iter()
        .position(|tier| cell_width(tier) <= room)
        .unwrap_or(tiers.len() - 1);
    tiers.into_iter().nth(at).unwrap_or_default()
}

fn decided_entry() -> Entry {
    Entry {
        kind: EntryKind::Decided,
        id: "decided".to_string(),
        name: "Décidé pour toi".to_string(),
        session: None,
        group: Stage::Needs.group(),
    }
}

fn pane_entry(pane: &BoardPane) -> Entry {
    Entry {
        kind: EntryKind::Pane,
        id: pane.session.clone(),
        name: clean(&pane.name),
        session: None,
        group: PANES_GROUP,
    }
}

fn entries_of(snapshot: &Snapshot, all: &Topics) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut listed = false;
    for topic in &all.list {
        if topic.stage != Stage::Needs && !listed {
            listed = true;
            if !snapshot.decided.is_empty() {
                entries.push(decided_entry());
            }
        }
        entries.push(topic.entry());
    }
    if !listed && !snapshot.decided.is_empty() {
        entries.push(decided_entry());
    }
    entries.extend(all.others.iter().map(pane_entry));
    entries
}

/// Every need the daemon listed, from the raw `needsYou` lists in the order
/// of `needs_text`: one entry per question, proposal, unknown, blocked pane
/// and trust step, each list followed by a `More` entry when the daemon cut it.
/// Topics fold a thread's questions into one and drop attached blocked panes,
/// so they cannot be the source.
pub fn need_entries(snapshot: &Snapshot) -> Vec<Entry> {
    let needs = &snapshot.needs_you;
    let group = Stage::Needs.group();
    let mut entries = Vec::new();
    let mut list = |kind: EntryKind, word: &str, more: usize, items: Vec<(&str, String)>| {
        entries.extend(items.into_iter().map(|(id, name)| Entry {
            kind,
            id: id.to_string(),
            name,
            session: None,
            group,
        }));
        if more > 0 {
            entries.push(Entry {
                kind: EntryKind::More,
                id: word.to_string(),
                name: format!("{word}: {more} more not listed"),
                session: None,
                group,
            });
        }
    };
    list(
        EntryKind::Question,
        "question",
        needs.questions.more,
        needs
            .questions
            .items
            .iter()
            .map(|item| (item.id.as_str(), clean(asker_label(item))))
            .collect(),
    );
    list(
        EntryKind::Proposal,
        "proposal",
        needs.proposals.more,
        needs
            .proposals
            .items
            .iter()
            .map(|item| (item.id.as_str(), clean(&item.tool)))
            .collect(),
    );
    list(
        EntryKind::Unknown,
        "unknown",
        needs.unknown.more,
        needs
            .unknown
            .items
            .iter()
            .map(|item| (item.id.as_str(), clean(&item.tool)))
            .collect(),
    );
    list(
        EntryKind::Blocked,
        "blocked",
        needs.blocked.more,
        needs
            .blocked
            .items
            .iter()
            .map(|item| (item.session.as_str(), clean(&item.name)))
            .collect(),
    );
    list(
        EntryKind::Trust,
        "trust",
        needs.trust.more,
        needs
            .trust
            .items
            .iter()
            .map(|item| (item.repo.as_str(), clean(&item.project)))
            .collect(),
    );
    entries
}

/// What the You list says beside an entry: its text and its age.
pub fn need_fact(snapshot: &Snapshot, entry: &Entry) -> (String, Option<String>) {
    let needs = &snapshot.needs_you;
    let now = ms_of(&snapshot.at);
    match entry.kind {
        EntryKind::Question => needs
            .questions
            .items
            .iter()
            .find(|item| item.id == entry.id)
            .map_or_else(Default::default, |item| {
                (clean(&item.text), Some(age(now, &item.created_at)))
            }),
        EntryKind::Proposal | EntryKind::Unknown => {
            let list = if entry.kind == EntryKind::Proposal {
                &needs.proposals
            } else {
                &needs.unknown
            };
            list.items
                .iter()
                .find(|item| item.id == entry.id)
                .map_or_else(Default::default, |item| (clean(&item.summary), None))
        }
        EntryKind::Blocked => (
            "pane blocked".to_string(),
            needs
                .blocked
                .items
                .iter()
                .find(|item| item.session == entry.id)
                .and_then(|item| item.since.as_deref())
                .map(|since| age(now, since)),
        ),
        EntryKind::Trust => (
            format!("cd {} && claude, accept once", shell_word(&entry.id)),
            None,
        ),
        _ => Default::default(),
    }
}

pub(crate) fn need_count(snapshot: &Snapshot, all: &Topics) -> usize {
    all.list
        .iter()
        .filter(|topic| topic.stage == Stage::Needs)
        .map(|topic| topic.decisions.len().max(1))
        .sum::<usize>()
        + hidden_needs(snapshot)
}

#[derive(Debug, Clone, Default)]
pub struct ScreenOptions {
    pub width: i64,
    pub cursor: Option<usize>,
    pub stale: bool,
    pub home: Option<String>,
    pub room: Option<i64>,
    pub switch: Option<&'static str>,
    pub decided: bool,
    pub filter: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardScreen {
    pub header: Vec<Vec<Part>>,
    pub keys: Vec<Vec<Part>>,
    pub rows: Vec<Vec<Part>>,
    pub entries: Vec<(usize, usize)>,
}

struct Builder {
    body: Vec<Vec<Part>>,
    entries: Vec<(usize, usize)>,
    cursor: Option<usize>,
}

impl Builder {
    fn blank(&mut self) {
        if !self.body.is_empty() {
            self.body.push(Vec::new());
        }
    }

    fn heading(&mut self, title: &str, count: Option<usize>, focused: bool) {
        let mut line = vec![if focused {
            tone(Tone::Title, format!("▸ {title}"))
        } else {
            tone(Tone::Bold, title)
        }];
        if let Some(count) = count {
            line.push(dim_label(&format!("  {count}")));
        }
        self.body.push(line);
    }

    fn none(&mut self, text: &str) {
        self.body
            .push(vec![Part::Plain("  ".to_string()), tone(Tone::Dim, text)]);
    }

    fn rest(&mut self, value: usize, indent: &str) {
        if value > 0 {
            self.body.push(vec![
                Part::Plain(indent.to_string()),
                tone(Tone::Dim, format!("+{value} more")),
            ]);
        }
    }

    fn entry(&mut self, lines: impl FnOnce(bool) -> Vec<Vec<Part>>) {
        let selected = self.cursor == Some(self.entries.len());
        let shown = lines(selected);
        self.entries
            .push((self.body.len(), self.body.len() + shown.len() - 1));
        self.body.extend(shown);
    }

    fn row(&mut self, parts: Vec<Part>) {
        self.entry(|selected| vec![prefixed(parts, selected)]);
    }
}

fn prefixed(parts: Vec<Part>, selected: bool) -> Vec<Part> {
    if selected {
        let mut line = vec![Part::Plain("> ".to_string())];
        line.extend(lit(&parts));
        line
    } else {
        let mut line = vec![Part::Plain("  ".to_string())];
        line.extend(parts);
        line
    }
}

fn dim_label(text: &str) -> Part {
    tone(Tone::Dim, text)
}

struct Columns {
    name: i64,
    fact: i64,
    age: i64,
}

fn columns(topics: &[&Topic], room: i64) -> Columns {
    let longest =
        |text: &dyn Fn(&Topic) -> i64| topics.iter().map(|topic| text(topic)).max().unwrap_or(0);
    let name_max = longest(&|topic| width(&topic.name) as i64);
    let fact_max = longest(&|topic| width(&topic.fact) as i64);
    let age = longest(&|topic| topic.age.as_deref().map_or(0, |age| width(age) as i64));
    let avail = (room - 4 - if age > 0 { GAP + age } else { 0 }).max(2);
    let fact_cap = (avail * 2 / 5).max(1);
    let name = name_max.min((avail - GAP - fact_max.min(fact_cap)).max(1));
    let fact = fact_max.min((avail - GAP - name).max(1));
    Columns { name, fact, age }
}

fn padded(mut cell: Vec<Part>, to: i64) -> Vec<Part> {
    let pad = (to - cell_width(&cell)).max(0) + GAP;
    cell.push(Part::Plain(" ".repeat(pad as usize)));
    cell
}

fn mark(topic: &Topic) -> Dot {
    match (topic.stage, topic.kind) {
        (Stage::Needs, EntryKind::Unknown) => ("!", Tone::Alert),
        (Stage::Needs, EntryKind::Blocked) => ("!", Tone::Red),
        (Stage::Needs, _) => ("?", Tone::Red),
        (Stage::Triage, _) => ("○", Tone::Dim),
        (Stage::Progress, _) => ("●", Tone::Yellow),
        (Stage::Checks | Stage::Review, _) => ("○", Tone::Cyan),
        (Stage::Done, _) => ("+", Tone::Green),
        (Stage::Failed, _) => ("!", Tone::Red),
    }
}

fn topic_lines(topic: &Topic, cols: &Columns, room: i64, selected: bool) -> Vec<Vec<Part>> {
    let (glyph, color) = mark(topic);
    let fact_tone = match topic.stage {
        Stage::Needs => Tone::Yellow,
        Stage::Failed => Tone::Red,
        _ => Tone::Dim,
    };
    let mut parts = vec![tone(color, glyph), Part::Plain(" ".to_string())];
    parts.extend(padded(
        cut(&[Part::Plain(topic.name.clone())], cols.name),
        cols.name,
    ));
    let mut fact = cut(&[tone(fact_tone, topic.fact.as_str())], cols.fact);
    if let Some(age) = &topic.age {
        fact = padded(fact, cols.fact);
        let pad = (cols.age - width(age) as i64).max(0);
        fact.push(Part::Plain(" ".repeat(pad as usize)));
        fact.push(dim_label(age));
    }
    parts.extend(fact);
    let mut lines = vec![prefixed(parts, selected)];
    // A one-shot shows its request's first line; other topics only once selected.
    let one_shot = topic.id.starts_with("oneshot:");
    if let Some(excerpt) = topic.excerpt.as_ref().filter(|_| selected || one_shot) {
        let mut rows = words(excerpt, (room - 4).max(1));
        rows = if selected {
            at_most(rows, 2)
        } else {
            rows.into_iter().take(1).collect()
        };
        for row in rows {
            lines.push(vec![Part::Plain(format!("    {row}"))]);
        }
    }
    lines
}

fn decided_lines(
    snapshot: &Snapshot,
    time: &Clock,
    room: i64,
    selected: bool,
    open: bool,
) -> Vec<Vec<Part>> {
    let line = vec![
        Part::Plain("Décidé pour toi".to_string()),
        dim_label(&format!(" · {} · 24 h", snapshot.decided.len())),
    ];
    let mut lines = vec![prefixed(line, selected)];
    if open {
        for decision in &snapshot.decided {
            let text = format!(
                "{} {} · {} → {}",
                time.at(&decision.at),
                clean(&decision.by),
                clean(&decision.what),
                clean(&decision.answer)
            );
            lines.push(vec![
                Part::Plain("    ".to_string()),
                Part::Plain(plain(&cut(&[Part::Plain(text)], (room - 4).max(1)))),
            ]);
        }
    }
    lines
}

fn verb(entry: Option<&Entry>, open: bool) -> Option<&'static str> {
    Some(match entry?.kind {
        EntryKind::Question => "answer",
        EntryKind::Proposal | EntryKind::Unknown => "review",
        EntryKind::Blocked | EntryKind::Pane => "focus",
        EntryKind::Topic if entry?.session.is_some() => "focus",
        EntryKind::Topic => "inspect",
        EntryKind::Decided if open => "fold",
        EntryKind::Decided => "expand",
        EntryKind::Trust | EntryKind::More => return None,
    })
}

fn pane_row(pane: &BoardPane, path: &dyn Fn(&str) -> String) -> Row {
    let mut row: Row = vec![
        dotted(pane_dot(&pane.state), &clean(&pane.name)),
        vec![dim_label(&pane.state)],
        vec![dim_label(&clean(&pane.harness))],
        vec![dim_label(&path(&pane.cwd))],
    ];
    if let Some(pending) = &pane.pending {
        row.push(vec![
            tone(Tone::Yellow, "↻"),
            dim_label(&format!(" pending ({})", clean(pending))),
        ]);
    }
    row
}

pub(crate) fn agent_facts(agent: &BoardAgent, now: i64) -> String {
    let mut facts = vec![match last_run(agent) {
        None => "never ran".to_string(),
        Some(run) => format!(
            "ran {} ago · {}{}",
            age(now, &run.at),
            run.outcome.as_deref().unwrap_or("running"),
            if run.kind == "tick" {
                ""
            } else {
                " · one-shot"
            }
        ),
    }];
    if agent.open_asks > 0 {
        facts.push(format!(
            "{} open ask{}",
            agent.open_asks,
            if agent.open_asks == 1 { "" } else { "s" }
        ));
    }
    if let Some(error) = &agent.last_error {
        facts.push(format!(
            "error {} ago: {}{}",
            age(now, &error.admitted_at),
            error.outcome.as_deref().unwrap_or("unknown"),
            error
                .exit_code
                .map_or_else(String::new, |code| format!(" (exit {code})"))
        ));
    }
    facts.join(" · ")
}

pub(crate) const REQUESTS_MAX: usize = 15;

/// The dashboard's warning rule for a review row: its watcher state or its
/// request, never the stage shown.
fn review_tone(state: Option<&str>, request: Option<&ReviewRequest>) -> Tone {
    let state_warns = state.is_some_and(|state| {
        matches!(
            state,
            "failed" | "interrupted" | "unreadable" | "inconclusive"
        )
    });
    let request_warns = request.is_some_and(|request| {
        request.verdict.as_deref() == Some("inconclusive")
            || request.delivery == "unavailable"
            || request.thread_state.as_deref() == Some("failed")
    });
    if state_warns || request_warns {
        Tone::Red
    } else {
        Tone::Dim
    }
}

pub(crate) fn has_reviews(snapshot: &Snapshot) -> bool {
    snapshot.reviews.is_some() || snapshot.pr_reviews.is_some() || {
        let listed = listed_requests(snapshot);
        !listed.active.is_empty() || listed.more > 0
    }
}

fn review_rows(build: &mut Builder, snapshot: &Snapshot) {
    let listed = listed_requests(snapshot);
    if let Some(reviews) = &snapshot.reviews {
        let label = dim_label("review-watch");
        match reviews {
            ReviewWatch::Error { error } => build.body.push(vec![
                Part::Plain("  ".to_string()),
                label,
                tone(Tone::Red, format!("  unreadable: {}", clean(error))),
            ]),
            ReviewWatch::Watch {
                off,
                watched,
                prs,
                more,
                watchers,
            } => {
                let mut line = vec![
                    Part::Plain("  ".to_string()),
                    label,
                    Part::Plain(format!("  {watched} watched")),
                ];
                if *off {
                    line.push(tone(Tone::Yellow, " · off"));
                }
                let health = watchers_text(watchers);
                if !health.is_empty() {
                    line.push(Part::Plain(health));
                }
                build.body.push(line);
                for (pr, request) in prs.iter().zip(listed.absorbed.iter()) {
                    let stage = watched_stage(pr, *request);
                    build.body.push(vec![
                        Part::Plain("    ".to_string()),
                        Part::Plain(format!("{}#{}  ", clean(&pr.repo), pr.number)),
                        tone(review_tone(Some(&pr.state), *request), stage),
                        Part::Plain(pr_detail(pr)),
                    ]);
                }
                build.rest(*more, "    ");
            }
        }
    }
    if !listed.active.is_empty() || listed.more > 0 {
        build.body.push(vec![
            Part::Plain("  ".to_string()),
            dim_label("slack requests"),
            Part::Plain(format!("  {}", requests_count(&listed))),
        ]);
        for request in listed.active.iter().take(REQUESTS_MAX) {
            let stage = request_stage(request);
            build.body.push(vec![
                Part::Plain("    ".to_string()),
                Part::Plain(format!("{}#{}  ", clean(&request.repo), request.number)),
                tone(review_tone(None, Some(request)), stage),
                Part::Plain(format!("  {}", request_detail(request))),
            ]);
        }
        build.rest(listed.active.len().saturating_sub(REQUESTS_MAX), "    ");
    }
    if let Some(reviews) = &snapshot.pr_reviews {
        build.body.push(vec![
            Part::Plain("  ".to_string()),
            dim_label("fleet"),
            Part::Plain(format!("  {}", review_count(reviews))),
        ]);
        for review in reviews {
            let state_tone = match review.state.as_str() {
                "failed" => Tone::Red,
                "reviewed" => Tone::Green,
                _ => Tone::Dim,
            };
            build.body.push(vec![
                Part::Plain("    ".to_string()),
                Part::Plain(format!("{}#{}  ", clean(&review.repo), review.number)),
                tone(state_tone, review.state.as_str()),
                Part::Plain(format!("  {}", review_detail(review))),
            ]);
        }
    }
}

/// A routine's facts after its state: last run, exit, missed slots, next slot.
pub(crate) fn routine_fact(row: &RoutineRow, now: i64, time: &Clock) -> String {
    let mut facts = Vec::new();
    match (&row.ended, &row.started) {
        (Some(ended), _) => facts.push(format!("ended {} ago", age(now, ended))),
        (None, Some(started)) => facts.push(format!("started {} ago", age(now, started))),
        (None, None) if row.state == "never" => facts.push("no run yet".to_string()),
        (None, None) => {}
    }
    if let Some(code) = row.exit.filter(|code| *code != 0) {
        facts.push(format!("exit {code}"));
    }
    if let Some(signal) = &row.signal {
        facts.push(format!("signal {}", clean(signal)));
    }
    if row.missed > 0 {
        facts.push(format!("{} missed", row.missed));
    }
    if row.schedule_unknown {
        facts.push("schedule unknown".to_string());
    } else if let Some(next) = &row.next {
        facts.push(format!("next {}", time.day(next)));
    }
    match row.state.as_str() {
        "unwrapped" => facts.push("the plist lost the wrapper".to_string()),
        "unreadable" => facts.push(clean(row.reason.as_deref().unwrap_or("unreadable"))),
        _ => {}
    }
    facts.join(" · ")
}

fn routine_tone(row: &RoutineRow) -> Tone {
    match row.state.as_str() {
        "failed" | "interrupted" | "unreadable" | "unwrapped" => Tone::Red,
        _ if row.attention => Tone::Yellow,
        "running" => Tone::Cyan,
        "ok" => Tone::Green,
        _ => Tone::Dim,
    }
}

/// The `Routines` section: body rows, attention first as the daemon orders them.
fn routine_rows(build: &mut Builder, routines: &Routines, now: i64, time: &Clock) {
    build.blank();
    match routines {
        Routines::Error { error } => {
            build.heading("Routines", None, false);
            build.body.push(vec![
                Part::Plain("  ".to_string()),
                tone(Tone::Red, format!("unreadable: {}", clean(error))),
            ]);
        }
        Routines::Rows { rows, more } => {
            build.heading("Routines", Some(rows.len() + more), false);
            if rows.is_empty() {
                build.none("No routine recorded.");
            }
            for row in rows {
                let mut line = vec![
                    Part::Plain(format!("  {}  ", clean(&row.name))),
                    tone(routine_tone(row), row.state.as_str()),
                    dim_label(&format!("  {}", routine_fact(row, now, time))),
                ];
                if let Some(summary) = row.summary.as_deref().map(clean).filter(|s| !s.is_empty()) {
                    line.push(dim_label(&format!(" · {summary}")));
                }
                build.body.push(line);
            }
            build.rest(*more, "  ");
        }
    }
}

/// The most rows a `Pull requests` group shows before `+N more`.
pub(crate) const PR_ROWS: usize = 10;

/// `<total> · <forYou> for you`, after the `Pull requests` title.
pub(crate) fn pr_counts(prs: &PrOverview) -> String {
    format!("{} · {} for you", prs.total, prs.for_you)
}

/// What limits the section: a cut search, a stale GitHub read.
pub(crate) fn pr_notes(snapshot: &Snapshot, prs: &PrOverview, now: i64) -> Vec<String> {
    let mut notes = Vec::new();
    if prs.total > prs.read {
        notes.push(format!("{} of {} read", prs.read, prs.total));
    }
    if snapshot
        .sources
        .iter()
        .any(|source| source.name == "github" && source.stale)
    {
        notes.push(format!(
            "GitHub read {} ago · stale",
            age(now, &prs.read_at)
        ));
    }
    notes
}

/// A row's fact, then the thread holding a blocked or feedback PR, then its age.
pub(crate) fn pr_fact(group: &PrGroup, row: &PrRow, now: i64) -> String {
    format!("{}{}", clean(&row.fact), pr_tail(group, row, now))
}

/// Whether a group's rows say which thread holds their PR.
pub(crate) fn pr_handled(group: &PrGroup) -> bool {
    matches!(group.key.as_str(), "blocked" | "feedback")
}

/// What follows a row's fact: ` · thread <slug> · <state>` or ` · no fleet thread` on a
/// blocked or feedback row, then ` · <kind> <age>`.
pub(crate) fn pr_tail(group: &PrGroup, row: &PrRow, now: i64) -> String {
    let mut fact = String::new();
    if pr_handled(group) {
        match &row.thread {
            Some(thread) => fact.push_str(&format!(
                " · thread {} · {}",
                clean(&thread.slug),
                clean(&thread.state)
            )),
            None => fact.push_str(" · no fleet thread"),
        }
    }
    if let Some(since) = &row.since {
        fact.push_str(&format!(
            " · {} {}",
            clean(&row.since_kind),
            age(now, since)
        ));
    }
    fact
}

pub(crate) fn pr_tone(key: &str) -> Tone {
    match key {
        "merge" => Tone::Green,
        "blocked" => Tone::Red,
        "feedback" => Tone::Yellow,
        "announce" => Tone::Cyan,
        _ => Tone::Dim,
    }
}

/// The `Pull requests` section: body rows, never cursor entries, so it comes after the last
/// entry, where scrolling past the end reaches every row (`layout::follow` only keeps the
/// selected entry in view).
fn pr_rows(build: &mut Builder, snapshot: &Snapshot, prs: &PrOverview, now: i64, room: i64) {
    build.blank();
    build.body.push(vec![
        tone(Tone::Bold, "Pull requests"),
        dim_label(&format!("  {}", pr_counts(prs))),
    ]);
    for note in pr_notes(snapshot, prs, now) {
        build.body.push(vec![
            Part::Plain("  ".to_string()),
            tone(Tone::Yellow, note),
        ]);
    }
    for group in prs.groups.iter().filter(|group| group.count > 0) {
        build.body.push(vec![
            Part::Plain("  ".to_string()),
            tone(pr_tone(&group.key), clean(&group.title)),
            dim_label(&format!("  {}", group.count)),
        ]);
        if group.key == "progress" {
            continue;
        }
        for row in group.items.iter().take(PR_ROWS) {
            let label = format!("    {}#{}  ", clean(&row.repo), row.number);
            let fact = pr_fact(group, row, now);
            let title_room = room - width(&label) as i64 - width(&fact) as i64 - GAP;
            let mut line = vec![Part::Plain(label)];
            if title_room >= 8 {
                line.extend(cut(&[Part::Plain(clean(&row.title))], title_room));
                line.push(Part::Plain(" ".repeat(GAP as usize)));
            }
            line.push(tone(pr_tone(&group.key), fact));
            build.body.push(line);
        }
        build.rest(group.count.saturating_sub(PR_ROWS), "    ");
    }
}

pub fn board_screen(
    snapshot: &Snapshot,
    options: &ScreenOptions,
) -> Result<BoardScreen, RenderError> {
    let now = ms_of(&snapshot.at);
    let time = try_clock(&snapshot.timezone)?;
    let path = home_path(options.home.as_deref());
    let full = options.width.max(1);
    let room = options.room.unwrap_or(options.width).max(1);
    let all = topics(snapshot);
    let filter = options.filter.as_deref();
    let shown: Vec<&Topic> = all
        .list
        .iter()
        .filter(|topic| filter.is_none_or(|wanted| matches(topic, wanted)))
        .collect();
    let entries = if filter.is_some() {
        Vec::new()
    } else {
        entries_of(snapshot, &all)
    };
    let selected_entry = options.cursor.and_then(|cursor| entries.get(cursor));
    let focus = selected_entry.map(|entry| entry.group);
    let cols = columns(&shown, room);
    let mut build = Builder {
        body: Vec::new(),
        entries: Vec::new(),
        cursor: options.cursor,
    };
    let more = hidden_needs(snapshot);
    for stage in Stage::ALL {
        let group: Vec<&Topic> = shown
            .iter()
            .copied()
            .filter(|topic| topic.stage == stage)
            .collect();
        let decided = stage == Stage::Needs && filter.is_none() && !snapshot.decided.is_empty();
        if group.is_empty() && (filter.is_some() || stage != Stage::Needs) {
            continue;
        }
        build.blank();
        let count = group.len() + if stage == Stage::Needs { more } else { 0 };
        build.heading(stage.title(), Some(count), focus == Some(stage.group()));
        if group.is_empty() {
            build.none("Nothing needs you.");
        }
        for topic in group {
            build.entry(|selected| topic_lines(topic, &cols, room, selected));
        }
        if stage == Stage::Needs {
            build.rest(more, "  ");
        }
        if decided {
            build.entry(|selected| decided_lines(snapshot, &time, room, selected, options.decided));
        }
    }
    if filter.is_none() {
        if !all.others.is_empty() {
            build.blank();
            build.heading(
                "Other panes",
                Some(all.others.len()),
                focus == Some(PANES_GROUP),
            );
            let rows: Vec<Row> = all
                .others
                .iter()
                .map(|pane| pane_row(pane, &path))
                .collect();
            for parts in align(rows, 3) {
                build.row(parts);
            }
        }
        if let Some(Some(prs)) = &snapshot.prs {
            pr_rows(&mut build, snapshot, prs, now, room);
        }
        if !snapshot.agents.is_empty() {
            build.blank();
            build.heading("Agents", Some(snapshot.agents.len()), false);
            for agent in &snapshot.agents {
                let mut line = vec![Part::Plain("  ".to_string())];
                line.extend(dotted(agent_dot(agent), &clean(&agent.name)));
                if let Some(project) = &agent.project {
                    line.push(dim_label(&format!(" · {}", clean(project))));
                }
                line.push(dim_label(&format!(" · {}", agent_facts(agent, now))));
                build.body.push(line);
            }
        }
        if has_reviews(snapshot) {
            build.blank();
            build.heading("Reviews", None, false);
            review_rows(&mut build, snapshot);
        }
        if let Some(routines) = &snapshot.routines {
            routine_rows(&mut build, routines, now, &time);
        }
        if let Some(brief) = &snapshot.brief {
            build.blank();
            build.heading("Brief", None, false);
            build.body.push(vec![dim_label(&format!(
                "  away {} h, since {}",
                hours_away(&brief.since, &brief.until),
                time.day(&brief.since)
            ))]);
            for line in brief_text(brief) {
                build.body.push(vec![Part::Plain(format!("  {line}"))]);
            }
            for line in &brief.changes {
                build.body.push(vec![
                    Part::Plain("  ".to_string()),
                    dim_label("·"),
                    Part::Plain(format!(" {}", clean(line))),
                ]);
            }
        }
    }
    let needing = need_count(snapshot, &all);
    let work = all.list.iter().filter(|topic| topic.is_work()).count();
    let mut left: Vec<Part> = vec![
        tone(Tone::Title, "fleet"),
        dim_label(&format!(" · {}", time.at(&snapshot.at))),
        dim_label(&format!(
            " · {work} work item{}",
            if work == 1 { "" } else { "s" }
        )),
    ];
    if snapshot.paused {
        left.push(dim_label(" · "));
        left.push(tone(Tone::Yellow, "paused"));
    }
    if options.stale {
        left.push(dim_label(" · "));
        left.push(tone(Tone::Red, "stale"));
    }
    let need: Vec<Part> = if needing > 0 {
        vec![
            tone(Tone::Red, "?"),
            Part::Plain(format!(" {}", needs_you(needing))),
        ]
    } else {
        Vec::new()
    };
    let memory = dim_label(&format!("daemon {} MB", rounded_mb(snapshot)));
    let with_memory: Vec<Part> = if need.is_empty() {
        vec![memory.clone()]
    } else {
        let mut parts = need.clone();
        parts.push(dim_label(" · "));
        parts.push(memory.clone());
        parts
    };
    let right: Vec<Part> = [with_memory, need]
        .into_iter()
        .find(|parts| cell_width(&left) + GAP + cell_width(parts) <= full)
        .unwrap_or_default();
    let gap = " ".repeat((full - cell_width(&left) - cell_width(&right)).max(0) as usize);
    let header = if right.is_empty() {
        left
    } else {
        let mut parts = left;
        parts.push(Part::Plain(gap));
        parts.extend(right);
        parts
    };
    Ok(BoardScreen {
        header: vec![header, Vec::new()],
        keys: vec![
            Vec::new(),
            hints(verb(selected_entry, options.decided), options.switch, full),
        ],
        rows: build.body,
        entries: build.entries,
    })
}

pub fn render_board(
    snapshot: &Snapshot,
    width_cols: i64,
    home: Option<&str>,
) -> Result<Vec<String>, RenderError> {
    listed(snapshot, width_cols, home, None)
}

fn listed(
    snapshot: &Snapshot,
    width_cols: i64,
    home: Option<&str>,
    filter: Option<&str>,
) -> Result<Vec<String>, RenderError> {
    let screen = board_screen(
        snapshot,
        &ScreenOptions {
            width: width_cols,
            home: home.map(str::to_string),
            filter: filter.map(str::to_string),
            ..ScreenOptions::default()
        },
    )?;
    let mut lines = vec![plain(&screen.header[0]), String::new()];
    lines.extend(screen.rows.iter().map(|row| plain(row)));
    Ok(lines
        .into_iter()
        .map(|line| paint(&[Part::Plain(line)], width_cols, PaintOptions::default()))
        .collect())
}

pub fn render_topo(
    snapshot: &Snapshot,
    filter: Option<&str>,
    width_cols: i64,
    home: Option<&str>,
) -> Result<Option<Vec<String>>, RenderError> {
    let Some(wanted) = filter else {
        let mut lines = render_board(snapshot, width_cols, home)?;
        lines.extend(after_blank(elsewhere(snapshot, |_| true)));
        lines.extend(after_blank(proposals_elsewhere(snapshot)));
        lines.extend(after_blank(lost_starts(snapshot)));
        lines.extend(trust_steps(&topics(snapshot).list));
        return Ok(Some(lines));
    };
    let found: Vec<Topic> = topics(snapshot)
        .list
        .into_iter()
        .filter(|topic| matches(topic, wanted))
        .collect();
    let word = wanted.to_lowercase();
    let there = elsewhere(snapshot, |name| name.to_lowercase().contains(&word));
    if found.is_empty() {
        return Ok((!there.is_empty()).then_some(there));
    }
    let mut lines = listed(snapshot, width_cols, home, Some(wanted))?;
    lines.extend(after_blank(there));
    let mut urls: Vec<&str> = Vec::new();
    for member in found.iter().flat_map(|topic| &topic.members) {
        if let Some(url) = member.thread.pr.as_ref().and_then(|pr| pr.url.as_deref())
            && !urls.contains(&url)
        {
            urls.push(url);
        }
    }
    if !urls.is_empty() {
        lines.push(String::new());
        lines.extend(urls.iter().map(|url| format!("PR {url}")));
    }
    lines.extend(trust_steps(&found));
    Ok(Some(lines))
}

/// The threads on another machine whose `project/slug` is wanted, but for one
/// already among the others and just read. The owner needs the topic, never the
/// machine.
fn elsewhere(snapshot: &Snapshot, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    snapshot
        .elsewhere
        .iter()
        .filter_map(|thread| {
            let is = thread.view.as_ref().map_or("", |view| view.is.as_str());
            let old = thread.old();
            if is == "shown" && !old {
                return None;
            }
            let name = clean(&format!("{}/{}", thread.project, thread.slug));
            let error = thread.error.as_deref().map(clean);
            let why = error.map_or(String::new(), |error| format!(": {error}"));
            let stale = match is {
                _ if old => ", not read since",
                "cut" => ", too large to show",
                _ => "",
            };
            wanted(&name)
                .then(|| format!("{name} on another machine, {}{stale}{why}", thread.state))
        })
        .collect()
}

fn proposals_elsewhere(snapshot: &Snapshot) -> Vec<String> {
    let line = |waiting: &ProposalsElsewhere| {
        let (s, wait) = if waiting.count == 1 {
            ("", "waits")
        } else {
            ("s", "wait")
        };
        let stale = if waiting.stale {
            ", not read since"
        } else {
            ""
        };
        format!(
            "{} proposal{s} {wait} on another machine{stale}: they cannot be decided from here yet",
            waiting.count
        )
    };
    snapshot.proposals_elsewhere.iter().map(line).collect()
}

/// The starts sent to another machine that have no confirmed thread.
fn lost_starts(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .lost_starts
        .iter()
        .map(|start| {
            let name = clean(&format!("{}/{}", start.project, start.slug));
            match &start.error {
                Some(error) => format!("{name} never started, start it again: {}", clean(error)),
                None => format!("{name}: its start is not confirmed yet"),
            }
        })
        .collect()
}

fn after_blank(lines: Vec<String>) -> Vec<String> {
    if lines.is_empty() {
        return lines;
    }
    std::iter::once(String::new()).chain(lines).collect()
}

/// The manual step of each trust need, after a blank line: no verb takes
/// trust, the owner accepts Claude's folder prompt once.
fn trust_steps(topics: &[Topic]) -> Vec<String> {
    let steps: Vec<String> = topics
        .iter()
        .filter(|topic| topic.kind == EntryKind::Trust)
        .map(|topic| {
            format!(
                "trust {}: cd {} && claude, accept once",
                topic.name,
                shell_word(&topic.id)
            )
        })
        .collect();
    if steps.is_empty() {
        return steps;
    }
    std::iter::once(String::new()).chain(steps).collect()
}

/// A control or format character: it moves the cursor, hides text or
/// reorders it, so `shell_word` never prints one raw.
static UNSEEN: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"[\p{Cc}\p{Cf}]").expect("valid pattern")
});

/// `path` as one shell word that reads back byte for byte: bare when it
/// holds only `[A-Za-z0-9_./-]`, single-quoted with `'` written `'\''` when
/// every character shows as typed, else `$'…'` with `\` and `'` escaped and
/// each control or format character written as its UTF-8 bytes in
/// three-digit octal, so the line can neither drive the terminal nor change
/// the directory.
pub fn shell_word(path: &str) -> String {
    let bare = |c: char| c.is_ascii_alphanumeric() || "_./-".contains(c);
    if !path.is_empty() && path.chars().all(bare) {
        return path.to_string();
    }
    if !UNSEEN.is_match(path) {
        return format!("'{}'", path.replace('\'', "'\\''"));
    }
    let escaped = path.replace('\\', r"\\").replace('\'', r"\'");
    let word = UNSEEN.replace_all(&escaped, |found: &regex::Captures| {
        found[0]
            .bytes()
            .map(|byte| format!("\\{byte:03o}"))
            .collect::<String>()
    });
    format!("$'{word}'")
}

pub fn topic_names(value: serde_json::Value) -> Result<Vec<String>, String> {
    let snapshot = Snapshot::from_value(value)?;
    Ok(topics(&snapshot)
        .list
        .into_iter()
        .map(|topic| topic.name)
        .collect())
}

/// The `fleet topo` lines of a board snapshot `value`; `None` when no topic
/// matches `filter`. Shared by the CLI and the Slack bot.
pub fn topo_text(
    value: serde_json::Value,
    filter: Option<&str>,
    width_cols: i64,
    home: Option<&str>,
) -> Result<Option<Vec<String>>, String> {
    let snapshot = Snapshot::from_value(value)?;
    render_topo(&snapshot, filter, width_cols, home).map_err(|error| error.to_string())
}

/// The CLI command lines that take each pending decision of a board snapshot
/// `value`, after a blank line; none when nothing is pending. Built from the
/// raw `needsYou` lists, so a topic's one visible question or a blocked pane
/// attached to a thread cannot hide an item. Ids are never cut to a width. A
/// trust need has no verb: `render_topo` already prints its manual step.
pub fn needs_text(value: serde_json::Value) -> Result<Vec<String>, String> {
    let needs = Snapshot::from_value(value)?.needs_you;
    let mut lines = Vec::new();
    let mut kind = |name: &str, more: usize, ids: Vec<&String>, line: &dyn Fn(&str) -> String| {
        lines.extend(ids.iter().map(|id| line(&shell_word(id))));
        if more > 0 {
            lines.push(format!("{name}: {more} more not listed"));
        }
    };
    kind(
        "question",
        needs.questions.more,
        needs.questions.items.iter().map(|item| &item.id).collect(),
        &|id| {
            format!(
                "question {id}: fleet context --question {id}, then fleet answer-question {id} --key <key> or --text <text>"
            )
        },
    );
    kind(
        "proposal",
        needs.proposals.more,
        needs.proposals.items.iter().map(|item| &item.id).collect(),
        &|id| {
            format!(
                "proposal {id}: fleet context --proposal {id}, then fleet approve {id} or fleet reject {id} --reason <reason>"
            )
        },
    );
    kind(
        "unknown",
        needs.unknown.more,
        needs.unknown.items.iter().map(|item| &item.id).collect(),
        &|id| {
            format!(
                "unknown {id}: fleet context --proposal {id}, then fleet settle {id} done or fleet settle {id} failed"
            )
        },
    );
    kind(
        "blocked",
        needs.blocked.more,
        needs
            .blocked
            .items
            .iter()
            .map(|item| &item.session)
            .collect(),
        &|id| format!("blocked {id}: fleet jump {id}"),
    );
    if lines.is_empty() {
        return Ok(lines);
    }
    Ok(std::iter::once(String::new()).chain(lines).collect())
}

pub fn render_line(snapshot: &Snapshot) -> String {
    let count = need_count(snapshot, &topics(snapshot));
    let mut parts = vec!["fleet".to_string()];
    if count > 0 {
        parts.push(needs_you(count));
    }
    if snapshot.paused {
        parts.push("paused".to_string());
    }
    parts.join(" · ")
}
