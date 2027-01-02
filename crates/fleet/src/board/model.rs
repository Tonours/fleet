//! The shapes the board reads from the daemon (`BoardSnapshot`, `BoardItem`
//! and what they hold in `src/daemon/board.ts` and `src/storage/db.ts`),
//! deserialized from the JSON the `board` and `item` methods return. A reply
//! that lacks a field the board reads fails here, where the TS fails on the
//! first access.

use crate::storage::db::QuestionFrom;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Destinations advertised by the board are stored, canonical Linear issue links.
pub(crate) fn linear_issue_url(url: &str) -> Option<&str> {
    use regex::Regex;
    use std::sync::LazyLock;
    static ISSUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"\Ahttps://linear\.app/[A-Za-z0-9_-]+/issue/[A-Za-z0-9_]+-[0-9]+(?:/(?:[\p{L}\p{N}_-]|%[A-Fa-f0-9]{2})+)?/?\z"
    ).expect("Linear issue URL")
    });
    static ESCAPED_SEPARATOR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?i)%(2e|2f|5c)").expect("escaped path separator"));
    (ISSUE.is_match(url) && !ESCAPED_SEPARATOR.is_match(url)).then_some(url)
}

/// A key that is there, `null` included, so an older feed reads apart from an empty one.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

impl<'de> Deserialize<'de> for QuestionFrom {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum Raw {
            Agent(String),
            Thread(String),
        }
        Ok(match Raw::deserialize(deserializer)? {
            Raw::Agent(name) => Self::Agent(name),
            Raw::Thread(name) => Self::Thread(name),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardList<T> {
    pub items: Vec<T>,
    pub more: usize,
}

impl<T> Default for BoardList<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            more: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardPane {
    pub session: String,
    pub name: String,
    pub agent: Option<String>,
    pub harness: String,
    pub cwd: String,
    pub state: String,
    pub pending: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardProposal {
    pub id: String,
    pub agent: String,
    pub tool: String,
    pub summary: String,
    pub expires_at: String,
    #[serde(default)]
    pub project: Option<String>,
    /// The args as indented JSON; none when too long for the snapshot or from
    /// a daemon that predates them.
    #[serde(default)]
    pub args: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardTrust {
    pub project: String,
    pub repo: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardBlocked {
    pub session: String,
    pub name: String,
    pub agent: Option<String>,
    pub since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastTick {
    pub admitted_at: String,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastError {
    pub admitted_at: String,
    pub outcome: Option<String>,
    pub exit_code: Option<i64>,
}

/// An agent's newest run: its last tick, or its last other one-shot.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LastRun {
    pub kind: String,
    pub at: String,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardAgent {
    pub name: String,
    pub project: Option<String>,
    #[serde(default)]
    pub last_run: Option<LastRun>,
    pub last_tick: Option<LastTick>,
    pub last_error: Option<LastError>,
    pub open_asks: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ThreadPr {
    pub number: i64,
    #[serde(default)]
    pub title: Option<String>,
    pub state: String,
    pub waiting: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardTicket {
    pub url: Option<String>,
    pub identifier: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TicketItem {
    pub url: Option<String>,
    pub id: String,
    pub identifier: String,
    pub title: String,
    pub project: String,
    pub state: String,
    pub thread: Option<String>,
    pub question: Option<String>,
}

/// A one-shot run (a tick, an ask, a decider or a Slack run), running or ended
/// in the last 30 minutes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardOneShot {
    pub id: String,
    pub agent: Option<String>,
    pub kind: String,
    /// The ask's request, one line and bounded: for local views only.
    pub request: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Decided {
    pub at: String,
    pub by: String,
    pub what: String,
    pub answer: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Only public routing facts and source timestamps belong on a board subject.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct ActorEvidence {
    pub actor: String,
    pub label: String,
    pub reason: String,
    pub at: Option<String>,
}

/// A thread's last tool call and whether its working pane has stopped moving.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadActivity {
    pub tool: Option<String>,
    pub running: bool,
    /// The transcript's last movement.
    pub at: String,
    /// When the last tool call ran, if the transcript says.
    #[serde(default)]
    pub tool_at: Option<String>,
    pub stalled: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardThread {
    #[serde(default)]
    pub ci_history: Vec<crate::storage::db::CiIncident>,
    pub next_actor: Option<ActorEvidence>,
    pub id: String,
    pub project: String,
    pub slug: String,
    pub kind: String,
    pub state: String,
    pub branch: Option<String>,
    pub error: Option<String>,
    pub session: Option<String>,
    /// Whether an agent runs in a thread of another machine, which has no pane
    /// here; none for a thread of this one.
    #[serde(default)]
    pub open: Option<bool>,
    /// What that agent does, as a pane of this machine says it.
    #[serde(default)]
    pub pane: Option<String>,
    /// Since when the terminal of such a thread waits for a key.
    #[serde(default)]
    pub blocked: Option<String>,
    pub pr: Option<ThreadPr>,
    pub pr_ready: Option<bool>,
    pub resolution: Option<String>,
    pub kept: Option<String>,
    pub parent: Option<String>,
    #[serde(default)]
    pub ticket: Option<BoardTicket>,
    #[serde(default)]
    pub limited_until: Option<String>,
    #[serde(default)]
    pub activity: Option<ThreadActivity>,
    #[serde(default)]
    pub wake: Option<String>,
    #[serde(default)]
    pub checks: Option<String>,
    #[serde(default)]
    pub review: Option<String>,
    /// The progress line the thread's agent wrote, and when.
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub note_at: Option<String>,
    /// The live relay of the thread, none without one or once stopped.
    #[serde(default)]
    pub relay: Option<ThreadRelay>,
    /// The steps recorded for the thread and their estimate; absent from a
    /// snapshot that predates them and from a thread without rows.
    #[serde(default)]
    pub progress: Option<ThreadProgress>,
    /// Whether this thread runs on another machine. Only
    /// `adopt_for_desktop` says it, never a read.
    #[serde(skip)]
    pub remote: bool,
}

/// A thread's recorded steps (`threads.items[].progress`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadProgress {
    /// The last 12 stage values, oldest first.
    pub visits: Vec<String>,
    pub active_ms: ActiveMs,
    /// An escalated question of the thread is open.
    pub waiting: bool,
    /// The resolved threads the estimate learned from, 0 to 20.
    pub sample: i64,
    #[serde(default)]
    pub estimate: Option<StepEstimate>,
}

/// Active time per working step, owner waits taken out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct ActiveMs {
    pub progress: i64,
    pub checks: i64,
    pub review: i64,
}

/// How far a thread is and how long it has left, at the snapshot's `at`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepEstimate {
    pub elapsed_ms: i64,
    pub remaining_ms: i64,
    pub percent: i64,
    pub late: bool,
}

/// A thread's relay: its phase and the adversary runs used of the cap.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRelay {
    pub phase: String,
    pub runs: i64,
    pub run_cap: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardBrief {
    pub since: String,
    pub until: String,
    pub synthesis: Option<Vec<String>>,
    pub note: Option<String>,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPr {
    pub repo: String,
    pub number: i64,
    pub state: String,
    pub sha: Option<String>,
    pub mode: Option<String>,
    pub attempt: Option<i64>,
    pub exit_code: Option<i64>,
    pub updated_at: Option<String>,
    pub approval_pending: bool,
    pub clean: bool,
    pub too_big: Option<String>,
    #[serde(default)]
    pub seen_sha: Option<String>,
    #[serde(default)]
    pub seen_at: Option<String>,
    /// `watcher` (or legacy `etabli`); absent from a snapshot that predates the field.
    #[serde(default)]
    pub source: Option<String>,
    /// The reason of a `skipped` state.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatcherHealth {
    pub name: String,
    pub health: String,
    #[serde(default)]
    pub last_tick: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ReviewWatch {
    Error {
        error: String,
    },
    Watch {
        off: bool,
        watched: i64,
        prs: Vec<ReviewPr>,
        more: usize,
        #[serde(default)]
        watchers: Vec<WatcherHealth>,
    },
}

/// One routine of `[sources] routines` (`sources::routines::RoutineRow`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineRow {
    pub name: String,
    pub label: Option<String>,
    pub state: String,
    pub reason: Option<String>,
    pub started: Option<String>,
    pub ended: Option<String>,
    pub exit: Option<i64>,
    pub signal: Option<String>,
    pub summary: Option<String>,
    pub next: Option<String>,
    pub missed: usize,
    pub schedule_unknown: bool,
    pub attention: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Routines {
    Error { error: String },
    Rows { rows: Vec<RoutineRow>, more: usize },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReviewRecord {
    pub repo: String,
    pub number: i64,
    pub head: String,
    pub state: String,
    pub note: Option<String>,
    pub verdict: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRequest {
    pub id: String,
    pub repo: String,
    pub number: i64,
    pub head: String,
    pub executor: String,
    pub thread_state: Option<String>,
    pub intake: String,
    pub verifying: bool,
    pub verdict: Option<String>,
    pub delivery: String,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NeedsYou {
    pub unknown: BoardList<BoardProposal>,
    pub proposals: BoardList<BoardProposal>,
    pub questions: BoardList<Question>,
    pub blocked: BoardList<BoardBlocked>,
    pub kept: BoardList<BoardThread>,
    pub trust: BoardList<BoardTrust>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    pub rss_bytes: f64,
    /// When the daemon started (ISO); absent from an older daemon.
    #[serde(default)]
    pub started_at: Option<String>,
}

/// When a polled source (`github`, `linear`, `watcher`) was last read, and
/// whether that is older than its limit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRead {
    pub name: String,
    pub read_at: Option<String>,
    pub limit_ms: i64,
    pub stale: bool,
}

/// The thread holding a PR's branch when the snapshot was taken.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PrThread {
    pub slug: String,
    pub state: String,
}

/// One open PR of the owner in the `Pull requests` section.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrRow {
    pub repo: String,
    pub number: i64,
    pub url: String,
    pub title: String,
    pub fact: String,
    pub since: Option<String>,
    /// `approved` or `opened`.
    pub since_kind: String,
    pub thread: Option<PrThread>,
    /// Whether the owner acts next; absent from an older daemon.
    pub for_you: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PrGroup {
    #[serde(rename = "forYou")]
    pub for_you: Option<usize>,
    /// `merge`, `feedback`, `blocked`, `announce`, `waiting` or `progress`.
    pub key: String,
    pub title: String,
    pub count: usize,
    pub items: Vec<PrRow>,
}

/// The owner's open PRs by next action (`docs/board.md` § Pull requests).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrOverview {
    pub read_at: String,
    /// GitHub's count of open PRs; more than `read` when the search was cut.
    pub total: i64,
    pub read: i64,
    pub for_you: i64,
    pub groups: Vec<PrGroup>,
    /// The PRs whose review is requested from the owner; none from a daemon
    /// that did not read them.
    #[serde(default)]
    pub requests: Option<Vec<RequestedPr>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestedPr {
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub author: String,
    pub created_at: Option<String>,
}

/// A thread start sent to another machine that has no confirmed thread.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LostStart {
    pub project: String,
    pub slug: String,
    pub machine: String,
    pub at: String,
    /// Why nothing started; `None` while the machine may still have it.
    pub error: Option<String>,
}

/// A thread that runs on another machine, as last read there.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadElsewhere {
    pub thread: String,
    pub project: String,
    pub slug: String,
    pub machine: String,
    pub state: String,
    pub error: Option<String>,
    pub read_at: String,
    /// Its machine has not answered for a while.
    pub stale: bool,
    /// Hub dispatch id; present only for internal desktop projection.
    #[serde(default)]
    pub dispatch: Option<String>,
    /// `thread` or `discussion`; present only for internal desktop projection.
    #[serde(default)]
    pub kind: Option<String>,
    /// Branch recorded on the hub dispatch; present only for internal desktop projection.
    #[serde(default)]
    pub branch: Option<String>,
    /// What the thread shows, given to the owner alone.
    #[serde(default)]
    pub view: Option<ElsewhereView>,
}

impl ThreadElsewhere {
    /// Its state or what it shows was not read for a while.
    pub fn old(&self) -> bool {
        self.stale || self.view.as_ref().is_some_and(|view| view.stale)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ElsewhereView {
    /// `unread`, `shown`, `gone` or `cut`.
    pub is: String,
    #[serde(default)]
    pub stale: bool,
    /// Moved to the threads and the questions of the snapshot by `adopt`.
    #[serde(default)]
    pub thread: Option<Value>,
}

/// The proposals that wait on other machines.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ProposalsElsewhere {
    /// Moved to those of the snapshot by `adopt`.
    pub items: Vec<Value>,
    pub count: usize,
    /// How many of them come from a machine that no longer answers.
    pub stale: usize,
    /// Whether a machine could not be read, with no list of it that still holds.
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at: String,
    pub timezone: String,
    pub paused: bool,
    #[serde(default)]
    pub desktop_quiet: bool,
    pub daemon: DaemonInfo,
    pub needs_you: NeedsYou,
    pub panes: Vec<BoardPane>,
    pub threads: BoardList<BoardThread>,
    /// Absent when there is none.
    #[serde(default)]
    pub lost_starts: Vec<LostStart>,
    /// Absent when there is none.
    #[serde(default)]
    pub elsewhere: Vec<ThreadElsewhere>,
    /// Absent when there is none.
    #[serde(default)]
    pub proposals_elsewhere: Option<ProposalsElsewhere>,
    #[serde(default)]
    pub tickets: BoardList<TicketItem>,
    #[serde(default)]
    pub recent: BoardList<BoardThread>,
    #[serde(default)]
    pub decided: Vec<Decided>,
    #[serde(default)]
    pub one_shots: BoardList<BoardOneShot>,
    pub agents: Vec<BoardAgent>,
    pub brief: Option<BoardBrief>,
    pub reviews: Option<ReviewWatch>,
    pub pr_reviews: Option<Vec<ReviewRecord>>,
    /// Absent without `[sources] routines`.
    #[serde(default)]
    pub routines: Option<Routines>,
    #[serde(default)]
    pub scheduled_tasks: Option<Vec<Value>>,
    #[serde(default)]
    pub review_requests: Option<BoardList<ReviewRequest>>,
    #[serde(default)]
    pub sources: Vec<SourceRead>,
    /// `None` from an older daemon that has no `prs`; `Some(None)` before the first PR read,
    /// without `gh` or without watched repositories.
    #[serde(default, deserialize_with = "present")]
    pub prs: Option<Option<PrOverview>>,
    /// The `mode` reply; absent from an older daemon.
    #[serde(default)]
    pub mode: Option<ModeView>,
}

/// The running mode (`None`: the base config), whether the mode file names
/// another one, the modes `fleet.toml` has, why a mode is held off, how many
/// open sessions still move onto the running mode, and how many a switch to
/// each other mode would move.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeView {
    pub mode: Option<String>,
    pub pending: bool,
    pub modes: Vec<String>,
    pub mode_error: Option<String>,
    pub stale: usize,
    #[serde(default)]
    pub moves: std::collections::BTreeMap<String, usize>,
}

impl Snapshot {
    pub fn from_value(value: Value) -> Result<Self, String> {
        let mut snapshot: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        snapshot.adopt();
        Ok(snapshot)
    }

    /// Puts the threads of other machines that were read among those of this
    /// one, with their questions and their proposals. A thread that this version
    /// cannot read, or whose id is taken, stays in `elsewhere` alone, and such a
    /// proposal is one more that is not listed.
    fn adopt(&mut self) {
        let needs = &mut self.needs_you;
        if let Some(waiting) = &mut self.proposals_elsewhere {
            needs.proposals.more += waiting.count;
            for item in std::mem::take(&mut waiting.items) {
                let unknown = item["status"] == "unknown";
                let Ok(item) = serde_json::from_value::<BoardProposal>(item) else {
                    continue;
                };
                let mut known = needs.unknown.items.iter().chain(&needs.proposals.items);
                if known.any(|other| other.id == item.id) {
                    continue;
                }
                needs.proposals.more = needs.proposals.more.saturating_sub(1);
                let list = if unknown {
                    &mut needs.unknown
                } else {
                    &mut needs.proposals
                };
                list.items.push(item);
            }
        }
        for row in &mut self.elsewhere {
            let Some(mut view) = row.view.as_mut().and_then(|view| view.thread.take()) else {
                continue;
            };
            let questions = serde_json::from_value(view["questions"].take());
            view["project"] = row.project.clone().into();
            view["slug"] = row.slug.clone().into();
            view["kind"] = "thread".into();
            let thread = serde_json::from_value::<BoardThread>(view);
            let ended = self.needs_you.kept.items.iter().chain(&self.recent.items);
            let mut known = self.threads.items.iter().chain(ended);
            let (Ok(thread), Ok(questions)) = (thread, questions) else {
                row.view = None;
                continue;
            };
            if known.any(|other| other.id == thread.id) {
                row.view = None;
                continue;
            }
            let questions: Vec<Question> = questions;
            self.needs_you.questions.items.extend(questions);
            if thread.state == "resolved" && thread.kept.is_some() {
                self.needs_you.kept.items.push(thread);
            } else {
                self.threads.items.push(thread);
            }
        }
    }

    /// Adopts placed threads into the desktop snapshot for the owner alone,
    /// without remote questions or proposals, dropping ids shared across
    /// machines or with local threads, and validating every remote string.
    pub(crate) fn adopt_for_desktop(&mut self) {
        use std::collections::{HashMap, HashSet};

        let local_ids: HashSet<String> = self
            .threads
            .items
            .iter()
            .chain(&self.needs_you.kept.items)
            .chain(&self.recent.items)
            .map(|thread| thread.id.clone())
            .collect();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for row in &self.elsewhere {
            *counts.entry(row.thread.clone()).or_insert(0) += 1;
        }
        for row in &mut self.elsewhere {
            if local_ids.contains(&row.thread)
                || counts.get(&row.thread).copied().unwrap_or(0) != 1
                || !valid_remote_id(&row.thread)
            {
                continue;
            }
            if row.view.as_ref().is_some_and(|view| view.is == "gone") {
                continue;
            }
            let view = row
                .view
                .as_mut()
                .filter(|view| view.is == "shown")
                .and_then(|view| view.thread.take())
                .filter(|view| view["id"].as_str() == Some(row.thread.as_str()));
            let Some(thread) = build_remote_thread(row, view.as_ref()) else {
                continue;
            };
            if thread.state == "resolved" && thread.kept.is_some() {
                self.needs_you.kept.items.push(thread);
            } else {
                self.threads.items.push(thread);
            }
        }
    }
}

fn valid_remote_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.chars().any(char::is_whitespace)
        && super::render::clean(id) == id
}

fn valid_remote_branch(branch: &str) -> Option<String> {
    if branch.is_empty()
        || branch.len() > 256
        || branch.chars().any(char::is_whitespace)
        || super::render::clean(branch) != branch
    {
        return None;
    }
    Some(branch.to_string())
}

fn clean_cut(text: &str, max_chars: usize) -> String {
    super::render::clean(text).chars().take(max_chars).collect()
}

/// The words of another machine without its absolute paths, which say nothing here.
fn without_paths(text: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static PATHS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(^|[\s"'`(\[<=:,]|file://[^\s/]*)~?/[^\s/"'`)\]>,][^\s"'`)\]>,]*"#)
            .expect("absolute paths")
    });
    PATHS.replace_all(text, "$1…").into_owned()
}

fn clean_cut_opt(text: Option<&str>, max_chars: usize) -> Option<String> {
    let cleaned = clean_cut(&without_paths(text?), max_chars);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn valid_remote_iso(value: Option<&str>) -> Option<String> {
    let raw = value?;
    if raw.is_empty()
        || raw.len() > 64
        || raw.chars().any(char::is_whitespace)
        || super::render::clean(raw) != raw
        || crate::time::parse_ms(raw).is_none()
    {
        return None;
    }
    Some(raw.to_string())
}

fn valid_remote_pr_url(url: &str, number: i64) -> Option<String> {
    use regex::Regex;
    use std::sync::LazyLock;
    static PR_URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\Ahttps://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/pull/([1-9][0-9]*)/?\z")
            .expect("GitHub PR URL")
    });
    if url.len() > 256 || super::render::clean(url) != url {
        return None;
    }
    let caps = PR_URL.captures(url)?;
    let parsed: i64 = caps.get(1)?.as_str().parse().ok()?;
    (parsed == number).then(|| url.to_string())
}

fn remote_pr(value: &Value) -> Option<ThreadPr> {
    let obj = value.as_object()?;
    let number = obj.get("number")?.as_i64().filter(|n| *n > 0)?;
    let state = match obj.get("state")?.as_str()? {
        state @ ("OPEN" | "MERGED" | "CLOSED") => state.to_string(),
        _ => return None,
    };
    let waiting = obj
        .get("waiting")
        .and_then(Value::as_str)
        .filter(|waiting| {
            matches!(
                *waiting,
                "checks running"
                    | "checks failed"
                    | "draft"
                    | "awaiting review"
                    | "changes requested"
                    | "approved, waiting for a merge"
            )
        })
        .map(str::to_string);
    let url = obj
        .get("url")
        .and_then(Value::as_str)
        .and_then(|url| valid_remote_pr_url(url, number));
    let title = clean_cut_opt(obj.get("title").and_then(Value::as_str), 300);
    Some(ThreadPr {
        number,
        title,
        state,
        waiting,
        url,
    })
}

fn valid_remote_state(state: &str) -> Option<String> {
    matches!(
        state,
        "starting" | "working" | "sleeping" | "blocked" | "resolved" | "failed"
    )
    .then(|| state.to_string())
}

fn build_remote_thread(row: &ThreadElsewhere, view: Option<&Value>) -> Option<BoardThread> {
    let state = view
        .and_then(|v| v["state"].as_str())
        .and_then(valid_remote_state)
        .or_else(|| valid_remote_state(&row.state))?;
    let kind = match row.kind.as_deref() {
        Some("discussion") => "discussion",
        _ => "thread",
    }
    .to_string();
    let branch = view
        .and_then(|v| v["branch"].as_str())
        .and_then(valid_remote_branch)
        .or_else(|| row.branch.as_deref().and_then(valid_remote_branch))
        // A discussion has no worktree, so no draft to read.
        .filter(|_| kind != "discussion");
    let error = match view {
        Some(v) => clean_cut_opt(v["error"].as_str(), 300),
        None => clean_cut_opt(row.error.as_deref(), 300),
    };
    let open = view.and_then(|v| v["open"].as_bool());
    let pane = view
        .and_then(|v| v["pane"].as_str())
        .filter(|s| {
            matches!(
                *s,
                "working" | "idle" | "done" | "blocked" | "gone" | "unreadable"
            )
        })
        .map(str::to_string);
    let blocked = view.and_then(|v| valid_remote_iso(v["blocked"].as_str()));
    let pr = view.and_then(|v| remote_pr(&v["pr"]));
    let resolution = view
        .and_then(|v| v["resolution"].as_str())
        .filter(|s| matches!(*s, "merged" | "done" | "closed" | "owner"))
        .map(str::to_string);
    let kept = view.and_then(|v| clean_cut_opt(v["kept"].as_str(), 300));
    let note = view.and_then(|v| clean_cut_opt(v["note"].as_str(), 200));
    let note_at = note
        .as_ref()
        .and_then(|_| view.and_then(|v| valid_remote_iso(v["noteAt"].as_str())));
    let wake = view.and_then(|v| clean_cut_opt(v["wake"].as_str(), 120));
    let checks = view
        .and_then(|v| v["checks"].as_str())
        .filter(|s| matches!(*s, "running" | "failed"))
        .map(str::to_string);
    let review = view
        .and_then(|v| v["review"].as_str())
        .filter(|s| matches!(*s, "awaiting" | "changes-requested" | "approved"))
        .map(str::to_string);
    Some(BoardThread {
        ci_history: Vec::new(),
        next_actor: None,
        id: row.thread.clone(),
        project: clean_cut(&row.project, 128),
        slug: clean_cut(&row.slug, 128),
        kind,
        state,
        branch,
        error,
        session: None,
        open,
        pane,
        blocked,
        pr,
        pr_ready: None,
        resolution,
        kept,
        parent: None,
        ticket: None,
        limited_until: None,
        activity: None,
        wake,
        checks,
        review,
        note,
        note_at,
        relay: None,
        progress: None,
        remote: true,
    })
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct QuestionOption {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct QuestionAnswer {
    pub key: Option<String>,
    pub text: Option<String>,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub escalated_at: Option<String>,
    pub from: QuestionFrom,
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub status: String,
    pub created_at: String,
    pub answer: Option<QuestionAnswer>,
    #[serde(default)]
    pub asker: Option<String>,
    #[serde(default)]
    pub recommended: Option<String>,
    #[serde(default)]
    pub recommended_text: Option<String>,
    /// The daemon's token for the question as it drew it, echoed by an
    /// answer; absent from a daemon that predates it.
    #[serde(default)]
    pub seen: Option<String>,
    #[serde(default)]
    pub grouped: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Precondition {
    PrHead {
        repo: String,
        number: i64,
        sha: String,
    },
    PrOpen {
        repo: String,
        number: i64,
    },
    #[serde(rename_all = "camelCase")]
    TicketUpdated {
        key: String,
        updated_at: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Decision {
    pub at: String,
    pub via: String,
    pub reason: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: String,
    pub agent: String,
    pub project: Option<String>,
    pub tool: String,
    #[serde(default)]
    pub args: Value,
    pub summary: String,
    pub preconditions: Vec<Precondition>,
    pub status: String,
    pub expires_at: String,
    pub decision: Option<Decision>,
    pub attempts: i64,
    pub external_ref: Option<String>,
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BoardItem {
    Proposal { proposal: Proposal },
    Question { question: Question },
}

impl BoardItem {
    pub fn from_value(value: Value) -> Result<Self, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Proposal { proposal } => &proposal.id,
            Self::Question { question } => &question.id,
        }
    }
}

#[test]
fn a_placed_discussion_has_no_branch_to_read_a_draft_from() {
    let placed = |kind: &str| {
        let row: ThreadElsewhere = serde_json::from_value(serde_json::json!({
            "thread": "t1", "project": "web", "slug": "far", "machine": "far", "state": "working",
            "error": null, "readAt": "2026-01-02T00:00:00.000Z", "stale": false,
            "kind": kind, "branch": "feat/far",
        }))
        .unwrap();
        build_remote_thread(&row, None).unwrap().branch
    };
    assert_eq!(placed("thread").as_deref(), Some("feat/far"));
    assert_eq!(placed("discussion"), None);
}

#[test]
fn a_placed_thread_says_no_path_of_its_machine() {
    let row: ThreadElsewhere = serde_json::from_value(serde_json::json!({
        "thread": "t1", "project": "web", "slug": "far", "machine": "far", "state": "working",
        "error": "cannot read /home/me/fleet.toml", "readAt": "2026-01-02T00:00:00.000Z", "stale": false,
    }))
    .unwrap();
    let view = serde_json::json!({
        "id": "t1", "state": "resolved",
        "kept": "worktree kept: worktree left at /home/me/.fleet/aside/t1",
        "error": "git failed in '/srv/work tree': see ~/logs/a.txt file:///srv/a.js:3",
        "note": "reads src/app/main.rs and/or https://example.test/a/b",
    });
    let seen = build_remote_thread(&row, Some(&view)).unwrap();
    assert_eq!(
        seen.kept.as_deref(),
        Some("worktree kept: worktree left at …")
    );
    assert_eq!(
        seen.error.as_deref(),
        Some("git failed in '… tree': see … file://…")
    );
    assert_eq!(seen.note.as_deref(), view["note"].as_str());
    let unread = build_remote_thread(&row, None).unwrap();
    assert_eq!(unread.error.as_deref(), Some("cannot read …"));
}
