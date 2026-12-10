//! The SQLite store behind the daemon.
//!
//! `Storage` is the TS `Storage` interface as one struct over a single
//! `rusqlite::Connection` (WAL, `synchronous = FULL`). Every statement, the 23
//! migrations and the `migrate` procedure are the TS ones, so a database made
//! by either implementation opens in the other. Differences, all structural:
//!
//! - closed-set strings (`ThreadState`, `AskStatus`, ...) are enums that read
//!   and write the same text, and record types serialize to the TS object
//!   (camelCase keys, same order, `null` for `null`);
//! - SQLite integers are `i64`, `pid_started_at_ms` (a REAL column) is `f64`;
//! - `backup_to` has no TS counterpart: the online backup API, for the
//!   cutover safety copy of the plan's AC-10;
//! - JSON arguments are stringified with `json::js_stringify` so the stored
//!   text is what `JSON.stringify` writes.

mod ci_recovery;
pub use ci_recovery::{CiChecks, CiIncident};
mod specialist_pr;
pub use specialist_pr::{Checkout, Followup, SpecialistStart};
mod journal;
mod relays;
mod schedules;
mod series;
pub use series::SERIES_QUERIES;
mod fixed_notice;
pub use fixed_notice::{FixedNotice, ReviewerSlack};
mod reaction_trigger;
mod review_followup;
pub use review_followup::ReviewFollowup;
mod tech_pr;
mod thread_prune;
mod thread_steps;
pub use journal::{JournalEvent, JournalFilter, JournalPage, wake_label};
pub use relays::RelayRecord;
pub use tech_pr::{OwnerPrReview, OwnerReviewState, TechPrMessage, TechPrScan};
pub use thread_prune::ThreadPruneCommit;
pub use thread_steps::{STEP_SAMPLE, SampleKey, ThreadStep};

use crate::config::schema::{HARNESS_KINDS, HarnessKind};
use crate::json::js_stringify;
use crate::time::{iso_string, now_ms, parse_ms};
use rusqlite::backup::Backup;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, Type, ValueRef};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Params, Row, ToSql, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// `StorageError`: the message is the whole text (`storage: <what>: <message>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError {
    message: String,
    refused: bool,
}

/// Start of the text of a read-only open that met another schema version.
pub const SCHEMA_SKEW_PREFIX: &str = "storage: read-only schema";

/// True for the text of such a refusal, which callers flatten to a `String`.
pub fn is_schema_skew(message: &str) -> bool {
    message.starts_with(SCHEMA_SKEW_PREFIX)
}

impl StorageError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            refused: false,
        }
    }

    pub(crate) fn is_refusal(&self) -> bool {
        self.refused
    }

    /// True when the database opened but carries another schema version,
    /// which only a restart on matching binaries can fix.
    pub fn is_schema_skew(&self) -> bool {
        is_schema_skew(&self.message)
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for StorageError {}

/// What a statement body can fail with before `guarded` words it.
enum Failure {
    Sql(rusqlite::Error),
    Storage(StorageError),
    Message(String),
    Refused(String),
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Failure::Sql(error)
    }
}

type Res<T> = Result<T, Failure>;

impl Failure {
    /// `guarded(what, ...)`: a `StorageError` passes through, anything else
    /// becomes `storage: <what>: <message>`.
    fn into_error(self, what: &str) -> StorageError {
        match self {
            Failure::Storage(error) => error,
            Failure::Refused(message) => StorageError {
                message,
                refused: true,
            },
            Failure::Sql(error) => StorageError::new(format!("storage: {what}: {error}")),
            Failure::Message(message) => StorageError::new(format!("storage: {what}: {message}")),
        }
    }
}

/// The chains of a thread's own questions, not of one the daemon asks about
/// it (`breaker:`, `relay:`).
macro_rules! thread_chain {
    () => {
        "chain NOT LIKE 'breaker:%' AND chain NOT LIKE 'relay:%'"
    };
    (questions) => {
        "questions.chain NOT LIKE 'breaker:%' AND questions.chain NOT LIKE 'relay:%'"
    };
}

/// SQL: thread `$t` has a coordinator that is not resolved or failed.
macro_rules! open_coordinator {
    ($t:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM threads coord WHERE coord.id = ",
            $t,
            ".parent AND coord.state NOT IN ('resolved', 'failed'))"
        )
    };
}

/// SQL: thread `$t` is an open worker whose coordinator is resolved, failed or gone.
macro_rules! orphan {
    ($t:literal) => {
        concat!(
            "(",
            $t,
            ".parent IS NOT NULL AND ",
            $t,
            ".state NOT IN ('resolved', 'failed') AND NOT ",
            open_coordinator!($t),
            ")"
        )
    };
}

/// A closed set of strings: an enum that reads and writes the same text.
macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            pub fn parse(text: &str) -> Option<$name> {
                match text {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(self.as_str())
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(ToSqlOutput::from(self.as_str()))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                let text = value.as_str()?;
                $name::parse(text).ok_or_else(|| {
                    FromSqlError::Other(format!("unknown {}: {text}", stringify!($name)).into())
                })
            }
        }
    };
}

string_enum!(RunEnd {
    Clean => "clean",
    Crashed => "crashed",
    StartupFailed => "startup-failed",
});

string_enum!(SessionOutcome {
    Ok => "ok",
    Error => "error",
    Timeout => "timeout",
    SpawnFailed => "spawn-failed",
    OutputTooLarge => "output-too-large",
    Interrupted => "interrupted",
    DaemonStopped => "daemon-stopped",
    Crashed => "crashed",
    Ended => "ended",
    Gone => "gone",
});

string_enum!(SessionStage {
    Plan => "plan",
    Implement => "implement",
    Adversary => "adversary",
});

string_enum!(SessionKind {
    OneShot => "one-shot",
    Pane => "pane",
});

string_enum!(ThreadState {
    Starting => "starting",
    Working => "working",
    Blocked => "blocked",
    Sleeping => "sleeping",
    Resolved => "resolved",
    Failed => "failed",
});

string_enum!(PrState {
    Open => "OPEN",
    Closed => "CLOSED",
    Merged => "MERGED",
});

string_enum!(ThreadResolution {
    Merged => "merged",
    Closed => "closed",
    Owner => "owner",
    Done => "done",
});

string_enum!(ThreadKind {
    Thread => "thread",
    Discussion => "discussion",
});

string_enum!(AskStatus {
    Open => "open",
    Answered => "answered",
    Expired => "expired",
});

string_enum!(
    /// Where a thread's relay stands (migration 55).
    RelayPhase {
        Planning => "planning",
        Judging => "judging",
        Amending => "amending",
        Asking => "asking",
        Implementing => "implementing",
        Stopped => "stopped",
    }
);

string_enum!(
    /// Where a queued thread start stands (migration 61); all but `queued`
    /// are final.
    QueuedStartState {
        Queued => "queued",
        Started => "started",
        Failed => "failed",
        Cancelled => "cancelled",
    }
);

string_enum!(
    /// Where a deferred handover stands (migration 62); all but `waiting`
    /// are final.
    DeferredHandoverState {
        Waiting => "waiting",
        Applied => "applied",
        Expired => "expired",
        Cancelled => "cancelled",
    }
);

string_enum!(QuestionStatus {
    Open => "open",
    Answered => "answered",
    Withdrawn => "withdrawn",
});

string_enum!(ProposalStatus {
    Pending => "pending",
    Rejected => "rejected",
    Expired => "expired",
    Approved => "approved",
    Executing => "executing",
    Done => "done",
    Failed => "failed",
    Unknown => "unknown",
});

string_enum!(RejectReason {
    Wrong => "wrong",
    Unneeded => "unneeded",
    Style => "style",
    Other => "other",
});

string_enum!(MemoryScope {
    Agent => "agent",
    Project => "project",
    Shared => "shared",
});

/// The owner of the shared memory's lines, and the only agent that writes them.
pub const SHARED: &str = "shared";
pub const OPS: &str = "ops";

string_enum!(TickOutcome {
    Ok => "ok",
    Error => "error",
    Timeout => "timeout",
    SpawnFailed => "spawn-failed",
    OutputTooLarge => "output-too-large",
});

string_enum!(BriefStatus {
    Pending => "pending",
    Retry => "retry",
    Done => "done",
    Failed => "failed",
});

string_enum!(EffectEnd {
    Done => "done",
    Failed => "failed",
    Unknown => "unknown",
});

string_enum!(ReviewState {
    Waiting => "waiting",
    Running => "running",
    Reviewed => "reviewed",
    Failed => "failed",
    Skipped => "skipped",
});

string_enum!(SlackKind {
    Question => "question",
    Proposal => "proposal",
    Unknown => "unknown",
    Ready => "ready",
    Event => "event",
    Progress => "progress",
    Review => "review",
    Notice => "notice",
});

string_enum!(EventKind {
    Approved => "approved",
    Ready => "ready",
    Feedback => "feedback",
    Red => "red",
    Conflict => "conflict",
    Ended => "ended",
    Pane => "pane",
    Thread => "thread",
    Ticket => "ticket",
    Budget => "budget",
    Spend => "spend",
    Report => "report",
});

string_enum!(SlackMode {
    Buttons => "buttons",
    Confirm => "confirm",
    Reasons => "reasons",
});

string_enum!(SlackInboxKind {
    Answer => "answer",
    Topo => "topo",
    Chief => "chief",
    Untracked => "untracked",
    Command => "command",
    Mention => "mention",
});

string_enum!(SlackInboxState {
    Queued => "queued",
    Running => "running",
    Done => "done",
    Interrupted => "interrupted",
});

string_enum!(TicketState {
    Waiting => "waiting",
    Triaging => "triaging",
    Shadowed => "shadowed",
    Asking => "asking",
    Trust => "trust",
    Queued => "queued",
    Starting => "starting",
    Started => "started",
    Stopping => "stopping",
    Stopped => "stopped",
    Done => "done",
    Skipped => "skipped",
    Failed => "failed",
});

string_enum!(ReviewVerdict {
    Approve => "approve",
    Comment => "comment",
    RequestChanges => "request-changes",
});

string_enum!(WakeRuleName {
    ChecksFailed => "checks-failed",
    ReviewCommented => "review-commented",
    QuestionAnswered => "question-answered",
    Resumed => "resumed",
    Rotated => "rotated",
    Worker => "worker",
    Asked => "asked",
    Handover => "handover",
    ChecksPassed => "checks-passed",
    JobDone => "job-done",
    TurnFailed => "turn-failed",
});

/// `REVIEW_STATES`.
pub const REVIEW_STATES: &[ReviewState] = ReviewState::ALL;

/// `THREAD_ASK`: the `to` prefix of an ask addressed to a thread.
pub const THREAD_ASK: &str = "thread:";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub id: i64,
    pub pid: i64,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub clean: bool,
    pub reason: Option<RunEnd>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageSettings {
    pub journal_mode: String,
    pub synchronous: i64,
    pub foreign_keys: bool,
    pub schema_version: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTokens {
    pub input_tokens: i64,
    pub cached_input_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneFields {
    pub agent_name: String,
    pub cwd: String,
    pub thread: Option<String>,
}

/// The profile a session ran and the thread stage it served, for the token
/// cost of a thread (migration 56).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionLabel {
    pub profile: Option<String>,
    pub stage: Option<SessionStage>,
    /// The session runs the project's follow-up profile, without the
    /// thread's model and effort (migration 70).
    pub follow_up: bool,
    /// The launch the mode move rule compares, profile and home, as the
    /// daemon resolved it at start (migration 70).
    pub launch: Option<String>,
}

/// The chain prefix of a thread's plan adversary one-shots.
pub const ADVERSARY_CHAIN: &str = "plan-adversary:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadPr {
    pub number: i64,
    pub url: String,
    pub state: PrState,
    pub waiting: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRecord {
    pub id: String,
    pub project: String,
    pub slug: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub dir: String,
    pub task: String,
    pub state: ThreadState,
    pub error: Option<String>,
    pub session_id: Option<String>,
    pub created_by: String,
    pub prepared_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub pr: Option<ThreadPr>,
    pub slept_at: Option<String>,
    pub resolution: Option<ThreadResolution>,
    pub resolved_at: Option<String>,
    pub resolved_head: Option<String>,
    pub kept: Option<String>,
    pub kind: ThreadKind,
    pub checks_passed_at: Option<String>,
    pub parent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub pr_ready: Option<String>,
    pub reported: Option<String>,
    pub done_at: Option<String>,
    /// The harness kind its sessions run; none: its project's.
    pub harness: Option<HarnessKind>,
    /// The `fleet.toml` profile its sessions start from; none: the bare kind.
    pub profile: Option<String>,
    /// The step its coordinator handed it last, shown in every handoff.
    pub step: Option<String>,
    /// The session a handover still has to end.
    pub handover_from: Option<String>,
    /// The git-error cleanups already tried on its kept worktree.
    #[serde(skip_serializing_if = "is_zero")]
    pub kept_attempts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept_retry_at: Option<String>,
    /// When the usage limit its last turn stopped on resets (migration 42).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limited_until: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decider_at: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_from: Option<String>,
    /// The profile it runs again once its usage limit resets, while it runs
    /// on a fallback (migration 47).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_profile: Option<String>,
    /// When the primary profile's usage limit resets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_until: Option<String>,
    /// The progress line the thread's agent last wrote (migration 53).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When that line was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_at: Option<String>,
    /// The condition that ends the thread, set at start (migration 72).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_when: Option<String>,
    /// What the thread says proves it is done (migration 72).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_evidence: Option<String>,
    /// Why the chief resolved it (migration 72).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolve_reason: Option<String>,
}

fn is_zero(count: &i64) -> bool {
    *count == 0
}

/// A thread's next session after a handover: `from` is the session to end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handover {
    pub harness: Option<HarnessKind>,
    /// The `fleet.toml` profile its next sessions start from; none: the bare kind.
    pub profile: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The step its handoff shows; none: no step.
    pub step: Option<String>,
    pub from: Option<String>,
    pub key: String,
    pub event: String,
    /// The profile to run again at `primary_until`, for a handover to a
    /// fallback; none clears it.
    pub primary: Option<(String, String)>,
}

/// A session's harness and the argv it started with, when recorded.
pub type SessionArgv = (String, Option<Vec<String>>);

/// `NewThread`: `kind`, `parent`, `model`, `effort` and `harness` are optional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewThread {
    pub id: String,
    pub project: String,
    pub slug: String,
    pub repo: Option<String>,
    pub dir: String,
    pub task: String,
    pub created_by: String,
    pub kind: Option<ThreadKind>,
    pub parent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub harness: Option<HarnessKind>,
    pub profile: Option<String>,
    /// The condition that ends the thread; none: not set.
    pub done_when: Option<String>,
}

/// A thread start recorded to run when its queue has a free slot, with the
/// starter admission recorded (migration 61).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQueuedStart {
    pub id: String,
    pub queue: String,
    pub project: String,
    pub slug: String,
    /// The `thread-start` params it replays, `queue` excluded.
    pub params: Value,
    pub created_by: String,
    pub parent: Option<String>,
}

/// One row of `queued_starts`. `params` holds the task text and is never
/// serialized.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedStart {
    pub id: String,
    pub queue: String,
    pub project: String,
    pub slug: String,
    #[serde(skip_serializing)]
    pub params: Value,
    pub created_by: String,
    pub parent: Option<String>,
    pub state: QueuedStartState,
    /// The thread it started, set with `started` only.
    pub thread: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A handover refused for a busy thread, to record (migration 62).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDeferredHandover {
    pub id: String,
    pub thread: String,
    pub step: String,
    pub harness: Option<HarnessKind>,
    pub profile: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `owner`, `chief`, `specialist` or `coordinator`.
    pub author_kind: String,
    /// The specialist's agent or the coordinator's thread; none for the others.
    pub author_name: Option<String>,
    pub waits_on: String,
}

/// How long a handover waits before it expires.
pub const DEFERRED_HANDOVER_TTL_MS: i64 = 30 * 60 * 1000;

/// One row of `deferred_handovers`: the handover a busy thread refused, kept
/// with its author until it is applied, expires or is cancelled. `error`
/// holds the reason of a cancellation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeferredHandover {
    pub id: String,
    pub thread: String,
    pub step: String,
    pub harness: Option<HarnessKind>,
    pub profile: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub author_kind: String,
    pub author_name: Option<String>,
    pub state: DeferredHandoverState,
    pub waits_on: String,
    pub error: Option<String>,
    pub created_at: String,
    pub expires_at: String,
    pub updated_at: String,
}

impl DeferredHandover {
    /// The author as `fleet context` names it: `owner`, `chief-of-staff`,
    /// `specialist:<agent>` or `thread:<id>`.
    pub fn author_label(&self) -> String {
        let name = self.author_name.as_deref().unwrap_or_default();
        match self.author_kind.as_str() {
            "owner" => "owner".to_string(),
            "chief" => "chief-of-staff".to_string(),
            "specialist" => format!("specialist:{name}"),
            _ => format!("thread:{name}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub id: String,
    pub run_id: i64,
    pub kind: SessionKind,
    pub harness: String,
    pub agent: Option<String>,
    pub chain: Option<String>,
    pub stack: Vec<String>,
    pub agent_name: Option<String>,
    pub cwd: Option<String>,
    pub thread: Option<String>,
    pub workspace_id: Option<String>,
    pub pane_id: Option<String>,
    pub pid: Option<i64>,
    pub pid_started_at_ms: Option<f64>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub outcome: Option<SessionOutcome>,
    pub exit_code: Option<i64>,
    pub tokens: Option<SessionTokens>,
    /// `None` on sessions begun before migration 56.
    pub profile: Option<String>,
    pub stage: Option<SessionStage>,
    /// `None` on sessions begun before migration 65.
    pub runtime: Option<String>,
    /// The fleet mode the session started under; `None` is the base config
    /// (and every session begun before migration 70).
    pub mode: Option<String>,
    /// The session runs the project's follow-up profile (migration 70).
    pub follow_up: bool,
    /// The launch the mode move rule compares (migration 70); `None` when
    /// the session never moves or began before it.
    pub launch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEnd {
    pub outcome: SessionOutcome,
    pub exit_code: Option<i64>,
    pub tokens: Option<SessionTokens>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRecord {
    pub id: String,
    pub from: String,
    pub to: String,
    pub chain: String,
    pub stack: Vec<String>,
    pub request: String,
    pub status: AskStatus,
    pub created_at: String,
    pub deadline_at: String,
    pub answer: Option<String>,
    pub answered_at: Option<String>,
    pub typed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAsk {
    pub id: String,
    pub from: String,
    pub to: String,
    pub chain: String,
    pub stack: Vec<String>,
    pub request: String,
    pub session_id: String,
    pub created_at: String,
    pub deadline_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub at: String,
}

/// `QuestionFrom`: `{ agent }` or `{ thread }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum QuestionFrom {
    Agent(String),
    Thread(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionRecord {
    pub id: String,
    pub from: QuestionFrom,
    pub project: Option<String>,
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub status: QuestionStatus,
    pub created_at: String,
    pub answer: Option<QuestionAnswer>,
    /// A worker's question handed to its coordinator.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub coordinator: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escalated_at: Option<String>,
    /// The question rephrased for the owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escalation: Option<String>,
    /// The option key the decider recommends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    /// A free-text answer the decider recommends instead of an option key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decider_at: Option<String>,
    /// How many times a withdrawn question was reopened.
    #[serde(skip)]
    pub opened: i64,
}

/// A message the Slack bot posted and keeps up to date (migration 31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackPost {
    pub channel: String,
    pub ts: String,
    pub kind: SlackKind,
    pub item: String,
    /// The thread of a ready post.
    pub thread: Option<String>,
    pub generation: String,
    pub rev: i64,
    pub rendered_rev: i64,
    pub unsure_at: Option<String>,
    pub mode: SlackMode,
    pub posted_at: String,
    pub closed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSlackPost {
    pub channel: String,
    pub ts: String,
    pub kind: SlackKind,
    pub item: String,
    pub thread: Option<String>,
    pub generation: String,
    pub posted_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackNotificationRoute {
    pub channel: String,
    pub subject: String,
    pub root_ts: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackSending {
    pub channel: String,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackWatch {
    pub channel: String,
    pub message_id: String,
    pub post_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerPr {
    pub review: Option<OwnerPrReview>,
    pub repo: String,
    pub number: i64,
    pub url: String,
    pub title: String,
    pub draft: bool,
    pub ready: bool,
    pub red: Option<String>,
    /// The head at which the current conflict episode raised its event.
    pub conflict: Option<String>,
    pub seen: Vec<String>,
}

/// A live automation rule that starts a worker on a PR event.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveStart {
    pub name: String,
    pub kind: EventKind,
    /// Lowercased; empty means every repo.
    pub repos: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OwnerEvent {
    pub id: String,
    pub kind: EventKind,
    pub subject: String,
    pub body: Value,
    pub thread: Option<String>,
    pub outcome: Option<String>,
    pub acted_at: Option<String>,
    pub created_at: String,
    pub closed_at: Option<String>,
}

impl OwnerEvent {
    pub fn text(&self, key: &str) -> &str {
        self.body[key].as_str().unwrap_or_default()
    }

    /// A feedback event that a trusted reviewer raised.
    pub fn has_trusted_wake(&self) -> bool {
        self.body["wakes"].as_array().is_some_and(|wakes| {
            wakes
                .iter()
                .any(|wake| wake["trusted"].as_bool() == Some(true))
        })
    }

    pub fn checks(&self) -> Vec<&str> {
        self.body["checks"]
            .as_array()
            .map(|checks| checks.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }
}

pub type DigestLine = (String, String, String, String, String);

#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub kind: EventKind,
    pub subject: String,
    pub body: Value,
    pub thread: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventChanges {
    pub repos: Vec<String>,
    pub prs: Vec<OwnerPr>,
    pub gone: Vec<(String, i64)>,
    pub events: Vec<NewEvent>,
    pub closes: Vec<(String, String)>,
    pub threads: Vec<(String, String)>,
    pub bumps: Vec<String>,
}

/// An owner message received from Slack (migration 31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackInboxRow {
    pub channel: String,
    pub ts: String,
    pub thread_ts: Option<String>,
    pub kind: SlackInboxKind,
    pub target: Option<String>,
    pub text: String,
    pub state: SlackInboxState,
    pub created_at: String,
}

string_enum!(SlackReviewExecutor {
    Thread => "thread",
    Watcher => "watcher",
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackReviewSource {
    pub id: i64,
    pub reset_status: bool,
    pub channel: String,
    pub ts: String,
    pub eyes_done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackReview {
    pub thread: String,
    pub channel: String,
    pub root_ts: String,
    pub request_ts: String,
    pub repo: String,
    pub number: i64,
    pub head: String,
    pub reviewer: String,
    pub own: bool,
    pub baseline_review: i64,
    pub executor: SlackReviewExecutor,
    pub receipt: Option<String>,
    pub created_at: String,
    pub verify_started_at: Option<String>,
    pub result: Option<String>,
    pub reaction: String,
    pub reacted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackReviewStatus {
    pub review: SlackReview,
    pub posted_to_slack: bool,
    pub thread_state: Option<ThreadState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneQuestion {
    #[serde(flatten)]
    pub question: QuestionRecord,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQuestion {
    pub id: String,
    pub from: QuestionFrom,
    pub project: Option<String>,
    pub chain: String,
    pub digest: String,
    pub session_id: Option<String>,
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub created_at: String,
}

/// `Precondition`, serialized like the TS objects (`kind` first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    TicketUpdated {
        key: String,
        #[serde(rename = "updatedAt")]
        updated_at: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalDecision {
    pub at: String,
    pub via: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<RejectReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalRecord {
    pub id: String,
    pub agent: String,
    pub project: Option<String>,
    pub tool: String,
    pub args: Value,
    pub summary: String,
    pub preconditions: Vec<Precondition>,
    pub status: ProposalStatus,
    pub created_at: String,
    pub expires_at: String,
    pub decision: Option<ProposalDecision>,
    pub attempts: i64,
    pub external_ref: Option<String>,
    pub settled_at: Option<String>,
    pub failure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decider_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_via: Option<String>,
}

/// `NewProposal`: `status` is `Pending` or `Approved`.
#[derive(Debug, Clone, PartialEq)]
pub struct NewProposal {
    pub id: String,
    pub agent: String,
    pub project: Option<String>,
    pub chain: String,
    pub digest: String,
    pub session_id: String,
    pub tool: String,
    pub args: Value,
    pub summary: String,
    pub preconditions: Vec<Precondition>,
    pub status: ProposalStatus,
    pub created_at: String,
    pub expires_at: String,
    pub decision: Option<ProposalDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryChange {
    pub scope: MemoryScope,
    pub owner: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub id: String,
    pub text: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTick {
    pub id: String,
    pub agent: String,
    pub trigger: String,
    pub slot: String,
    pub admitted_at: String,
}

/// What an event tick takes, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickItems {
    pub events: Vec<String>,
    pub questions: Vec<String>,
    pub tickets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndedTick {
    pub id: String,
    pub outcome: TickOutcome,
    pub exit_code: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickRecord {
    #[serde(flatten)]
    pub tick: NewTick,
    pub outcome: Option<TickOutcome>,
    pub session_id: Option<String>,
    pub ended_at: Option<String>,
}

/// A one-shot session as a board row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OneShotRow {
    pub id: String,
    pub agent: Option<String>,
    /// `tick`, `ask`, `decider`, `slack`, `triage` or `run`.
    pub kind: String,
    /// The ask's request, its first 400 characters: the reader bounds it further.
    pub request: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub outcome: Option<String>,
}

/// An agent's newest one-shot session that is not a tick's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastOneShot {
    pub id: String,
    pub started_at: String,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedTick {
    #[serde(flatten)]
    pub tick: TickRecord,
    pub exit_code: Option<i64>,
}

/// A decision not made by the owner: when, by whom, on what and the answer,
/// with where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decided {
    pub at: String,
    pub by: String,
    pub what: String,
    pub answer: String,
    /// `question` or `proposal`.
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The agent or thread that asked or proposed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The answer's own text beside the option picked, or the proposal's note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalOutcome {
    pub id: String,
    pub tool: String,
    pub summary: String,
    pub status: ProposalStatus,
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<RejectReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalChange {
    #[serde(flatten)]
    pub outcome: ProposalOutcome,
    pub agent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickCount {
    pub agent: String,
    pub outcome: TickOutcome,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefSynthesis {
    pub status: BriefStatus,
    pub synthesis: Option<Vec<String>>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefRecord {
    pub id: String,
    pub since: String,
    pub until: String,
    pub created_at: String,
    pub changes: Vec<String>,
    pub synthesis: Option<Vec<String>>,
    pub status: BriefStatus,
    pub note: Option<String>,
}

/// `NewBrief`: `status` is `Pending` or `Done`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBrief {
    pub id: String,
    pub since: String,
    pub until: String,
    pub created_at: String,
    pub changes: Vec<String>,
    pub status: BriefStatus,
    pub note: String,
    pub seen_at: String,
}

/// `PruneCounts`, keys in the TS order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PruneCounts {
    pub threads: i64,
    pub wakes: i64,
    pub questions: i64,
    pub asks: i64,
    pub proposals: i64,
    pub ticks: i64,
    pub reviews: i64,
    pub briefs: i64,
    pub sessions: i64,
    pub runs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRecord {
    pub id: String,
    pub repo: String,
    pub number: i64,
    pub head: String,
    pub url: String,
    pub title: String,
    pub author: Option<String>,
    pub state: ReviewState,
    pub note: Option<String>,
    pub attempts: i64,
    pub session_id: Option<String>,
    pub report: Option<String>,
    pub verdict: Option<ReviewVerdict>,
    pub seen_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReview {
    pub id: String,
    pub repo: String,
    pub number: i64,
    pub head: String,
    pub url: String,
    pub title: String,
    pub author: Option<String>,
    pub state: ReviewState,
    pub note: Option<String>,
    pub seen_at: String,
    pub ended_at: Option<String>,
}

/// `ReviewPatch`: a field left `None` is absent; `Some(None)` writes NULL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewPatch {
    pub state: Option<ReviewState>,
    pub note: Option<Option<String>>,
    pub attempts: Option<i64>,
    pub session_id: Option<Option<String>>,
    pub report: Option<Option<String>>,
    pub verdict: Option<Option<ReviewVerdict>>,
    pub started_at: Option<Option<String>>,
    pub ended_at: Option<Option<String>>,
}

/// A Linear ticket the intake follows (migration 28).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketRecord {
    pub id: String,
    pub identifier: String,
    pub team: String,
    pub team_id: String,
    pub project: String,
    pub title: String,
    pub url: String,
    pub state: TicketState,
    pub seen_updated_at: String,
    pub content_updated_at: Option<String>,
    pub hash: Option<String>,
    pub revision: i64,
    pub snapshot: Option<String>,
    /// The triage answer, raw JSON.
    pub triage: Option<String>,
    pub attempts: i64,
    pub question: Option<String>,
    pub clarification: Option<String>,
    pub thread: Option<String>,
    pub starting_at: Option<String>,
    pub move_tried_at: Option<String>,
    /// How many times the In Progress move was attempted (migration 81).
    pub move_attempts: i64,
    pub moved: bool,
    pub starts: i64,
    pub note: Option<String>,
    /// The specialist the ticket was handed to (migration 45).
    pub specialist: Option<String>,
    /// The event tick that took the handed ticket (migration 45).
    pub tick: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTicket {
    pub id: String,
    pub identifier: String,
    pub team: String,
    pub team_id: String,
    pub project: String,
    pub title: String,
    pub url: String,
    pub state: TicketState,
    pub seen_updated_at: String,
    pub note: Option<String>,
    pub created_at: String,
}

/// `TicketPatch`: a field left `None` is absent; `Some(None)` writes NULL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicketPatch {
    pub identifier: Option<String>,
    pub team: Option<String>,
    pub team_id: Option<String>,
    pub project: Option<String>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub state: Option<TicketState>,
    pub seen_updated_at: Option<String>,
    pub content_updated_at: Option<Option<String>>,
    pub hash: Option<Option<String>>,
    pub revision: Option<i64>,
    pub snapshot: Option<Option<String>>,
    pub triage: Option<Option<String>>,
    pub attempts: Option<i64>,
    pub question: Option<Option<String>>,
    pub clarification: Option<Option<String>>,
    pub thread: Option<Option<String>>,
    pub starting_at: Option<Option<String>>,
    pub move_tried_at: Option<Option<String>>,
    pub move_attempts: Option<i64>,
    pub moved: Option<bool>,
    pub starts: Option<i64>,
    pub note: Option<Option<String>>,
    pub specialist: Option<Option<String>>,
    pub tick: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWake {
    pub key: String,
    pub rule: WakeRuleName,
    pub event: String,
    pub cause: Option<String>,
    pub question_id: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeRecord {
    pub id: i64,
    pub key: String,
    pub thread: String,
    pub rule: WakeRuleName,
    pub event: String,
    pub cause: Option<String>,
    pub question_id: Option<String>,
    pub created_at: String,
    pub session_id: Option<String>,
    pub started_at: Option<String>,
}

/// One handoff of a wake rule: its newest wake and its single cause, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeDelivery {
    pub key: String,
    pub cause: Option<String>,
    pub started_at: Option<String>,
    /// The PR head the handoff's newest wake was recorded at, when known.
    pub head: Option<String>,
}

/// The `{ sessionId?, error? }` argument of `setThreadState`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadFields {
    pub session_id: Option<String>,
    pub error: Option<String>,
}

/// The `{ externalRef?, failure? }` argument of `endEffect`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectFields {
    pub external_ref: Option<String>,
    pub failure: Option<String>,
}

/// The `{ resolution, head, kept }` argument of `resolveThread`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub resolution: ThreadResolution,
    pub head: Option<String>,
    pub kept: Option<String>,
}

const REVIEW_SELECT: &str = "SELECT id, repo, number, head, url, title, author, state, note, attempts, session_id AS sessionId, report, verdict, seen_at AS seenAt, started_at AS startedAt, ended_at AS endedAt FROM reviews";

/// The migrations, 1 to 23 verbatim from `src/storage/db.ts`; migration `n` takes the
/// database from `user_version` `n - 1` to `n`.
pub const MIGRATIONS: [&str; 81] = [
    r##"CREATE TABLE daemon_runs (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		pid INTEGER NOT NULL,
		started_at TEXT NOT NULL,
		ended_at TEXT,
		clean INTEGER NOT NULL DEFAULT 0,
		reason TEXT
	)"##,
    r##"CREATE TABLE sessions (
		id TEXT PRIMARY KEY,
		run_id INTEGER NOT NULL REFERENCES daemon_runs(id),
		kind TEXT NOT NULL CHECK (kind = 'one-shot'),
		harness TEXT NOT NULL,
		pid INTEGER,
		pid_started_at_ms REAL,
		started_at TEXT NOT NULL,
		ended_at TEXT,
		outcome TEXT,
		exit_code INTEGER,
		input_tokens INTEGER,
		cached_input_tokens INTEGER,
		output_tokens INTEGER
	);
	CREATE TABLE fleet_state (
		id INTEGER PRIMARY KEY CHECK (id = 1),
		paused INTEGER NOT NULL DEFAULT 0,
		changed_at TEXT NOT NULL
	);
	INSERT INTO fleet_state (id, paused, changed_at)
		VALUES (1, 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));"##,
    r##"CREATE TABLE sessions_v3 (
		id TEXT PRIMARY KEY,
		run_id INTEGER NOT NULL REFERENCES daemon_runs(id),
		kind TEXT NOT NULL CHECK (kind IN ('one-shot', 'pane')),
		harness TEXT NOT NULL,
		agent_name TEXT,
		cwd TEXT,
		workspace_id TEXT,
		pane_id TEXT,
		pid INTEGER,
		pid_started_at_ms REAL,
		started_at TEXT NOT NULL,
		ended_at TEXT,
		outcome TEXT,
		exit_code INTEGER,
		input_tokens INTEGER,
		cached_input_tokens INTEGER,
		output_tokens INTEGER
	);
	INSERT INTO sessions_v3 (id, run_id, kind, harness, pid, pid_started_at_ms,
		started_at, ended_at, outcome, exit_code, input_tokens,
		cached_input_tokens, output_tokens)
		SELECT id, run_id, kind, harness, pid, pid_started_at_ms, started_at,
			ended_at, outcome, exit_code, input_tokens, cached_input_tokens,
			output_tokens
		FROM sessions;
	DROP TABLE sessions;
	ALTER TABLE sessions_v3 RENAME TO sessions;"##,
    r##"ALTER TABLE sessions ADD COLUMN agent TEXT;
	ALTER TABLE sessions ADD COLUMN chain TEXT;
	ALTER TABLE sessions ADD COLUMN stack TEXT;
	CREATE TABLE asks (
		id TEXT PRIMARY KEY,
		from_agent TEXT NOT NULL,
		to_agent TEXT NOT NULL,
		chain TEXT NOT NULL,
		stack TEXT NOT NULL,
		request TEXT NOT NULL,
		session_id TEXT NOT NULL REFERENCES sessions(id),
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'expired')),
		created_at TEXT NOT NULL,
		deadline_at TEXT NOT NULL,
		answer TEXT,
		answered_at TEXT,
		answer_session_id TEXT REFERENCES sessions(id)
	);
	CREATE INDEX asks_from ON asks (from_agent, created_at);
	CREATE INDEX asks_status ON asks (status, created_at);
	CREATE TABLE questions (
		id TEXT PRIMARY KEY,
		from_agent TEXT NOT NULL,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT NOT NULL REFERENCES sessions(id),
		text TEXT NOT NULL,
		options TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')),
		created_at TEXT NOT NULL,
		answer_key TEXT,
		answer_text TEXT,
		answered_at TEXT,
		UNIQUE (from_agent, chain, digest)
	);
	CREATE INDEX questions_from ON questions (from_agent, created_at);
	CREATE INDEX questions_status ON questions (status, created_at);"##,
    r##"CREATE TABLE proposals (
		id TEXT PRIMARY KEY,
		agent TEXT NOT NULL,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT NOT NULL REFERENCES sessions(id),
		tool TEXT NOT NULL,
		args TEXT NOT NULL,
		summary TEXT NOT NULL,
		preconditions TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('pending', 'rejected', 'expired', 'approved', 'executing', 'done', 'failed', 'unknown')),
		created_at TEXT NOT NULL,
		expires_at TEXT NOT NULL,
		decided_at TEXT,
		decided_via TEXT,
		reject_reason TEXT CHECK (reject_reason IN ('wrong', 'unneeded', 'style', 'other')),
		note TEXT,
		settled_at TEXT,
		attempts INTEGER NOT NULL DEFAULT 0,
		external_ref TEXT,
		UNIQUE (agent, chain, digest)
	);
	CREATE INDEX proposals_status ON proposals (status, created_at);
	CREATE INDEX proposals_agent ON proposals (agent, created_at);
	CREATE TABLE memory (
		id TEXT PRIMARY KEY,
		scope TEXT NOT NULL CHECK (scope IN ('agent', 'project')),
		owner TEXT NOT NULL,
		text TEXT NOT NULL,
		created_at TEXT NOT NULL
	);
	CREATE INDEX memory_owner ON memory (scope, owner, created_at);"##,
    r##"CREATE TABLE ticks (
		id TEXT PRIMARY KEY,
		agent TEXT NOT NULL,
		trigger TEXT NOT NULL,
		slot TEXT NOT NULL,
		admitted_at TEXT NOT NULL,
		outcome TEXT CHECK (outcome IN ('ok', 'error', 'timeout', 'spawn-failed', 'output-too-large')),
		session_id TEXT REFERENCES sessions(id),
		ended_at TEXT
	);
	CREATE INDEX ticks_agent ON ticks (agent, admitted_at);
	CREATE INDEX ticks_open ON ticks (admitted_at) WHERE outcome IS NULL;
	CREATE TABLE schedule_cursors (
		agent TEXT NOT NULL,
		trigger TEXT NOT NULL,
		checked_at TEXT NOT NULL,
		PRIMARY KEY (agent, trigger)
	);"##,
    r##"ALTER TABLE proposals ADD COLUMN failure TEXT"##,
    r##"CREATE TABLE questions_v8 (
		id TEXT PRIMARY KEY,
		from_agent TEXT NOT NULL,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		text TEXT NOT NULL,
		options TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')),
		created_at TEXT NOT NULL,
		answer_key TEXT,
		answer_text TEXT,
		answered_at TEXT,
		UNIQUE (from_agent, chain, digest)
	);
	INSERT INTO questions_v8 (id, from_agent, project, chain, digest, session_id,
		text, options, status, created_at, answer_key, answer_text, answered_at)
		SELECT id, from_agent, project, chain, digest, session_id, text, options,
			status, created_at, answer_key, answer_text, answered_at
		FROM questions;
	DROP TABLE questions;
	ALTER TABLE questions_v8 RENAME TO questions;
	CREATE INDEX questions_from ON questions (from_agent, created_at);
	CREATE INDEX questions_status ON questions (status, created_at);"##,
    r##"CREATE TABLE interruptions (
		key TEXT PRIMARY KEY,
		at TEXT NOT NULL
	)"##,
    r##"ALTER TABLE fleet_state ADD COLUMN seen_at TEXT;
	CREATE TABLE briefs (
		id TEXT PRIMARY KEY,
		since TEXT NOT NULL,
		until TEXT NOT NULL,
		created_at TEXT NOT NULL,
		changes TEXT NOT NULL,
		synthesis TEXT,
		synthesis_status TEXT NOT NULL CHECK (synthesis_status IN ('pending', 'retry', 'done', 'failed')),
		note TEXT
	);
	CREATE INDEX briefs_created ON briefs (created_at);"##,
    r##"ALTER TABLE sessions ADD COLUMN thread TEXT;
	CREATE TABLE threads (
		id TEXT PRIMARY KEY,
		project TEXT NOT NULL,
		slug TEXT NOT NULL,
		repo TEXT,
		branch TEXT,
		base TEXT,
		dir TEXT NOT NULL,
		task TEXT NOT NULL,
		state TEXT NOT NULL CHECK (state IN ('starting', 'working', 'blocked', 'sleeping', 'resolved', 'failed')),
		error TEXT,
		session_id TEXT REFERENCES sessions(id),
		created_by TEXT NOT NULL,
		prepared_at TEXT,
		created_at TEXT NOT NULL,
		updated_at TEXT NOT NULL
	);
	CREATE INDEX threads_state ON threads (state, created_at);
	CREATE INDEX sessions_thread ON sessions (thread);"##,
    r##"CREATE TABLE questions_v12 (
		id TEXT PRIMARY KEY,
		from_agent TEXT,
		from_thread TEXT,
		project TEXT,
		chain TEXT NOT NULL,
		digest TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		text TEXT NOT NULL,
		options TEXT NOT NULL,
		status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'withdrawn')),
		created_at TEXT NOT NULL,
		answer_key TEXT,
		answer_text TEXT,
		answered_at TEXT,
		delivered_at TEXT,
		CHECK ((from_agent IS NULL) = (from_thread IS NOT NULL)),
		UNIQUE (from_agent, chain, digest),
		UNIQUE (from_thread, chain, digest)
	);
	INSERT INTO questions_v12 (id, from_agent, project, chain, digest, session_id,
		text, options, status, created_at, answer_key, answer_text, answered_at)
		SELECT id, from_agent, project, chain, digest, session_id, text, options,
			status, created_at, answer_key, answer_text, answered_at
		FROM questions;
	DROP TABLE questions;
	ALTER TABLE questions_v12 RENAME TO questions;
	CREATE INDEX questions_from ON questions (from_agent, created_at);
	CREATE INDEX questions_thread ON questions (from_thread, created_at);
	CREATE INDEX questions_status ON questions (status, created_at);"##,
    r##"ALTER TABLE threads ADD COLUMN pr_number INTEGER;
	ALTER TABLE threads ADD COLUMN pr_url TEXT;
	ALTER TABLE threads ADD COLUMN pr_state TEXT CHECK (pr_state IN ('OPEN', 'CLOSED', 'MERGED'));
	ALTER TABLE threads ADD COLUMN pr_waiting TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN slept_at TEXT;
	UPDATE threads SET slept_at = updated_at WHERE state = 'sleeping';
	CREATE TABLE wakes (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT
	);
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;"##,
    r##"CREATE TABLE wakes_v15 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT
	);
	INSERT INTO wakes_v15 (id, key, thread, rule, event, question_id, created_at, session_id, started_at)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v15 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;"##,
    r##"CREATE TABLE wakes_v16 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT
	);
	INSERT INTO wakes_v16 (id, key, thread, rule, event, question_id, created_at, session_id, started_at)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v16 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;"##,
    r##"ALTER TABLE threads ADD COLUMN resolution TEXT CHECK (resolution IN ('merged', 'closed', 'owner'));
	ALTER TABLE threads ADD COLUMN resolved_at TEXT;
	ALTER TABLE threads ADD COLUMN resolved_head TEXT;
	ALTER TABLE threads ADD COLUMN kept TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN kind TEXT NOT NULL DEFAULT 'thread' CHECK (kind IN ('thread', 'discussion'));"##,
    r##"ALTER TABLE wakes ADD COLUMN cause TEXT;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);
	ALTER TABLE threads ADD COLUMN checks_passed_at TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN parent TEXT;
	ALTER TABLE threads ADD COLUMN model TEXT;
	ALTER TABLE threads ADD COLUMN effort TEXT;
	ALTER TABLE threads ADD COLUMN pr_ready TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN reported TEXT;
	CREATE TABLE wakes_v21 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v21 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v21 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"CREATE TABLE threads_v22 (
		id TEXT PRIMARY KEY,
		project TEXT NOT NULL,
		slug TEXT NOT NULL,
		repo TEXT,
		branch TEXT,
		base TEXT,
		dir TEXT NOT NULL,
		task TEXT NOT NULL,
		state TEXT NOT NULL CHECK (state IN ('starting', 'working', 'blocked', 'sleeping', 'resolved', 'failed')),
		error TEXT,
		session_id TEXT REFERENCES sessions(id),
		created_by TEXT NOT NULL,
		prepared_at TEXT,
		created_at TEXT NOT NULL,
		updated_at TEXT NOT NULL,
		pr_number INTEGER,
		pr_url TEXT,
		pr_state TEXT CHECK (pr_state IN ('OPEN', 'CLOSED', 'MERGED')),
		pr_waiting TEXT,
		slept_at TEXT,
		resolution TEXT CHECK (resolution IN ('merged', 'closed', 'owner', 'done')),
		resolved_at TEXT,
		resolved_head TEXT,
		kept TEXT,
		kind TEXT NOT NULL DEFAULT 'thread' CHECK (kind IN ('thread', 'discussion')),
		checks_passed_at TEXT,
		parent TEXT,
		model TEXT,
		effort TEXT,
		pr_ready TEXT,
		reported TEXT,
		done_at TEXT
	);
	INSERT INTO threads_v22 (id, project, slug, repo, branch, base, dir, task, state, error, session_id, created_by, prepared_at, created_at, updated_at, pr_number, pr_url, pr_state, pr_waiting, slept_at, resolution, resolved_at, resolved_head, kept, kind, checks_passed_at, parent, model, effort, pr_ready, reported)
		SELECT id, project, slug, repo, branch, base, dir, task, state, error, session_id, created_by, prepared_at, created_at, updated_at, pr_number, pr_url, pr_state, pr_waiting, slept_at, resolution, resolved_at, resolved_head, kept, kind, checks_passed_at, parent, model, effort, pr_ready, reported FROM threads;
	DROP TABLE threads;
	ALTER TABLE threads_v22 RENAME TO threads;
	CREATE INDEX threads_state ON threads (state, created_at);
	CREATE TABLE wakes_v22 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v22 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v22 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);
	ALTER TABLE asks ADD COLUMN typed_at TEXT;"##,
    r##"CREATE TABLE reviews (
		id TEXT PRIMARY KEY,
		repo TEXT NOT NULL,
		number INTEGER NOT NULL,
		head TEXT NOT NULL,
		url TEXT NOT NULL,
		title TEXT NOT NULL,
		author TEXT,
		state TEXT NOT NULL CHECK (state IN ('waiting', 'running', 'reviewed', 'failed', 'skipped')),
		note TEXT,
		attempts INTEGER NOT NULL DEFAULT 0,
		session_id TEXT REFERENCES sessions(id),
		report TEXT,
		verdict TEXT CHECK (verdict IN ('approve', 'comment', 'request-changes')),
		seen_at TEXT NOT NULL,
		started_at TEXT,
		ended_at TEXT
	);
	CREATE INDEX reviews_state ON reviews (state, seen_at);"##,
    r##"ALTER TABLE sessions ADD COLUMN args TEXT;"##,
    r##"ALTER TABLE questions ADD COLUMN coordinator INTEGER NOT NULL DEFAULT 0;"##,
    r##"ALTER TABLE sessions ADD COLUMN handoff_asked_at TEXT;
	ALTER TABLE sessions ADD COLUMN handoff_tokens INTEGER;"##,
    r##"ALTER TABLE threads ADD COLUMN harness TEXT CHECK (harness IN ('pi', 'claude', 'codex'));
	ALTER TABLE threads ADD COLUMN step TEXT;
	ALTER TABLE threads ADD COLUMN handover_from TEXT;
	CREATE TABLE wakes_v27 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v27 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v27 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"CREATE TABLE tickets (
	id TEXT PRIMARY KEY,
	identifier TEXT NOT NULL,
	team TEXT NOT NULL,
	team_id TEXT NOT NULL,
	project TEXT NOT NULL,
	title TEXT NOT NULL,
	url TEXT NOT NULL,
	state TEXT NOT NULL CHECK (state IN ('waiting', 'triaging', 'shadowed', 'asking', 'trust', 'queued', 'starting', 'started', 'stopping', 'stopped', 'done', 'skipped', 'failed')),
	seen_updated_at TEXT NOT NULL,
	content_updated_at TEXT,
	hash TEXT,
	revision INTEGER NOT NULL DEFAULT 0,
	snapshot TEXT,
	triage TEXT,
	attempts INTEGER NOT NULL DEFAULT 0,
	question TEXT,
	clarification TEXT,
	thread TEXT,
	starting_at TEXT,
	move_tried_at TEXT,
	moved INTEGER NOT NULL DEFAULT 0,
	starts INTEGER NOT NULL DEFAULT 0,
	note TEXT,
	created_at TEXT NOT NULL,
	updated_at TEXT NOT NULL
);
CREATE INDEX tickets_state ON tickets (state, created_at);"##,
    r##"CREATE TABLE wakes_v29 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover', 'checks-passed')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v29 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v29 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"ALTER TABLE questions ADD COLUMN escalated_at TEXT;
	ALTER TABLE questions ADD COLUMN escalation TEXT;
	ALTER TABLE questions ADD COLUMN recommended TEXT;
	ALTER TABLE questions ADD COLUMN answered_by TEXT;
	ALTER TABLE questions ADD COLUMN decider_at TEXT;
	ALTER TABLE proposals ADD COLUMN decider_at TEXT;
	ALTER TABLE proposals ADD COLUMN settled_via TEXT;
	ALTER TABLE threads ADD COLUMN kept_attempts INTEGER NOT NULL DEFAULT 0;
	ALTER TABLE threads ADD COLUMN kept_retry_at TEXT;
	ALTER TABLE threads ADD COLUMN decider_at TEXT;
	UPDATE questions SET escalated_at = created_at WHERE status = 'open' AND coordinator = 0;"##,
    r##"ALTER TABLE questions ADD COLUMN opened INTEGER NOT NULL DEFAULT 0;
	CREATE TABLE slack_posts (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		kind TEXT NOT NULL CHECK (kind IN ('question', 'proposal', 'unknown', 'ready')),
		item TEXT NOT NULL,
		thread TEXT,
		generation TEXT NOT NULL,
		rev INTEGER NOT NULL DEFAULT 0,
		rendered_rev INTEGER NOT NULL DEFAULT 0,
		unsure_at TEXT,
		mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons', 'confirm', 'reasons')),
		posted_at TEXT NOT NULL,
		closed_at TEXT,
		PRIMARY KEY (channel, ts),
		UNIQUE (kind, item, generation)
	);
	CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;
	CREATE TABLE slack_inbox (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		thread_ts TEXT,
		kind TEXT NOT NULL CHECK (kind IN ('answer', 'topo', 'chief', 'untracked')),
		target TEXT,
		text TEXT NOT NULL,
		state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'done', 'interrupted')),
		created_at TEXT NOT NULL,
		PRIMARY KEY (channel, ts)
	);
	CREATE INDEX slack_inbox_state ON slack_inbox (state, ts);"##,
    r##"CREATE TABLE watched_repos (
		repo TEXT PRIMARY KEY,
		since TEXT NOT NULL
	);
	CREATE TABLE owner_prs (
		repo TEXT NOT NULL,
		number INTEGER NOT NULL,
		url TEXT NOT NULL,
		title TEXT NOT NULL,
		draft INTEGER NOT NULL,
		ready INTEGER NOT NULL DEFAULT 0,
		red TEXT,
		seen TEXT NOT NULL DEFAULT '[]',
		PRIMARY KEY (repo, number)
	);
	CREATE TABLE owner_events (
		id TEXT PRIMARY KEY,
		kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket')),
		subject TEXT NOT NULL,
		body TEXT NOT NULL,
		thread TEXT,
		outcome TEXT,
		acted_at TEXT,
		created_at TEXT NOT NULL,
		closed_at TEXT
	);
	CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket');
	CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
	CREATE INDEX owner_events_created ON owner_events (created_at);
	CREATE TABLE slack_posts_v32 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		kind TEXT NOT NULL CHECK (kind IN ('question', 'proposal', 'unknown', 'ready', 'event')),
		item TEXT NOT NULL,
		thread TEXT,
		generation TEXT NOT NULL,
		rev INTEGER NOT NULL DEFAULT 0,
		rendered_rev INTEGER NOT NULL DEFAULT 0,
		unsure_at TEXT,
		mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons', 'confirm', 'reasons')),
		posted_at TEXT NOT NULL,
		closed_at TEXT,
		PRIMARY KEY (channel, ts),
		UNIQUE (kind, item, generation)
	);
	INSERT INTO slack_posts_v32 (channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at)
		SELECT channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at FROM slack_posts;
	DROP TABLE slack_posts;
	ALTER TABLE slack_posts_v32 RENAME TO slack_posts;
	CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;"##,
    r##"CREATE TABLE slack_posts_v33 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		kind TEXT NOT NULL CHECK (kind IN ('question', 'proposal', 'unknown', 'ready', 'event', 'progress')),
		item TEXT NOT NULL,
		thread TEXT,
		generation TEXT NOT NULL,
		rev INTEGER NOT NULL DEFAULT 0,
		rendered_rev INTEGER NOT NULL DEFAULT 0,
		unsure_at TEXT,
		mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons', 'confirm', 'reasons')),
		posted_at TEXT NOT NULL,
		closed_at TEXT,
		PRIMARY KEY (channel, ts),
		UNIQUE (kind, item, generation)
	);
	INSERT INTO slack_posts_v33 (channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at)
		SELECT channel, ts, kind, item, thread, generation, rev, rendered_rev, unsure_at, mode, posted_at, closed_at FROM slack_posts;
	DROP TABLE slack_posts;
	ALTER TABLE slack_posts_v33 RENAME TO slack_posts;
	CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;
	CREATE TABLE slack_inbox_v33 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		thread_ts TEXT,
		kind TEXT NOT NULL CHECK (kind IN ('answer', 'topo', 'chief', 'untracked', 'command')),
		target TEXT,
		text TEXT NOT NULL,
		state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'done', 'interrupted')),
		created_at TEXT NOT NULL,
		PRIMARY KEY (channel, ts)
	);
	INSERT INTO slack_inbox_v33 (channel, ts, thread_ts, kind, target, text, state, created_at)
		SELECT channel, ts, thread_ts, kind, target, text, state, created_at FROM slack_inbox;
	DROP TABLE slack_inbox;
	ALTER TABLE slack_inbox_v33 RENAME TO slack_inbox;
	CREATE INDEX slack_inbox_state ON slack_inbox (state, ts);
	CREATE TABLE owner_events_v33 (
		id TEXT PRIMARY KEY,
		kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report')),
		subject TEXT NOT NULL,
		body TEXT NOT NULL,
		thread TEXT,
		outcome TEXT,
		acted_at TEXT,
		created_at TEXT NOT NULL,
		closed_at TEXT
	);
	INSERT INTO owner_events_v33 (id, kind, subject, body, thread, outcome, acted_at, created_at, closed_at)
		SELECT id, kind, subject, body, thread, outcome, acted_at, created_at, closed_at FROM owner_events;
	DROP TABLE owner_events;
	ALTER TABLE owner_events_v33 RENAME TO owner_events;
	CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
	CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
	CREATE INDEX owner_events_created ON owner_events (created_at);
	ALTER TABLE threads ADD COLUMN plan INTEGER NOT NULL DEFAULT 0;
	ALTER TABLE threads ADD COLUMN budget_from TEXT;
	CREATE TABLE slack_digest (
		kind TEXT NOT NULL,
		item TEXT NOT NULL,
		generation TEXT NOT NULL,
		line TEXT NOT NULL,
		captured_at TEXT NOT NULL,
		posted_at TEXT,
		PRIMARY KEY (kind, item, generation)
	);
	CREATE TABLE slack_sending (
		kind TEXT NOT NULL,
		item TEXT NOT NULL,
		generation TEXT NOT NULL,
		channel TEXT NOT NULL,
		started_at TEXT NOT NULL,
		PRIMARY KEY (kind, item, generation)
	);
	CREATE TABLE slack_watch (
		id INTEGER PRIMARY KEY CHECK (id = 1),
		channel TEXT NOT NULL,
		message_id TEXT NOT NULL,
		post_at TEXT NOT NULL
	);"##,
    r##"ALTER TABLE questions ADD COLUMN plan INTEGER NOT NULL DEFAULT 0;"##,
    r##"CREATE TABLE slack_inbox_v35 (
		channel TEXT NOT NULL,
		ts TEXT NOT NULL,
		thread_ts TEXT,
		kind TEXT NOT NULL CHECK (kind IN ('answer', 'topo', 'chief', 'untracked', 'command', 'mention')),
		target TEXT,
		text TEXT NOT NULL,
		state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'done', 'interrupted')),
		created_at TEXT NOT NULL,
		PRIMARY KEY (channel, ts)
	);
	INSERT INTO slack_inbox_v35 (channel, ts, thread_ts, kind, target, text, state, created_at)
		SELECT channel, ts, thread_ts, kind, target, text, state, created_at FROM slack_inbox;
	DROP TABLE slack_inbox;
	ALTER TABLE slack_inbox_v35 RENAME TO slack_inbox;
	CREATE INDEX slack_inbox_state ON slack_inbox (state, ts);"##,
    r##"CREATE TABLE wakes_v36 (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		key TEXT NOT NULL UNIQUE,
		thread TEXT NOT NULL REFERENCES threads(id),
		rule TEXT NOT NULL CHECK (rule IN ('checks-failed', 'review-commented', 'question-answered', 'resumed', 'rotated', 'worker', 'asked', 'handover', 'checks-passed', 'job-done', 'turn-failed')),
		event TEXT NOT NULL,
		question_id TEXT REFERENCES questions(id),
		created_at TEXT NOT NULL,
		session_id TEXT REFERENCES sessions(id),
		started_at TEXT,
		cause TEXT
	);
	INSERT INTO wakes_v36 (id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause)
		SELECT id, key, thread, rule, event, question_id, created_at, session_id, started_at, cause FROM wakes;
	DROP TABLE wakes;
	ALTER TABLE wakes_v36 RENAME TO wakes;
	CREATE INDEX wakes_pending ON wakes (thread) WHERE started_at IS NULL;
	CREATE INDEX wakes_rule ON wakes (thread, rule, created_at);"##,
    r##"CREATE TABLE subscriptions (
        thread TEXT NOT NULL REFERENCES threads(id),
        source TEXT NOT NULL CHECK (source IN ('slack', 'github', 'linear')),
        source_key TEXT NOT NULL,
        following INTEGER NOT NULL CHECK (following IN (0, 1)),
        PRIMARY KEY (thread, source, source_key)
    );
    CREATE INDEX subscriptions_source ON subscriptions (source, source_key);
    CREATE TABLE source_events (
        id TEXT PRIMARY KEY,
        source TEXT NOT NULL CHECK (source IN ('owner', 'slack', 'github', 'linear')),
        source_key TEXT NOT NULL,
        generation TEXT NOT NULL,
        text TEXT NOT NULL,
        mode TEXT NOT NULL CHECK (mode IN ('off', 'observe', 'auto')),
        state TEXT NOT NULL CHECK (state IN ('observed', 'queued', 'running', 'done', 'failed', 'interrupted')),
        policy_version INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        decision TEXT,
        UNIQUE (source, source_key, generation)
    );
    CREATE INDEX source_events_state ON source_events (state, created_at);
    CREATE TABLE source_deliveries (
        event TEXT NOT NULL REFERENCES source_events(id),
        thread TEXT NOT NULL REFERENCES threads(id),
        ask TEXT NOT NULL,
        PRIMARY KEY (event, thread)
    );
    CREATE TABLE watchdog_reports (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads(id),
        recovery INTEGER NOT NULL CHECK (recovery IN (0,1)),
        created_at TEXT NOT NULL
    );
    CREATE TABLE asks_v37 (
        id TEXT PRIMARY KEY,
        from_agent TEXT NOT NULL,
        to_agent TEXT NOT NULL,
        chain TEXT NOT NULL,
        stack TEXT NOT NULL,
        request TEXT NOT NULL,
        session_id TEXT REFERENCES sessions(id),
        status TEXT NOT NULL CHECK (status IN ('open', 'answered', 'expired')),
        created_at TEXT NOT NULL,
        deadline_at TEXT NOT NULL,
        answer TEXT,
        answered_at TEXT,
        answer_session_id TEXT REFERENCES sessions(id),
        typed_at TEXT
    );
    INSERT INTO asks_v37 SELECT id, from_agent, to_agent, chain, stack, request, session_id,
        status, created_at, deadline_at, answer, answered_at, answer_session_id, typed_at FROM asks;
    DROP TABLE asks;
    ALTER TABLE asks_v37 RENAME TO asks;
    CREATE INDEX asks_from ON asks (from_agent, created_at);
    CREATE INDEX asks_status ON asks (status, created_at);"##,
    r##"CREATE TABLE ahead_jobs (
        id TEXT PRIMARY KEY,
        event TEXT NOT NULL UNIQUE REFERENCES source_events(id),
        repo TEXT NOT NULL,
        source_key TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('ci','issue')),
        number INTEGER NOT NULL,
        base TEXT NOT NULL,
        base_branch TEXT NOT NULL,
        rule_hash TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('observed','queued','running','confirmed','not-reproduced','failed','interrupted','cancelled','publishing','published','unknown')),
        phase TEXT NOT NULL,
        candidate TEXT,
        gitdir TEXT,
        session_id TEXT,
        url TEXT,
        note TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );
    CREATE INDEX ahead_jobs_state ON ahead_jobs (state, created_at);
    CREATE TABLE ahead_runs (
        id TEXT PRIMARY KEY,
        job TEXT NOT NULL REFERENCES ahead_jobs(id),
        started_at TEXT NOT NULL,
        ended_at TEXT,
        directory TEXT,
        note TEXT
    );
    CREATE INDEX ahead_runs_started ON ahead_runs (started_at);
    CREATE TABLE ahead_processes (
        lease TEXT NOT NULL,
        tag TEXT NOT NULL,
        pid INTEGER NOT NULL,
        started REAL NOT NULL,
        pgid INTEGER NOT NULL,
        PRIMARY KEY (lease, pid, started)
    );"##,
    r##"CREATE TABLE slack_reviews (
        thread TEXT PRIMARY KEY,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        request_ts TEXT NOT NULL,
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        head TEXT NOT NULL,
        reviewer TEXT NOT NULL,
        own INTEGER NOT NULL,
        baseline_review INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        verify_started_at TEXT,
        result TEXT,
        reaction TEXT NOT NULL DEFAULT 'pending' CHECK (reaction IN ('pending','done','unavailable')),
        reacted_at TEXT,
        UNIQUE (channel, request_ts)
    );
    CREATE TABLE slack_posts_v39 (
        channel TEXT NOT NULL, ts TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('question','proposal','unknown','ready','event','progress','review')),
        item TEXT NOT NULL, thread TEXT, generation TEXT NOT NULL,
        rev INTEGER NOT NULL DEFAULT 0, rendered_rev INTEGER NOT NULL DEFAULT 0,
        unsure_at TEXT,
        mode TEXT NOT NULL DEFAULT 'buttons' CHECK (mode IN ('buttons','confirm','reasons')),
        posted_at TEXT NOT NULL, closed_at TEXT,
        PRIMARY KEY (channel, ts), UNIQUE (kind, item, generation)
    );
    INSERT INTO slack_posts_v39 SELECT channel,ts,kind,item,thread,generation,rev,rendered_rev,unsure_at,mode,posted_at,closed_at FROM slack_posts;
    DROP TABLE slack_posts;
    ALTER TABLE slack_posts_v39 RENAME TO slack_posts;
    CREATE INDEX slack_posts_to_check ON slack_posts (posted_at, ts) WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL;"##,
    r##"CREATE TABLE automation_rules (
        name TEXT PRIMARY KEY,
        since TEXT NOT NULL
    );
    CREATE TABLE automation_runs (
        automation TEXT NOT NULL,
        event TEXT NOT NULL,
        subject TEXT NOT NULL,
        outcome TEXT NOT NULL CHECK (outcome IN ('shadowed', 'acted', 'failed')),
        detail TEXT,
        created_at TEXT NOT NULL,
        PRIMARY KEY (automation, event)
    );
    CREATE INDEX automation_runs_at ON automation_runs (created_at);"##,
    r##"ALTER TABLE threads ADD COLUMN profile TEXT;"##,
    r##"ALTER TABLE threads ADD COLUMN limited_until TEXT;"##,
    r##"ALTER TABLE owner_events ADD COLUMN tick TEXT;"##,
    r##"ALTER TABLE questions ADD COLUMN tick TEXT;"##,
    r##"ALTER TABLE tickets ADD COLUMN specialist TEXT;
ALTER TABLE tickets ADD COLUMN tick TEXT;"##,
    r##"CREATE TABLE memory_v46 (
		id TEXT PRIMARY KEY,
		scope TEXT NOT NULL CHECK (scope IN ('agent', 'project', 'shared')),
		owner TEXT NOT NULL,
		text TEXT NOT NULL,
		created_at TEXT NOT NULL
	);
	INSERT INTO memory_v46 (id, scope, owner, text, created_at)
		SELECT id, scope, owner, text, created_at FROM memory;
	DROP TABLE memory;
	ALTER TABLE memory_v46 RENAME TO memory;
	CREATE INDEX memory_owner ON memory (scope, owner, created_at);"##,
    r##"ALTER TABLE threads ADD COLUMN primary_profile TEXT;
ALTER TABLE threads ADD COLUMN primary_until TEXT;"##,
    r##"CREATE TABLE owner_events_v48 (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread TEXT,
        outcome TEXT,
        acted_at TEXT,
        created_at TEXT NOT NULL,
        closed_at TEXT,
        tick TEXT
    );
    INSERT INTO owner_events_v48 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
        SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
    DROP TABLE owner_events;
    ALTER TABLE owner_events_v48 RENAME TO owner_events;
    CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
    CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
    CREATE INDEX owner_events_created ON owner_events (created_at);"##,
    r##"ALTER TABLE slack_reviews ADD COLUMN executor TEXT NOT NULL DEFAULT 'thread' CHECK (executor IN ('thread','watcher'));
    ALTER TABLE slack_reviews ADD COLUMN receipt TEXT;"##,
    r##"CREATE TABLE slack_notification_routes (
        kind TEXT NOT NULL CHECK (kind = 'event'),
        item TEXT NOT NULL,
        generation TEXT NOT NULL,
        channel TEXT NOT NULL,
        subject TEXT NOT NULL,
        root_ts TEXT,
        retired INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0,1)),
        created_at TEXT NOT NULL,
        PRIMARY KEY (kind, item, generation)
    );
    CREATE INDEX slack_notification_subject ON slack_notification_routes (channel, subject, created_at);"##,
    r##"CREATE TABLE slack_review_sources (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        thread TEXT NOT NULL REFERENCES slack_reviews(thread) ON DELETE CASCADE,
        channel TEXT NOT NULL,
        ts TEXT NOT NULL,
        eyes_done INTEGER NOT NULL DEFAULT 0 CHECK (eyes_done IN (0, 1)),
        reset_status INTEGER NOT NULL DEFAULT 0 CHECK (reset_status IN (0, 1)),
        UNIQUE (channel, ts)
    );
    CREATE INDEX slack_review_sources_thread ON slack_review_sources(thread, id);"##,
    r##"ALTER TABLE sessions ADD COLUMN ask_id TEXT;
CREATE INDEX sessions_one_shot ON sessions (kind, ended_at);"##,
    r##"ALTER TABLE threads ADD COLUMN note TEXT;
ALTER TABLE threads ADD COLUMN note_at TEXT;"##,
    r##"ALTER TABLE slack_reviews ADD COLUMN evidence_key TEXT;
ALTER TABLE slack_reviews ADD COLUMN evidence_at TEXT;"##,
    r##"CREATE TABLE relays (
        thread TEXT PRIMARY KEY,
        plan_profile TEXT NOT NULL,
        implement_profile TEXT NOT NULL,
        phase TEXT NOT NULL CHECK (phase IN ('planning','judging','amending','asking','implementing','stopped')),
        authors TEXT NOT NULL,
        print TEXT,
        attempt TEXT,
        adversary TEXT,
        adversary_family TEXT,
        verdict TEXT CHECK (verdict IN ('approve','contest','failed')),
        findings TEXT,
        question TEXT,
        message TEXT,
        contests INTEGER NOT NULL DEFAULT 0,
        returns INTEGER NOT NULL DEFAULT 0,
        runs INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );"##,
    r##"ALTER TABLE sessions ADD COLUMN profile TEXT;
ALTER TABLE sessions ADD COLUMN stage TEXT CHECK (stage IN ('plan','implement','adversary'));"##,
    r##"CREATE TABLE pr_autofix (
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        passes INTEGER NOT NULL DEFAULT 0,
        head TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('fixing','clean','exhausted')),
        findings INTEGER NOT NULL DEFAULT 0,
        detail TEXT,
        thread TEXT,
        requested_heads TEXT NOT NULL DEFAULT '[]',
        clean_head TEXT,
        updated_at TEXT NOT NULL,
        delivered INTEGER NOT NULL DEFAULT 0,
        starts INTEGER NOT NULL DEFAULT 0,
        claimed_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (repo, number)
    );"##,
    r##"ALTER TABLE questions ADD COLUMN recommended_text TEXT;"##,
    r##"ALTER TABLE owner_prs ADD COLUMN review TEXT NOT NULL DEFAULT 'null';
    CREATE TABLE tech_pr_scans (
        channel TEXT PRIMARY KEY,
        oldest TEXT NOT NULL,
        latest TEXT NOT NULL,
        cursor TEXT NOT NULL,
        next_at INTEGER NOT NULL
    );
    CREATE TABLE tech_pr_messages (
        channel TEXT NOT NULL,
        ts TEXT NOT NULL,
        prs TEXT NOT NULL,
        applied TEXT NOT NULL DEFAULT 'null',
        ignored INTEGER NOT NULL DEFAULT 0 CHECK(ignored IN (0,1)),
        attempted_at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY(channel,ts)
    );"##,
    r##"CREATE TABLE health_buckets (
        hour INTEGER NOT NULL,
        key TEXT NOT NULL,
        calls INTEGER NOT NULL,
        ok INTEGER NOT NULL,
        failed INTEGER NOT NULL,
        timeouts INTEGER NOT NULL,
        cancelled INTEGER NOT NULL,
        duration_us INTEGER NOT NULL,
        max_us INTEGER NOT NULL,
        PRIMARY KEY(hour, key)
    );"##,
    r##"CREATE TABLE queued_starts (
        id TEXT PRIMARY KEY,
        queue TEXT NOT NULL,
        project TEXT NOT NULL,
        slug TEXT NOT NULL,
        params TEXT NOT NULL,
        created_by TEXT NOT NULL,
        parent TEXT,
        state TEXT NOT NULL CHECK (state IN ('queued','started','failed','cancelled')),
        thread TEXT REFERENCES threads(id),
        error TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        CHECK ((state = 'started') = (thread IS NOT NULL))
    );
    CREATE INDEX queued_starts_state ON queued_starts (state, queue, created_at);
    CREATE TABLE queue_caps (
        queue TEXT PRIMARY KEY,
        max INTEGER NOT NULL CHECK (max BETWEEN 1 AND 8),
        set_by TEXT NOT NULL,
        updated_at TEXT NOT NULL
    );"##,
    r##"CREATE TABLE deferred_handovers (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads(id),
        step TEXT NOT NULL,
        harness TEXT,
        profile TEXT,
        model TEXT,
        effort TEXT,
        author_kind TEXT NOT NULL CHECK (author_kind IN ('owner','chief','specialist','coordinator')),
        author_name TEXT,
        state TEXT NOT NULL CHECK (state IN ('waiting','applied','expired','cancelled')),
        waits_on TEXT NOT NULL,
        error TEXT,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        CHECK ((author_kind IN ('specialist','coordinator')) = (author_name IS NOT NULL))
    );
    CREATE UNIQUE INDEX deferred_handovers_waiting ON deferred_handovers (thread) WHERE state = 'waiting';
    CREATE INDEX deferred_handovers_state ON deferred_handovers (state, updated_at);"##,
    r##"ALTER TABLE automation_runs RENAME TO automation_runs_v62;
    CREATE TABLE automation_runs (
        automation TEXT NOT NULL,
        event TEXT NOT NULL,
        subject TEXT NOT NULL,
        outcome TEXT NOT NULL CHECK (outcome IN ('shadowed', 'acted', 'failed', 'reserved', 'verify-needed', 'acknowledged', 'closed-unverified')),
        detail TEXT,
        created_at TEXT NOT NULL,
        action TEXT CHECK (action IN ('start','retry-thread','retry-ticket')),
        settled_at TEXT,
        PRIMARY KEY (automation, event),
        CHECK (action IS NOT NULL OR outcome IN ('shadowed','acted','failed'))
    );
    INSERT INTO automation_runs(automation,event,subject,outcome,detail,created_at)
        SELECT automation,event,subject,outcome,detail,created_at FROM automation_runs_v62 ORDER BY rowid;
    DROP TABLE automation_runs_v62;
    CREATE INDEX automation_runs_at ON automation_runs (created_at);
    CREATE UNIQUE INDEX automation_event_hold ON automation_runs (event)
        WHERE outcome IN ('reserved','verify-needed');"##,
    include_str!("db/ci_recovery.sql"),
    "ALTER TABLE sessions ADD COLUMN runtime TEXT;",
    r##"CREATE TABLE owner_events_v66 (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved', 'conflict')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread TEXT,
        outcome TEXT,
        acted_at TEXT,
        created_at TEXT NOT NULL,
        closed_at TEXT,
        tick TEXT
    );
    INSERT INTO owner_events_v66 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
        SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
    DROP TABLE owner_events;
    ALTER TABLE owner_events_v66 RENAME TO owner_events;
    CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget');
    CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
    CREATE INDEX owner_events_created ON owner_events (created_at);
    ALTER TABLE owner_prs ADD COLUMN conflict TEXT;"##,
    r##"CREATE TABLE journal (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        at TEXT NOT NULL,
        kind TEXT NOT NULL,
        thread TEXT,
        subject TEXT NOT NULL,
        text TEXT NOT NULL
    );
    CREATE INDEX journal_at ON journal (at);
    CREATE TABLE journal_meta (epoch TEXT NOT NULL);
    INSERT INTO journal_meta (epoch) VALUES (lower(hex(randomblob(16))));"##,
    r##"CREATE INDEX wakes_started ON wakes (started_at);
CREATE INDEX ticks_ended ON ticks (ended_at);"##,
    include_str!("db/thread_steps.sql"),
    "ALTER TABLE sessions ADD COLUMN mode TEXT;\nALTER TABLE sessions ADD COLUMN follow_up INTEGER NOT NULL DEFAULT 0;\nALTER TABLE sessions ADD COLUMN launch TEXT;",
    "CREATE TABLE ladder (thread TEXT PRIMARY KEY REFERENCES threads(id), since TEXT, step INTEGER NOT NULL DEFAULT 0, step_at TEXT, updated_at TEXT NOT NULL);",
    "ALTER TABLE threads ADD COLUMN done_when TEXT;\nALTER TABLE threads ADD COLUMN done_evidence TEXT;\nALTER TABLE threads ADD COLUMN resolve_reason TEXT;",
    "CREATE TABLE followups (id TEXT PRIMARY KEY, created_by TEXT NOT NULL, thread TEXT REFERENCES threads(id), text TEXT NOT NULL, due_at TEXT, on_event TEXT CHECK (on_event IN ('checks','resolved')), created_at TEXT NOT NULL, closed_at TEXT, outcome TEXT, CHECK ((due_at IS NULL) <> (on_event IS NULL)), CHECK (on_event IS NULL OR thread IS NOT NULL));",
    "CREATE TABLE fixed_notices (repo TEXT NOT NULL, number INTEGER NOT NULL, reviewer TEXT NOT NULL, event TEXT NOT NULL, url TEXT NOT NULL, branch TEXT NOT NULL, thread TEXT, pushed_at INTEGER NOT NULL, state TEXT NOT NULL CHECK (state IN ('waiting','woken','due','sent','skipped')), email TEXT, detail TEXT, updated_at TEXT NOT NULL, PRIMARY KEY (repo, number, reviewer, event));\nCREATE TABLE reviewer_slack (login TEXT PRIMARY KEY, email TEXT, slack TEXT, missing TEXT, checked_at TEXT NOT NULL);",
    r##"CREATE TABLE slack_reviews_old AS SELECT * FROM slack_reviews;
    CREATE TABLE slack_review_sources_old AS SELECT * FROM slack_review_sources;
    DROP TABLE slack_review_sources;
    DROP TABLE slack_reviews;
    CREATE TABLE slack_reviews (
        thread TEXT PRIMARY KEY,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        request_ts TEXT NOT NULL,
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        head TEXT NOT NULL,
        reviewer TEXT NOT NULL,
        own INTEGER NOT NULL,
        baseline_review INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        verify_started_at TEXT,
        result TEXT,
        reaction TEXT NOT NULL DEFAULT 'pending' CHECK (reaction IN ('pending','done','unavailable')),
        reacted_at TEXT,
        executor TEXT NOT NULL DEFAULT 'thread' CHECK (executor IN ('thread','watcher')),
        receipt TEXT,
        evidence_key TEXT,
        evidence_at TEXT,
        UNIQUE (channel, request_ts, repo, number)
    );
    CREATE TABLE slack_review_sources (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        thread TEXT NOT NULL REFERENCES slack_reviews(thread) ON DELETE CASCADE,
        channel TEXT NOT NULL,
        ts TEXT NOT NULL,
        eyes_done INTEGER NOT NULL DEFAULT 0 CHECK (eyes_done IN (0, 1)),
        reset_status INTEGER NOT NULL DEFAULT 0 CHECK (reset_status IN (0, 1)),
        UNIQUE (thread, channel, ts)
    );
    INSERT INTO slack_reviews (thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,verify_started_at,result,reaction,reacted_at,executor,receipt,evidence_key,evidence_at)
        SELECT thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,verify_started_at,result,reaction,reacted_at,executor,receipt,evidence_key,evidence_at FROM slack_reviews_old ORDER BY rowid;
    INSERT INTO slack_review_sources (id,thread,channel,ts,eyes_done,reset_status)
        SELECT id,thread,channel,ts,eyes_done,reset_status FROM slack_review_sources_old ORDER BY id;
    DROP TABLE slack_review_sources_old;
    DROP TABLE slack_reviews_old;
    CREATE INDEX slack_review_sources_thread ON slack_review_sources(thread, id);
    CREATE INDEX slack_review_sources_message ON slack_review_sources(channel, ts);"##,
    "ALTER TABLE wakes ADD COLUMN head TEXT;",
    "CREATE TABLE reaction_gate (id INTEGER PRIMARY KEY CHECK (id = 1), enabled_at INTEGER NOT NULL);\nCREATE TABLE reaction_triggers (channel TEXT NOT NULL, ts TEXT NOT NULL, event_ts TEXT NOT NULL, PRIMARY KEY (channel, ts, event_ts));",
    r##"CREATE TABLE review_followups (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        channel TEXT NOT NULL,
        root_ts TEXT NOT NULL,
        request_ts TEXT NOT NULL,
        repo TEXT NOT NULL,
        number INTEGER NOT NULL,
        thread TEXT NOT NULL,
        head TEXT NOT NULL,
        verified_head TEXT NOT NULL,
        verified_at INTEGER NOT NULL,
        replied_at INTEGER NOT NULL,
        last_event_at INTEGER NOT NULL,
        runs INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'closed')),
        reason TEXT,
        updated_at TEXT NOT NULL,
        UNIQUE (channel, root_ts, repo, number)
    );
    CREATE INDEX review_followups_open ON review_followups(state, id);"##,
    r##"CREATE TABLE owner_events_v79 (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('ready', 'feedback', 'red', 'ended', 'pane', 'thread', 'ticket', 'budget', 'report', 'approved', 'conflict', 'spend')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread TEXT,
        outcome TEXT,
        acted_at TEXT,
        created_at TEXT NOT NULL,
        closed_at TEXT,
        tick TEXT
    );
    INSERT INTO owner_events_v79 (id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick)
        SELECT id,kind,subject,body,thread,outcome,acted_at,created_at,closed_at,tick FROM owner_events;
    DROP TABLE owner_events;
    ALTER TABLE owner_events_v79 RENAME TO owner_events;
    CREATE UNIQUE INDEX owner_events_one_open ON owner_events (kind, subject) WHERE closed_at IS NULL AND kind IN ('ready', 'pane', 'thread', 'ticket', 'budget', 'spend');
    CREATE INDEX owner_events_open ON owner_events (subject) WHERE closed_at IS NULL;
    CREATE INDEX owner_events_created ON owner_events (created_at);"##,
    r##"ALTER TABLE questions ADD COLUMN reminded_at TEXT;"##,
    r##"ALTER TABLE tickets ADD COLUMN move_attempts INTEGER NOT NULL DEFAULT 0;
    UPDATE tickets SET move_attempts = 1 WHERE move_tried_at IS NOT NULL;"##,
];

/// A stored published verdict can be compared with the exact GitHub review it links.
/// Dry runs and terminal failures have no GitHub verdict to compare.
pub fn metrics_review_endpoint(review: &SlackReview) -> Option<String> {
    let result: Value = serde_json::from_str(review.result.as_deref()?).ok()?;
    let url = result["review_url"].as_str()?;
    let (path, id) = url.rsplit_once("#pullrequestreview-")?;
    let expected = format!("https://github.com/{}/pull/{}", review.repo, review.number);
    let parts: Vec<_> = review.repo.split('/').collect();
    if parts.len() != 2
        || parts.iter().any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
        || !path.eq_ignore_ascii_case(&expected)
        || id.is_empty()
        || !id.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(format!(
        "repos/{}/pulls/{}/reviews/{id}",
        review.repo, review.number
    ))
}

pub fn metrics_review_matches(review: &SlackReview, actual: &Value) -> bool {
    let Some(result) = review
        .result
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
    else {
        return false;
    };
    let state = match result["verdict"].as_str() {
        Some("approved") => "APPROVED",
        Some("changes-requested") => "CHANGES_REQUESTED",
        Some("commented") => "COMMENTED",
        _ => return false,
    };
    metrics_review_endpoint(review).is_some()
        && actual["state"] == state
        && actual["commit_id"] == review.head
        && actual["user"]["login"]
            .as_str()
            .is_some_and(|login| login.eq_ignore_ascii_case(&review.reviewer))
        && actual["html_url"]
            .as_str()
            .zip(result["review_url"].as_str())
            .is_some_and(|(actual, expected)| actual.eq_ignore_ascii_case(expected))
        && actual["submitted_at"]
            .as_str()
            .and_then(parse_ms)
            .zip(parse_ms(&review.created_at))
            .is_some_and(|(submitted, created)| submitted >= created)
}

/// `SCHEMA_VERSION`.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// A handoff note asked of a thread's session (migration 26).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffAsk {
    pub thread: String,
    pub session: String,
    pub asked_at: String,
    pub tokens: u64,
}

const KEPT_TICKS: i64 = 10;
const DIGEST_KEPT_MS: i64 = 7 * 24 * 60 * 60 * 1000;

const OUTCOME_AT: &str =
    "COALESCE(settled_at, CASE WHEN status = 'expired' THEN expires_at ELSE decided_at END)";

fn now() -> String {
    iso_string(now_ms())
}

/// A JSON column read back; a bad text fails the row, not the process.
fn json_column<T: DeserializeOwned>(row: &Row<'_>, name: &str) -> rusqlite::Result<T> {
    let index = row.as_ref().column_index(name)?;
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

fn json_text<T: Serialize + ?Sized>(value: &T) -> Res<String> {
    serde_json::to_string(value).map_err(|error| Failure::Message(error.to_string()))
}

fn run_row(row: &Row<'_>) -> rusqlite::Result<RunRecord> {
    Ok(RunRecord {
        id: row.get("id")?,
        pid: row.get("pid")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
        clean: row.get::<_, i64>("clean")? == 1,
        reason: row.get("reason")?,
    })
}

fn session_row(row: &Row<'_>) -> rusqlite::Result<SessionRecord> {
    let stack: Option<String> = row.get("stack")?;
    let stack = match stack {
        None => Vec::new(),
        Some(text) => serde_json::from_str(&text).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
        })?,
    };
    let input: Option<i64> = row.get("input_tokens")?;
    let cached: Option<i64> = row.get("cached_input_tokens")?;
    let output: Option<i64> = row.get("output_tokens")?;
    let tokens = match (input, cached, output) {
        (Some(input_tokens), Some(cached_input_tokens), Some(output_tokens)) => {
            Some(SessionTokens {
                input_tokens,
                cached_input_tokens,
                output_tokens,
            })
        }
        _ => None,
    };
    Ok(SessionRecord {
        id: row.get("id")?,
        run_id: row.get("run_id")?,
        kind: row.get("kind")?,
        harness: row.get("harness")?,
        agent: row.get("agent")?,
        chain: row.get("chain")?,
        stack,
        agent_name: row.get("agent_name")?,
        cwd: row.get("cwd")?,
        thread: row.get("thread")?,
        workspace_id: row.get("workspace_id")?,
        pane_id: row.get("pane_id")?,
        pid: row.get("pid")?,
        pid_started_at_ms: row.get("pid_started_at_ms")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
        outcome: row.get("outcome")?,
        exit_code: row.get("exit_code")?,
        tokens,
        profile: row.get("profile")?,
        stage: row.get("stage")?,
        runtime: row.get("runtime")?,
        mode: row.get("mode")?,
        follow_up: row.get::<_, i64>("follow_up")? != 0,
        launch: row.get("launch")?,
    })
}

fn thread_row(row: &Row<'_>) -> rusqlite::Result<ThreadRecord> {
    let number: Option<i64> = row.get("pr_number")?;
    let url: Option<String> = row.get("pr_url")?;
    let state: Option<PrState> = row.get("pr_state")?;
    let pr = match (number, url, state) {
        (Some(number), Some(url), Some(state)) => Some(ThreadPr {
            number,
            url,
            state,
            waiting: row.get("pr_waiting")?,
        }),
        _ => None,
    };
    Ok(ThreadRecord {
        id: row.get("id")?,
        project: row.get("project")?,
        slug: row.get("slug")?,
        repo: row.get("repo")?,
        branch: row.get("branch")?,
        base: row.get("base")?,
        dir: row.get("dir")?,
        task: row.get("task")?,
        state: row.get("state")?,
        error: row.get("error")?,
        session_id: row.get("session_id")?,
        created_by: row.get("created_by")?,
        prepared_at: row.get("prepared_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        pr,
        slept_at: row.get("slept_at")?,
        resolution: row.get("resolution")?,
        resolved_at: row.get("resolved_at")?,
        resolved_head: row.get("resolved_head")?,
        kept: row.get("kept")?,
        kind: row.get("kind")?,
        checks_passed_at: row.get("checks_passed_at")?,
        parent: row.get("parent")?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        pr_ready: row.get("pr_ready")?,
        reported: row.get("reported")?,
        done_at: row.get("done_at")?,
        harness: row
            .get::<_, Option<String>>("harness")?
            .and_then(|text| HARNESS_KINDS.into_iter().find(|kind| kind.as_str() == text)),
        profile: row.get("profile")?,
        step: row.get("step")?,
        handover_from: row.get("handover_from")?,
        kept_attempts: row.get("kept_attempts")?,
        kept_retry_at: row.get("kept_retry_at")?,
        limited_until: row.get("limited_until")?,
        decider_at: row.get("decider_at")?,
        plan: row.get::<_, i64>("plan")? != 0,
        budget_from: row.get("budget_from")?,
        primary_profile: row.get("primary_profile")?,
        primary_until: row.get("primary_until")?,
        note: row.get("note")?,
        note_at: row.get("note_at")?,
        done_when: row.get("done_when")?,
        done_evidence: row.get("done_evidence")?,
        resolve_reason: row.get("resolve_reason")?,
    })
}

/// A thread row that also carries `count(*) OVER () AS total`.
fn thread_row_total(row: &Row<'_>) -> rusqlite::Result<(ThreadRecord, i64)> {
    Ok((thread_row(row)?, row.get("total")?))
}

fn queued_start_row(row: &Row<'_>) -> rusqlite::Result<QueuedStart> {
    Ok(QueuedStart {
        id: row.get("id")?,
        queue: row.get("queue")?,
        project: row.get("project")?,
        slug: row.get("slug")?,
        params: json_column(row, "params")?,
        created_by: row.get("created_by")?,
        parent: row.get("parent")?,
        state: row.get("state")?,
        thread: row.get("thread")?,
        error: row.get("error")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn deferred_handover_row(row: &Row<'_>) -> rusqlite::Result<DeferredHandover> {
    Ok(DeferredHandover {
        id: row.get("id")?,
        thread: row.get("thread")?,
        step: row.get("step")?,
        harness: row
            .get::<_, Option<String>>("harness")?
            .and_then(|text| HARNESS_KINDS.into_iter().find(|kind| kind.as_str() == text)),
        profile: row.get("profile")?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        author_kind: row.get("author_kind")?,
        author_name: row.get("author_name")?,
        state: row.get("state")?,
        waits_on: row.get("waits_on")?,
        error: row.get("error")?,
        created_at: row.get("created_at")?,
        expires_at: row.get("expires_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn wake_row(row: &Row<'_>) -> rusqlite::Result<WakeRecord> {
    Ok(WakeRecord {
        id: row.get("id")?,
        key: row.get("key")?,
        thread: row.get("thread")?,
        rule: row.get("rule")?,
        event: row.get("event")?,
        cause: row.get("cause")?,
        question_id: row.get("question_id")?,
        created_at: row.get("created_at")?,
        session_id: row.get("session_id")?,
        started_at: row.get("started_at")?,
    })
}

fn ask_row(row: &Row<'_>) -> rusqlite::Result<AskRecord> {
    Ok(AskRecord {
        id: row.get("id")?,
        from: row.get("from_agent")?,
        to: row.get("to_agent")?,
        chain: row.get("chain")?,
        stack: json_column(row, "stack")?,
        request: row.get("request")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        deadline_at: row.get("deadline_at")?,
        answer: row.get("answer")?,
        answered_at: row.get("answered_at")?,
        typed_at: row.get("typed_at")?,
    })
}

/// Why a handover that waited was cancelled by another one.
pub const ANOTHER_HANDOVER: &str = "another handover was applied";

/// Why a handover that waited was cancelled by the resolve of its thread.
pub const THREAD_RESOLVED: &str = "the thread is resolved";

/// `hand_over`'s writes, inside the caller's transaction. A handover that
/// waits for the thread is cancelled by any other that lands on it.
fn hand_over_in(
    conn: &Connection,
    id: &str,
    next: &Handover,
    own_event: Option<&str>,
) -> Res<ThreadRecord> {
    if let Some(event) = automations::retry_hold_on(conn, id, "retry-thread", own_event)?
        && exists(
            conn,
            "SELECT 1 FROM threads WHERE id=? AND state='failed'",
            [id],
        )?
    {
        return Err(Failure::Refused(format!(
            "Verify automation event {event} before relaunching."
        )));
    }
    let at = now();
    execute(
        conn,
        "UPDATE deferred_handovers SET state = 'cancelled', error = ?, updated_at = ? WHERE thread = ? AND state = 'waiting'",
        params![ANOTHER_HANDOVER, at, id],
    )?;
    execute(
        conn,
        "UPDATE threads SET harness = ?, profile = ?, model = ?, effort = ?, step = ?, handover_from = ?, primary_profile = ?, primary_until = ?, updated_at = ?, error = CASE WHEN state = 'failed' THEN NULL ELSE error END, state = CASE WHEN state = 'failed' THEN 'sleeping' ELSE state END WHERE id = ?",
        params![
            next.harness.map(HarnessKind::as_str),
            next.profile,
            next.model,
            next.effort,
            next.step,
            next.from,
            next.primary.as_ref().map(|(profile, _)| profile),
            next.primary.as_ref().map(|(_, until)| until),
            at,
            id,
        ],
    )?;
    execute(
        conn,
        "INSERT INTO wakes (key, thread, rule, event, created_at) VALUES (?, ?, 'handover', ?, ?)",
        params![next.key, id, next.event, at],
    )?;
    journal::journal_wake(conn, id, &next.key, WakeRuleName::Handover, None)?;
    thread_by_id(conn, id)
}

fn escalate_in(
    conn: &Connection,
    id: &str,
    text: &str,
    recommended: Option<&str>,
    recommended_text: Option<&str>,
    at: &str,
) -> Res<bool> {
    let escalated = execute(
        conn,
        "UPDATE questions SET escalated_at = ?, escalation = ?, recommended = ?, recommended_text = ? WHERE id = ? AND status = 'open'",
        params![at, text, recommended, recommended_text, id],
    )? == 1;
    if escalated {
        execute(
            conn,
            "UPDATE slack_posts SET rev = rev + 1 WHERE kind = 'question' AND item = ? AND closed_at IS NULL",
            params![id],
        )?;
    }
    Ok(escalated)
}

fn record_question_in(conn: &Connection, question: &NewQuestion) -> Res<(QuestionRecord, bool)> {
    let (from_agent, from_thread) = match &question.from {
        QuestionFrom::Agent(agent) => (Some(agent.as_str()), None),
        QuestionFrom::Thread(thread) => (None, Some(thread.as_str())),
    };
    let changes = execute(
        conn,
        "INSERT OR IGNORE INTO questions (id, from_agent, from_thread, project, chain, digest, session_id, text, options, status, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'open', ?)",
        params![
            question.id,
            from_agent,
            from_thread,
            question.project,
            question.chain,
            question.digest,
            question.session_id,
            question.text,
            json_text(&question.options)?,
            question.created_at,
        ],
    )?;
    let row = match &question.from {
        QuestionFrom::Agent(agent) => query_one(
            conn,
            "SELECT * FROM questions WHERE from_agent = ? AND chain = ? AND digest = ?",
            params![agent, question.chain, question.digest],
            question_row,
        )?,
        QuestionFrom::Thread(thread) => query_one(
            conn,
            "SELECT * FROM questions WHERE from_thread = ? AND chain = ? AND digest = ?",
            params![thread, question.chain, question.digest],
            question_row,
        )?,
    }
    .ok_or_else(|| Failure::Storage(StorageError::new("storage: question row vanished")))?;
    if changes == 1 {
        journal::journal_in(
            conn,
            "question",
            from_thread,
            &row.id,
            &format!("asked {}", question.chain),
        )?;
    }
    Ok((row, changes == 1))
}

/// Answers an open question and journals it, in one transaction.
fn answer_in(conn: &Connection, id: &str, answer: &QuestionAnswer, by: Option<&str>) -> Res<bool> {
    transaction(conn, false, || {
        let answered = match by {
            None => execute(
                conn,
                "UPDATE questions SET status = 'answered', answer_key = ?, answer_text = ?, answered_at = ? WHERE id = ? AND status = 'open'",
                params![answer.key, answer.text, answer.at, id],
            )?,
            Some(by) => execute(
                conn,
                "UPDATE questions SET status = 'answered', answer_key = ?, answer_text = ?, answered_at = ?, answered_by = ? WHERE id = ? AND status = 'open'",
                params![answer.key, answer.text, answer.at, by, id],
            )?,
        } == 1;
        if answered {
            let thread: Option<String> = conn.query_row(
                "SELECT from_thread FROM questions WHERE id = ?",
                params![id],
                |row| row.get(0),
            )?;
            let mut text = format!("answered {}", answer.key.as_deref().unwrap_or("text"));
            if let Some(by) = by {
                text.push_str(" by ");
                text.push_str(by);
            }
            journal::journal_in(conn, "question", thread.as_deref(), id, &text)?;
        }
        Ok(answered)
    })
}

fn question_row(row: &Row<'_>) -> rusqlite::Result<QuestionRecord> {
    let from_thread: Option<String> = row.get("from_thread")?;
    let from = match from_thread {
        None => {
            let agent: Option<String> = row.get("from_agent")?;
            QuestionFrom::Agent(agent.unwrap_or_default())
        }
        Some(thread) => QuestionFrom::Thread(thread),
    };
    let answered_at: Option<String> = row.get("answered_at")?;
    let answer = match answered_at {
        None => None,
        Some(at) => Some(QuestionAnswer {
            key: row.get("answer_key")?,
            text: row.get("answer_text")?,
            at,
        }),
    };
    Ok(QuestionRecord {
        id: row.get("id")?,
        from,
        project: row.get("project")?,
        text: row.get("text")?,
        options: json_column(row, "options")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        answer,
        coordinator: row.get::<_, i64>("coordinator")? != 0,
        escalated_at: row.get("escalated_at")?,
        escalation: row.get("escalation")?,
        recommended: row.get("recommended")?,
        recommended_text: row.get("recommended_text")?,
        answered_by: row.get("answered_by")?,
        decider_at: row.get("decider_at")?,
        opened: row.get("opened")?,
    })
}

fn slack_post_row(row: &Row<'_>) -> rusqlite::Result<SlackPost> {
    Ok(SlackPost {
        channel: row.get("channel")?,
        ts: row.get("ts")?,
        kind: row.get("kind")?,
        item: row.get("item")?,
        thread: row.get("thread")?,
        generation: row.get("generation")?,
        rev: row.get("rev")?,
        rendered_rev: row.get("rendered_rev")?,
        unsure_at: row.get("unsure_at")?,
        mode: row.get("mode")?,
        posted_at: row.get("posted_at")?,
        closed_at: row.get("closed_at")?,
    })
}

fn owner_pr_row(row: &Row<'_>) -> rusqlite::Result<OwnerPr> {
    Ok(OwnerPr {
        review: json_column(row, "review")?,
        repo: row.get("repo")?,
        number: row.get("number")?,
        url: row.get("url")?,
        title: row.get("title")?,
        draft: row.get("draft")?,
        ready: row.get("ready")?,
        red: row.get("red")?,
        conflict: row.get("conflict")?,
        seen: json_column(row, "seen")?,
    })
}

/// Subject prefix of the reports the routines' incident rule records.
pub const ROUTINE_SUBJECT: &str = "routine:";

/// A routine report, as a condition on `owner_events`.
const ROUTINE_REPORT: &str = "kind = 'report' AND substr(subject, 1, 8) = 'routine:'";

/// Routine reports closed before the cut (one `?`) that are not the last recorded for their
/// routine name and label. Their Slack posts go with them, in the same pass and never before.
const ROUTINE_GONE: &str = "SELECT e.id FROM owner_events e WHERE e.kind = 'report' AND substr(e.subject, 1, 8) = 'routine:' AND e.closed_at < ? AND e.rowid <> (SELECT max(o.rowid) FROM owner_events o WHERE o.kind = 'report' AND substr(o.subject, 1, 8) = 'routine:' AND json_extract(o.body, '$.routine') IS json_extract(e.body, '$.routine') AND json_extract(o.body, '$.label') IS json_extract(e.body, '$.label'))";

fn event_row(row: &Row<'_>) -> rusqlite::Result<OwnerEvent> {
    Ok(OwnerEvent {
        id: row.get("id")?,
        kind: row.get("kind")?,
        subject: row.get("subject")?,
        body: json_column(row, "body")?,
        thread: row.get("thread")?,
        outcome: row.get("outcome")?,
        acted_at: row.get("acted_at")?,
        created_at: row.get("created_at")?,
        closed_at: row.get("closed_at")?,
    })
}

fn claim_owner_event(conn: &Connection, id: &str, at: &str, stale: &str) -> Res<bool> {
    let claimed = execute(
        conn,
        "UPDATE owner_events SET acted_at = ? WHERE id = ? AND closed_at IS NULL AND (acted_at IS NULL OR acted_at < ?) AND NOT EXISTS (SELECT 1 FROM automation_runs WHERE event = owner_events.id AND outcome IN ('reserved','verify-needed'))",
        params![at, id, stale],
    )? == 1;
    if claimed {
        execute(conn, BUMP_EVENT_POSTS, params![id])?;
    }
    Ok(claimed)
}

const BUMP_EVENT_POSTS: &str =
    "UPDATE slack_posts SET rev = rev + 1 WHERE kind = 'event' AND item = ? AND closed_at IS NULL";

fn slack_inbox_row(row: &Row<'_>) -> rusqlite::Result<SlackInboxRow> {
    Ok(SlackInboxRow {
        channel: row.get("channel")?,
        ts: row.get("ts")?,
        thread_ts: row.get("thread_ts")?,
        kind: row.get("kind")?,
        target: row.get("target")?,
        text: row.get("text")?,
        state: row.get("state")?,
        created_at: row.get("created_at")?,
    })
}

fn insert_slack_review_on(conn: &Connection, row: &SlackReview) -> Res<()> {
    execute(
        conn,
        "INSERT INTO slack_reviews (thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,executor,receipt) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            row.thread,
            row.channel,
            row.root_ts,
            row.request_ts,
            row.repo,
            row.number,
            row.head,
            row.reviewer,
            row.own,
            row.baseline_review,
            row.created_at,
            row.executor,
            row.receipt
        ],
    )?;
    // An anchor insertion is also a fresh assignment when that message was another review's
    // source or anchor (including a legacy watcher row sharing the same parent message).
    if !row.channel.is_empty() {
        execute(
            conn,
            "INSERT OR REPLACE INTO slack_review_sources(thread,channel,ts,reset_status)
             SELECT ?1, channel, ts, 1 FROM (
                 SELECT channel, ts FROM slack_review_sources WHERE thread <> ?1 AND channel = ?2 AND ts IN (?3, ?4)
                 UNION
                 SELECT channel, root_ts AS ts FROM slack_reviews WHERE thread <> ?1 AND channel = ?2 AND root_ts IN (?3, ?4)
                 UNION
                 SELECT channel, request_ts AS ts FROM slack_reviews WHERE thread <> ?1 AND channel = ?2 AND request_ts IN (?3, ?4)
             )",
            params![row.thread, row.channel, row.request_ts, row.root_ts],
        )?;
        execute(
            conn,
            "DELETE FROM slack_review_sources WHERE thread <> ?1 AND channel = ?2 AND ts IN (?3, ?4)
             AND thread IN (SELECT thread FROM slack_reviews WHERE lower(repo) = lower(?5) AND number = ?6)",
            params![row.thread, row.channel, row.request_ts, row.root_ts, row.repo, row.number],
        )?;
    }
    Ok(())
}

fn slack_review_row(row: &Row<'_>) -> rusqlite::Result<SlackReview> {
    Ok(SlackReview {
        thread: row.get("thread")?,
        channel: row.get("channel")?,
        root_ts: row.get("root_ts")?,
        request_ts: row.get("request_ts")?,
        repo: row.get("repo")?,
        number: row.get("number")?,
        head: row.get("head")?,
        reviewer: row.get("reviewer")?,
        own: row.get("own")?,
        baseline_review: row.get("baseline_review")?,
        executor: row.get("executor")?,
        receipt: row.get("receipt")?,
        created_at: row.get("created_at")?,
        verify_started_at: row.get("verify_started_at")?,
        result: row.get("result")?,
        reaction: row.get("reaction")?,
        reacted_at: row.get("reacted_at")?,
    })
}

fn question_row_total(row: &Row<'_>) -> rusqlite::Result<(QuestionRecord, i64)> {
    Ok((question_row(row)?, row.get("total")?))
}

fn proposal_row(row: &Row<'_>) -> rusqlite::Result<ProposalRecord> {
    let decided_at: Option<String> = row.get("decided_at")?;
    let decided_via: Option<String> = row.get("decided_via")?;
    let decision = match (decided_at, decided_via) {
        (Some(at), Some(via)) => Some(ProposalDecision {
            at,
            via,
            reason: row.get("reject_reason")?,
            note: row.get("note")?,
        }),
        _ => None,
    };
    Ok(ProposalRecord {
        id: row.get("id")?,
        agent: row.get("agent")?,
        project: row.get("project")?,
        tool: row.get("tool")?,
        args: json_column(row, "args")?,
        summary: row.get("summary")?,
        preconditions: json_column(row, "preconditions")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        expires_at: row.get("expires_at")?,
        decision,
        attempts: row.get("attempts")?,
        external_ref: row.get("external_ref")?,
        settled_at: row.get("settled_at")?,
        failure: row.get("failure")?,
        decider_at: row.get("decider_at")?,
        settled_via: row.get("settled_via")?,
    })
}

fn tick_row(row: &Row<'_>) -> rusqlite::Result<TickRecord> {
    Ok(TickRecord {
        tick: NewTick {
            id: row.get("id")?,
            agent: row.get("agent")?,
            trigger: row.get("trigger")?,
            slot: row.get("slot")?,
            admitted_at: row.get("admitted_at")?,
        },
        outcome: row.get("outcome")?,
        session_id: row.get("session_id")?,
        ended_at: row.get("ended_at")?,
    })
}

fn brief_row(row: &Row<'_>) -> rusqlite::Result<BriefRecord> {
    let synthesis: Option<String> = row.get("synthesis")?;
    let synthesis = match synthesis {
        None => None,
        Some(text) => Some(serde_json::from_str(&text).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
        })?),
    };
    Ok(BriefRecord {
        id: row.get("id")?,
        since: row.get("since")?,
        until: row.get("until")?,
        created_at: row.get("created_at")?,
        changes: json_column(row, "changes")?,
        synthesis,
        status: row.get("synthesis_status")?,
        note: row.get("note")?,
    })
}

fn outcome_row(row: &Row<'_>) -> rusqlite::Result<ProposalOutcome> {
    Ok(ProposalOutcome {
        id: row.get("id")?,
        tool: row.get("tool")?,
        summary: row.get("summary")?,
        status: row.get("status")?,
        at: row.get("at")?,
        reason: row.get("reject_reason")?,
        note: row.get("note")?,
        failure: row.get("failure")?,
    })
}

fn review_row(row: &Row<'_>) -> rusqlite::Result<ReviewRecord> {
    Ok(ReviewRecord {
        id: row.get("id")?,
        repo: row.get("repo")?,
        number: row.get("number")?,
        head: row.get("head")?,
        url: row.get("url")?,
        title: row.get("title")?,
        author: row.get("author")?,
        state: row.get("state")?,
        note: row.get("note")?,
        attempts: row.get("attempts")?,
        session_id: row.get("sessionId")?,
        report: row.get("report")?,
        verdict: row.get("verdict")?,
        seen_at: row.get("seenAt")?,
        started_at: row.get("startedAt")?,
        ended_at: row.get("endedAt")?,
    })
}

fn ticket_row(row: &Row<'_>) -> rusqlite::Result<TicketRecord> {
    Ok(TicketRecord {
        id: row.get("id")?,
        identifier: row.get("identifier")?,
        team: row.get("team")?,
        team_id: row.get("team_id")?,
        project: row.get("project")?,
        title: row.get("title")?,
        url: row.get("url")?,
        state: row.get("state")?,
        seen_updated_at: row.get("seen_updated_at")?,
        content_updated_at: row.get("content_updated_at")?,
        hash: row.get("hash")?,
        revision: row.get("revision")?,
        snapshot: row.get("snapshot")?,
        triage: row.get("triage")?,
        attempts: row.get("attempts")?,
        question: row.get("question")?,
        clarification: row.get("clarification")?,
        thread: row.get("thread")?,
        starting_at: row.get("starting_at")?,
        move_tried_at: row.get("move_tried_at")?,
        move_attempts: row.get("move_attempts")?,
        moved: row.get("moved")?,
        starts: row.get("starts")?,
        note: row.get("note")?,
        specialist: row.get("specialist")?,
        tick: row.get("tick")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// The `UPDATE tickets` of a patch, with `updated_at = at`; `guard` adds
/// `AND state = ? AND revision = ?`.
fn update_ticket(
    conn: &Connection,
    id: &str,
    guard: Option<(TicketState, i64)>,
    patch: &TicketPatch,
    at: &str,
) -> Res<usize> {
    let mut columns: Vec<&str> = Vec::new();
    let mut values: Vec<&dyn ToSql> = Vec::new();
    macro_rules! set {
        ($($field:ident),+) => {$(
            if let Some(value) = &patch.$field {
                columns.push(concat!(stringify!($field), " = ?"));
                values.push(value);
            }
        )+};
    }
    set!(
        identifier,
        team,
        team_id,
        project,
        title,
        url,
        state,
        seen_updated_at,
        content_updated_at,
        hash,
        revision,
        snapshot,
        triage,
        attempts,
        question,
        clarification,
        thread,
        starting_at,
        move_tried_at,
        move_attempts,
        moved,
        starts,
        note,
        specialist,
        tick
    );
    columns.push("updated_at = ?");
    values.push(&at);
    values.push(&id);
    let mut sql = format!("UPDATE tickets SET {} WHERE id = ?", columns.join(", "));
    if let Some((state, revision)) = &guard {
        sql.push_str(" AND state = ? AND revision = ?");
        values.push(state);
        values.push(revision);
    }
    execute(conn, &sql, values.as_slice())
}

fn execute(conn: &Connection, sql: &str, params: impl Params) -> Res<usize> {
    Ok(conn.prepare_cached(sql)?.execute(params)?)
}

fn query_all<T>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Res<Vec<T>> {
    let mut statement = conn.prepare_cached(sql)?;
    let rows = statement.query_map(params, map)?;
    Ok(rows.collect::<rusqlite::Result<Vec<T>>>()?)
}

fn query_one<T>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    map: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Res<Option<T>> {
    let mut statement = conn.prepare_cached(sql)?;
    Ok(statement.query_row(params, map).optional()?)
}

/// One column of the first row, `None` without a row.
fn query_value<T: FromSql>(conn: &Connection, sql: &str, params: impl Params) -> Res<Option<T>> {
    let mut statement = conn.prepare_cached(sql)?;
    Ok(statement.query_row(params, |row| row.get(0)).optional()?)
}

fn exists(conn: &Connection, sql: &str, params: impl Params) -> Res<bool> {
    let mut statement = conn.prepare_cached(sql)?;
    Ok(statement.exists(params)?)
}

/// `db.transaction(fn)` (`BEGIN`) or `.immediate()` (`BEGIN IMMEDIATE`).
fn transaction<T>(conn: &Connection, immediate: bool, body: impl FnOnce() -> Res<T>) -> Res<T> {
    conn.execute_batch(if immediate {
        "BEGIN IMMEDIATE"
    } else {
        "BEGIN"
    })?;
    let result = body();
    match result {
        Ok(value) => match conn.execute_batch("COMMIT") {
            Ok(()) => Ok(value),
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(error.into())
            }
        },
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn memory_entries(
    conn: &Connection,
    scope: MemoryScope,
    owner: &str,
    limit: i64,
) -> Res<Vec<MemoryEntry>> {
    query_all(
        conn,
        "SELECT id, text, created_at AS createdAt FROM memory WHERE scope = ? AND owner = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
        params![scope, owner, limit],
        |row| {
            Ok(MemoryEntry {
                id: row.get("id")?,
                text: row.get("text")?,
                created_at: row.get("createdAt")?,
            })
        },
    )
}

fn thread_by_id(conn: &Connection, id: &str) -> Res<ThreadRecord> {
    query_one(
        conn,
        "SELECT * FROM threads WHERE id = ?",
        params![id],
        thread_row,
    )?
    .ok_or_else(|| Failure::Message(format!("unknown thread {id}")))
}

/// How many pre-migration backups stay in `<data>/backups/`.
const MIGRATION_BACKUPS_KEPT: usize = 5;

/// Before an upgrade of an existing database, writes a durable, consistent
/// copy (`VACUUM INTO`, safe under WAL) to
/// `<dir>/backups/<file>.pre-<ms>-v<from>`, where `from` is the schema
/// version the copy itself holds. A newer copy replaces an older one of the
/// same `from`, so a restart loop after a failed migration cannot push the
/// first copy out; at most `MIGRATION_BACKUPS_KEPT` remain and the copy just
/// made is never evicted. A lock file, held by the caller until the
/// migration ends, serializes concurrent starts. A fresh,
/// current or newer database needs none. A failed copy or an unreadable
/// version refuses the migration: the file is then untouched.
fn back_up_before_migration(conn: &Connection, path: &Path) -> Res<Option<std::fs::File>> {
    conn.busy_timeout(Duration::from_millis(2000))?;
    let probe = |conn: &Connection| -> Res<i64> {
        Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
    };
    let upgrades = |version: i64| version > 0 && version < SCHEMA_VERSION;
    if !upgrades(probe(conn)?) {
        return Ok(None);
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(None);
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let name = name.to_string_lossy();
    let backups = dir.join("backups");
    let io = |error: std::io::Error| Failure::Message(format!("{}: {error}", backups.display()));
    std::fs::create_dir_all(&backups).map_err(io)?;
    std::fs::File::open(dir)
        .and_then(|parent| parent.sync_all())
        .map_err(io)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(backups.join(".lock"))
        .map_err(io)?;
    lock.lock().map_err(io)?;
    // Another start may have migrated while this one waited.
    if !upgrades(probe(conn)?) {
        return Ok(None);
    }
    let prefix = format!("{name}.pre-");
    let partial = backups.join(format!("{prefix}partial"));
    let _ = std::fs::remove_file(&partial);
    let copied = partial
        .to_str()
        .ok_or_else(|| Failure::Message("backup path is not UTF-8".to_string()))
        .and_then(|text| {
            conn.execute("VACUUM INTO ?", params![text])
                .map(|_| ())
                .map_err(Failure::Sql)
        })
        .and_then(|()| {
            // The snapshot's own version names the copy, whatever the probe saw.
            let copy = Connection::open_with_flags(&partial, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            probe(&copy)
        })
        .and_then(|held| {
            if held <= 0 {
                return Err(Failure::Message("the backup holds no schema".to_string()));
            }
            if !upgrades(held) {
                return Ok(None);
            }
            std::fs::File::open(&partial)
                .and_then(|file| file.sync_all())
                .map_err(io)?;
            let target = backups.join(format!("{prefix}{:013}-v{held}", now_ms()));
            std::fs::rename(&partial, &target).map_err(io)?;
            std::fs::File::open(&backups)
                .and_then(|dir| dir.sync_all())
                .map_err(io)?;
            Ok(Some((held, target)))
        });
    let (held, target) = match copied {
        Ok(Some(made)) => made,
        Ok(None) => {
            let _ = std::fs::remove_file(&partial);
            return Ok(Some(lock));
        }
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
    };
    // The copy is durable: pruning is best effort and never blocks the upgrade.
    let suffix = format!("-v{held}");
    let made = target
        .file_name()
        .map(|made| made.to_string_lossy().into_owned());
    let mut found: Vec<String> = std::fs::read_dir(&backups)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            entry.file_type().ok()?.is_file().then_some(())?;
            entry.file_name().into_string().ok()
        })
        .filter(|entry| Some(entry) != made.as_ref() && is_pre_migration_backup(entry, &prefix))
        .collect();
    found.sort();
    let (same, kept): (Vec<String>, Vec<String>) = found
        .into_iter()
        .partition(|entry| entry.ends_with(&suffix));
    for old in same {
        let _ = std::fs::remove_file(backups.join(old));
    }
    let stale = kept.len().saturating_sub(MIGRATION_BACKUPS_KEPT - 1);
    for old in &kept[..stale] {
        let _ = std::fs::remove_file(backups.join(old));
    }
    Ok(Some(lock))
}

/// `<prefix><13 digits>-v<n>`: the names this module wrote, nothing else.
fn is_pre_migration_backup(entry: &str, prefix: &str) -> bool {
    let Some(rest) = entry.strip_prefix(prefix).map(str::as_bytes) else {
        return false;
    };
    rest.len() > 15
        && rest[..13].iter().all(u8::is_ascii_digit)
        && rest[13..15] == *b"-v"
        && rest[15..].iter().all(u8::is_ascii_digit)
}

fn migrate(conn: &Connection) -> Res<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(Failure::Storage(StorageError::new(format!(
            "storage: fleet.sqlite has schema version {version}, newer than this daemon's {SCHEMA_VERSION}"
        ))));
    }
    conn.execute_batch("PRAGMA foreign_keys = OFF")?;
    for next in version..SCHEMA_VERSION {
        transaction(conn, true, || {
            let migration = usize::try_from(next)
                .ok()
                .and_then(|index| MIGRATIONS.get(index))
                .copied()
                .unwrap_or("");
            conn.execute_batch(migration)?;
            let mut check = conn.prepare("PRAGMA foreign_key_check")?;
            let broken = check.query_map([], |_| Ok(()))?.count();
            drop(check);
            if broken > 0 {
                return Err(Failure::Storage(StorageError::new(format!(
                    "storage: migration {} breaks {broken} foreign keys",
                    next + 1
                ))));
            }
            conn.execute_batch(&format!("PRAGMA user_version = {}", next + 1))?;
            Ok(())
        })?;
    }
    conn.execute_batch("PRAGMA foreign_keys = ON")?;
    Ok(())
}

fn configure(conn: &Connection) -> Res<()> {
    conn.execute_batch("PRAGMA busy_timeout = 2000")?;
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return Err(Failure::Storage(StorageError::new(format!(
            "storage: cannot enable WAL (got {mode})"
        ))));
    }
    conn.execute_batch("PRAGMA synchronous = FULL")?;
    migrate(conn)?;
    // Read indexes add no writer requirement. Older daemons can reopen the same database.
    conn.execute_batch("CREATE INDEX IF NOT EXISTS schedule_ticks_order ON ticks(agent, trigger, admitted_at);
        CREATE INDEX IF NOT EXISTS schedule_ended_ticks ON ticks(agent, trigger, ended_at) WHERE ended_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS schedule_open_ticks ON ticks(agent, trigger) WHERE outcome IS NULL;
        CREATE INDEX IF NOT EXISTS schedule_attempts ON sessions(chain, agent) WHERE kind='one-shot';
        CREATE INDEX IF NOT EXISTS schedule_reports ON owner_events(created_at)
            WHERE kind='report' AND subject GLOB 'pr-recap:*';")?;
    Ok(())
}

/// The open store. Methods take `&self`; `close` ends the connection and
/// later calls fail with a `StorageError`, as the TS object does.
pub struct Storage {
    health: RefCell<Option<crate::health::Recorder>>,
    conn: RefCell<Option<Connection>>,
    /// The agents the config marks as specialists, with the repos each
    /// lists. The daemon sets it once at start (a config change restarts
    /// it); until then no session is one.
    specialists: RefCell<BTreeMap<String, Vec<String>>>,
    /// The live automation rules that start a worker on a PR event. Set by
    /// the daemon at start: an event one of them covers goes to it, not to
    /// the repo's specialist.
    live_starts: RefCell<Vec<LiveStart>>,
    /// Per polled source (`github`, `linear`, `watcher`): when the daemon
    /// began expecting it and when it was last read (ms). Memory only: a
    /// restart starts the clocks again.
    reads: RefCell<BTreeMap<String, (i64, Option<i64>)>>,
    /// The fleet mode new sessions record; `None` is the base config. Set
    /// once by the daemon at start.
    mode: RefCell<Option<String>>,
    /// Why the daemon holds launches after a mode fallback at boot. Memory
    /// only: the owner's pause flag is untouched and a restart clears it.
    mode_hold: RefCell<Option<String>>,
}

impl fmt::Debug for Storage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Storage")
            .field("open", &self.conn.borrow().is_some())
            .finish()
    }
}

impl Storage {
    /// `openStorage(path)`: open or create the file, enable WAL, migrate.
    pub fn open(path: impl AsRef<Path>) -> Result<Storage, StorageError> {
        let conn = Connection::open(path.as_ref())
            .map_err(|error| Failure::Sql(error).into_error("open"))?;
        // The lock, if any, is held until the migration ends.
        let _upgrade_lock = back_up_before_migration(&conn, path.as_ref())
            .map_err(|failure| failure.into_error("open"))?;
        // On failure the connection drops (closes) here, like `db.close()`.
        configure(&conn).map_err(|failure| failure.into_error("open"))?;
        Ok(Storage {
            health: RefCell::default(),
            conn: RefCell::new(Some(conn)),
            specialists: RefCell::default(),
            live_starts: RefCell::default(),
            reads: RefCell::default(),
            mode: RefCell::default(),
            mode_hold: RefCell::default(),
        })
    }

    /// The mode new sessions record (`None` = base).
    pub fn set_mode(&self, mode: Option<&str>) {
        *self.mode.borrow_mut() = mode.map(str::to_string);
    }

    /// Holds every launch (`paused()` answers true) for `why`, or lifts it.
    pub fn set_mode_hold(&self, why: Option<&str>) {
        *self.mode_hold.borrow_mut() = why.map(str::to_string);
    }

    /// Why launches are held after a mode fallback, if they are.
    pub fn mode_hold(&self) -> Option<String> {
        self.mode_hold.borrow().clone()
    }

    /// `guarded(what, body)` over the live connection.
    fn with<T>(
        &self,
        what: &str,
        body: impl FnOnce(&Connection) -> Res<T>,
    ) -> Result<T, StorageError> {
        let guard = self.conn.borrow();
        let Some(conn) = guard.as_ref() else {
            return Err(
                Failure::Message("The database connection is not open".to_string())
                    .into_error(what),
            );
        };
        body(conn).map_err(|failure| failure.into_error(what))
    }

    /// Read retained records in [since, until), without advancing any daemon cursor.
    /// The returned reviews need an independent, read-only GitHub comparison.
    pub fn metrics(
        &self,
        since: &str,
        until: &str,
    ) -> Result<(Value, Vec<SlackReview>), StorageError> {
        self.flush_health()?;
        let health = self.health_metrics(since, until)?;
        self.with("read metrics", |conn| transaction(conn, false, || {
            let escalations = conn.query_row(
                "SELECT count(*), count(CASE WHEN status='answered' AND answered_at >= escalated_at AND answered_at < ?2 THEN 1 END),
                    avg(CASE WHEN status='answered' AND answered_at >= escalated_at AND answered_at < ?2
                        THEN round((julianday(answered_at)-julianday(escalated_at))*86400000) END),
                    count(CASE WHEN recommended IS NOT NULL OR recommended_text IS NOT NULL THEN 1 END),
                    count(CASE WHEN status='answered' AND answered_at >= escalated_at AND answered_at < ?2
                        AND (recommended IS NOT NULL OR recommended_text IS NOT NULL) THEN 1 END),
                    count(CASE WHEN status='answered' AND answered_at >= escalated_at AND answered_at < ?2
                        AND ((recommended IS NOT NULL AND answer_key=recommended)
                            OR (recommended_text IS NOT NULL AND answer_text=recommended_text)) THEN 1 END)
                 FROM questions WHERE escalated_at >= ?1 AND escalated_at < ?2",
                params![since, until], |row| Ok((row.get::<_,i64>(0)?, row.get::<_,i64>(1)?,
                    row.get::<_,Option<f64>>(2)?, row.get::<_,i64>(3)?, row.get::<_,i64>(4)?, row.get::<_,i64>(5)?)))?;
            let ratio = |n: i64, d: i64| if d == 0 { None } else { Some(n as f64 / d as f64) };
            let notifications = conn.query_row(
                "SELECT count(*), count(CASE WHEN acted_at >= created_at AND acted_at < ?2 THEN 1 END)
                 FROM owner_events WHERE created_at >= ?1 AND created_at < ?2", params![since,until],
                |r| Ok((r.get::<_,i64>(0)?, r.get::<_,i64>(1)?)))?;
            let count = |sql: &str| -> Res<i64> { Ok(conn.query_row(sql, params![since,until], |r| r.get(0))?) };
            let immediate = count("SELECT count(*) FROM slack_posts WHERE posted_at >= ?1 AND posted_at < ?2")?;
            let digest = conn.query_row(
                "SELECT count(DISTINCT posted_at),count(*) FROM slack_digest WHERE posted_at >= ?1 AND posted_at < ?2",
                params![since,until], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?)))?;
            let pending = count("SELECT count(*) FROM slack_digest WHERE captured_at >= ?1 AND captured_at < ?2 AND (posted_at IS NULL OR posted_at >= ?2)")?;
            let reviews = query_all(conn,
                "SELECT * FROM slack_reviews WHERE created_at >= ?1 AND created_at < ?2 ORDER BY created_at,thread",
                params![since,until], slack_review_row)?;
            let mut by_verdict = BTreeMap::<String,i64>::new();
            let mut checks = Vec::new();
            let mut delays = Vec::new();
            for review in &reviews {
                let result = review.result.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok());
                let settled = review.reacted_at.as_deref().filter(|at| *at >= review.created_at.as_str() && *at < until);
                let verdict = if settled.is_none() { "pending" } else {
                    result.as_ref().and_then(|r| r["verdict"].as_str())
                        .filter(|v| matches!(*v, "approved" | "changes-requested" | "commented" | "inconclusive" | "failed"))
                        .unwrap_or("unknown")
                };
                *by_verdict.entry(verdict.into()).or_default() += 1;
                if !matches!(verdict, "pending" | "unknown") {
                    if let Some(delay) = settled.and_then(parse_ms).zip(parse_ms(&review.created_at)) {
                        delays.push((delay.0-delay.1) as f64);
                    }
                    // A dry run publishes nothing: no link, nothing to compare.
                    let linked = result.as_ref().is_some_and(|r| r["review_url"].is_string());
                    if !review.own && linked && matches!(verdict,"approved" | "changes-requested" | "commented") {
                        checks.push(review.clone());
                    }
                }
            }
            let grouped = |sql: &str| -> Res<BTreeMap<String,i64>> {
                let mut stmt = conn.prepare(sql)?;
                let rows = stmt.query_map(params![since,until], |r| Ok((r.get(0)?,r.get(1)?)))?;
                Ok(rows.collect::<Result<_,_>>()?)
            };
            let failures = grouped("SELECT substr(coalesce(error,'unknown'),1,80),count(*) FROM threads WHERE state='failed' AND updated_at >= ?1 AND updated_at < ?2 GROUP BY 1")?;
            let starts = grouped("SELECT substr(created_at,1,10),count(*) FROM threads WHERE created_at >= ?1 AND created_at < ?2 GROUP BY substr(created_at,1,10)")?;
            let autofix = conn.query_row(
                "SELECT count(*),coalesce(sum(passes),0),coalesce(sum(findings),0),count(CASE WHEN state='exhausted' THEN 1 END)
                 FROM pr_autofix WHERE updated_at >= ?1 AND updated_at < ?2", params![since,until],
                |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?)))?;
            let steers = count("SELECT count(*) FROM source_events WHERE source='owner' AND decision='owner steer' AND created_at >= ?1 AND created_at < ?2")?;
            let relayed = count("SELECT count(*) FROM source_events WHERE source='owner' AND decision IN ('chief steer from the owner''s Slack DM','chief steer from the owner''s Slack message') AND created_at >= ?1 AND created_at < ?2")?;
            let metrics = serde_json::json!({
                "since":since,"until":until,
                "escalations":{"total":escalations.0,"answered":escalations.1,"meanAnswerDelayMs":escalations.2},
                "recommendations":{"withRecommendation":escalations.3,"share":ratio(escalations.3,escalations.0),
                    "answeredWithRecommendation":escalations.4,"followed":escalations.5,"followedShare":ratio(escalations.5,escalations.4)},
                "notifications":{"total":notifications.0,"acted":notifications.1,"actedShare":ratio(notifications.1,notifications.0)},
                "slackPosts":{"immediate":immediate,"digestPosts":digest.0,"digestItems":digest.1,"pendingDigestItems":pending},
                "reviewRequests":{"total":reviews.len(),"byVerdict":by_verdict,
                    "meanTimeToVerdictMs":if delays.is_empty(){None}else{Some(delays.iter().sum::<f64>() / delays.len() as f64)}},
                "githubVerdicts":{"matched":0,"mismatched":0,"unavailable":checks.len(),"notApplicable":reviews.len()-checks.len()},
                "failedThreads":{"total":failures.values().sum::<i64>(),"byCause":failures},
                "autofix":{"prs":autofix.0,"passes":autofix.1,"leftovers":autofix.2,"exhausted":autofix.3},
                "ownerInteractions":{"steers":steers,"relayedSteers":relayed,"panePrompts":null,
                    "note":"pane prompts unavailable: the daemon does not record owner input; use prompt history for AC-17 (A4)"},
                "threadStarts":{"total":starts.values().sum::<i64>(),"byDay":starts},
                "health":health
            });
            Ok((metrics,checks))
        }))
    }

    pub fn set_health_recorder(
        &self,
        recorder: crate::health::Recorder,
    ) -> Result<(), StorageError> {
        let keys = self.with("read health keys", |conn| {
            query_all(conn, "SELECT DISTINCT key FROM health_buckets WHERE hour + 3600000 > ? ORDER BY key LIMIT 292", params![now_ms() - 30 * 24 * crate::health::HOUR_MS], |row| row.get::<_,String>(0))
        })?;
        recorder.retain_keys(&keys);
        *self.health.borrow_mut() = Some(recorder);
        Ok(())
    }

    pub fn health_recorder(&self) -> Option<crate::health::Recorder> {
        self.health.borrow().clone()
    }

    pub fn flush_health(&self) -> Result<(), StorageError> {
        if let Some(recorder) = self.health.borrow().as_ref() {
            recorder.flush(self)?;
        }
        Ok(())
    }

    pub fn close(&self) -> Result<(), StorageError> {
        self.flush_health()?;
        let taken = self.conn.borrow_mut().take();
        match taken {
            None => Ok(()),
            Some(conn) => conn
                .close()
                .map_err(|(_, error)| Failure::Sql(error).into_error("close")),
        }
    }

    /// A consistent copy of the database through SQLite's online backup API,
    /// safe while the daemon writes. No TS counterpart (plan AC-10).
    pub fn backup_to(&self, path: impl AsRef<Path>) -> Result<(), StorageError> {
        self.with("back up", |conn| {
            let mut target = Connection::open(path.as_ref())?;
            let backup = Backup::new(conn, &mut target)?;
            backup.run_to_completion(64, Duration::from_millis(20), None)?;
            Ok(())
        })
    }

    pub fn settings(&self) -> Result<StorageSettings, StorageError> {
        self.with("read settings", |conn| {
            Ok(StorageSettings {
                journal_mode: conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?,
                synchronous: conn.query_row("PRAGMA synchronous", [], |row| row.get(0))?,
                foreign_keys: conn
                    .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))?
                    == 1,
                schema_version: conn.query_row("PRAGMA user_version", [], |row| row.get(0))?,
            })
        })
    }

    /// `beginRun`: closes every open run as crashed, starts a new one.
    pub fn begin_run(&self, pid: i64) -> Result<(RunRecord, Option<RunRecord>), StorageError> {
        self.with("begin run", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "UPDATE daemon_runs SET ended_at = ?, clean = 0, reason = 'crashed' WHERE ended_at IS NULL",
                    params![now()],
                )?;
                execute(
                    conn,
                    "INSERT INTO daemon_runs (pid, started_at) VALUES (?, ?)",
                    params![pid, now()],
                )?;
                let id = conn.last_insert_rowid();
                let run = Self::select_run(conn, id)?
                    .ok_or_else(|| Failure::Storage(StorageError::new("storage: run row vanished")))?;
                Ok((run, Self::select_previous(conn, id)?))
            })
        })
    }

    fn select_run(conn: &Connection, id: i64) -> Res<Option<RunRecord>> {
        query_one(
            conn,
            "SELECT * FROM daemon_runs WHERE id = ?",
            params![id],
            run_row,
        )
    }

    fn select_previous(conn: &Connection, id: i64) -> Res<Option<RunRecord>> {
        query_one(
            conn,
            "SELECT * FROM daemon_runs WHERE id < ? ORDER BY id DESC LIMIT 1",
            params![id],
            run_row,
        )
    }

    pub fn run(&self, id: i64) -> Result<Option<RunRecord>, StorageError> {
        self.with("read run", |conn| Self::select_run(conn, id))
    }

    pub fn previous_run(&self, id: i64) -> Result<Option<RunRecord>, StorageError> {
        self.with("read previous run", |conn| Self::select_previous(conn, id))
    }

    pub fn end_run(&self, id: i64, reason: RunEnd) -> Result<(), StorageError> {
        self.with("end run", |conn| {
            execute(
                conn,
                "UPDATE daemon_runs SET ended_at = ?, clean = ?, reason = ? WHERE id = ?",
                params![now(), i64::from(reason == RunEnd::Clean), reason, id],
            )?;
            Ok(())
        })
    }

    /// Records the ask a one-shot session answers.
    pub fn set_session_ask(&self, id: &str, ask: &str) -> Result<(), StorageError> {
        self.with("record the session ask", |conn| {
            execute(
                conn,
                "UPDATE sessions SET ask_id = ? WHERE id = ?",
                params![ask, id],
            )?;
            Ok(())
        })
    }

    /// `beginSession(id, runId, harness, pane?, agent?, chain?, stack?)`.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_session(
        &self,
        id: &str,
        run_id: i64,
        harness: &str,
        pane: Option<&PaneFields>,
        agent: Option<&str>,
        chain: Option<&str>,
        stack: Option<&[String]>,
    ) -> Result<(), StorageError> {
        self.begin_labeled_session(
            id,
            run_id,
            harness,
            pane,
            agent,
            chain,
            stack,
            &SessionLabel::default(),
        )
    }

    /// `begin_session` with the profile and stage stored on the new row.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_labeled_session(
        &self,
        id: &str,
        run_id: i64,
        harness: &str,
        pane: Option<&PaneFields>,
        agent: Option<&str>,
        chain: Option<&str>,
        stack: Option<&[String]>,
        label: &SessionLabel,
    ) -> Result<(), StorageError> {
        self.with("begin session", |conn| {
            let default_stack: Vec<String> = match agent {
                Some(name) if !name.is_empty() => vec![name.to_string()],
                _ => Vec::new(),
            };
            let stack = json_text(stack.unwrap_or(&default_stack))?;
            transaction(conn, false, || {
            execute(
                conn,
                "INSERT INTO sessions (id, run_id, kind, harness, agent, chain, stack, agent_name, cwd, thread, started_at, profile, stage, mode, follow_up, launch) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    run_id,
                    if pane.is_some() {
                        SessionKind::Pane
                    } else {
                        SessionKind::OneShot
                    },
                    harness,
                    agent,
                    chain.unwrap_or(id),
                    stack,
                    pane.map(|fields| fields.agent_name.as_str()),
                    pane.map(|fields| fields.cwd.as_str()),
                    pane.and_then(|fields| fields.thread.as_deref()),
                    now(),
                    label.profile.as_deref(),
                    label.stage,
                    self.mode.borrow().as_deref(),
                    label.follow_up,
                    label.launch.as_deref(),
                ],
            )?;
            let mut text = format!("started {harness}");
            if let Some(stage) = label.stage {
                text.push(' ');
                text.push_str(stage.as_str());
            }
            journal::journal_in(
                conn,
                "session",
                pane.and_then(|fields| fields.thread.as_deref()),
                id,
                &text,
            )
            })
        })
    }

    pub fn set_session_args(&self, id: &str, args: &[String]) -> Result<(), StorageError> {
        self.with("record session args", |conn| {
            execute(
                conn,
                "UPDATE sessions SET args = ? WHERE id = ?",
                params![json_text(args)?, id],
            )?;
            Ok(())
        })
    }

    /// Remembers that a session was asked for its handoff note.
    pub fn set_handoff_ask(
        &self,
        id: &str,
        asked_at: &str,
        tokens: u64,
    ) -> Result<(), StorageError> {
        self.with("record handoff ask", |conn| {
            execute(
                conn,
                "UPDATE sessions SET handoff_asked_at = ?, handoff_tokens = ? WHERE id = ?",
                params![asked_at, i64::try_from(tokens).unwrap_or(i64::MAX), id],
            )?;
            Ok(())
        })
    }

    pub fn clear_handoff_ask(&self, id: &str) -> Result<(), StorageError> {
        self.with("clear handoff ask", |conn| {
            execute(
                conn,
                "UPDATE sessions SET handoff_asked_at = NULL, handoff_tokens = NULL WHERE id = ? AND handoff_asked_at IS NOT NULL",
                params![id],
            )?;
            Ok(())
        })
    }

    /// The open sessions with a handoff note asked: `(thread, session, asked_at, tokens)`.
    pub fn handoff_asks(&self) -> Result<Vec<HandoffAsk>, StorageError> {
        self.with("read handoff asks", |conn| {
            query_all(
                conn,
                "SELECT thread, id, handoff_asked_at, COALESCE(handoff_tokens, 0) FROM sessions WHERE ended_at IS NULL AND thread IS NOT NULL AND handoff_asked_at IS NOT NULL ORDER BY started_at, rowid",
                [],
                |row| {
                    Ok(HandoffAsk {
                        thread: row.get(0)?,
                        session: row.get(1)?,
                        asked_at: row.get(2)?,
                        tokens: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                    })
                },
            )
        })
    }

    pub fn session_args(&self, id: &str) -> Result<Option<Vec<String>>, StorageError> {
        self.with("read session args", |conn| {
            let text: Option<Option<String>> =
                query_value(conn, "SELECT args FROM sessions WHERE id = ?", params![id])?;
            Ok(text
                .flatten()
                .and_then(|text| serde_json::from_str(&text).ok()))
        })
    }

    pub fn set_session_pane(
        &self,
        id: &str,
        workspace_id: &str,
        pane_id: &str,
        runtime: &str,
    ) -> Result<(), StorageError> {
        self.with("record session pane", |conn| {
            execute(
                conn,
                "UPDATE sessions SET workspace_id = ?, pane_id = ?, runtime = ? WHERE id = ?",
                params![workspace_id, pane_id, runtime, id],
            )?;
            Ok(())
        })
    }

    pub(crate) fn claim_session_runtime(
        &self,
        id: &str,
        workspace_id: &str,
        pane_id: &str,
        runtime: &str,
    ) -> Result<bool, StorageError> {
        self.with("record the proven session runtime", |conn| {
            Ok(execute(
                conn,
                "UPDATE sessions SET runtime = ?1
                 WHERE id = ?2 AND workspace_id = ?3 AND pane_id = ?4
                   AND runtime IS NULL AND ended_at IS NULL
                   AND (agent IS NULL OR thread IS NOT NULL OR NOT EXISTS (
                       SELECT 1 FROM sessions AS active
                       WHERE active.agent = sessions.agent AND active.kind = 'pane'
                         AND active.thread IS NULL AND active.runtime = ?1
                         AND active.ended_at IS NULL
                   ))",
                params![runtime, id, workspace_id, pane_id],
            )? == 1)
        })
    }

    pub fn set_session_process(
        &self,
        id: &str,
        pid: i64,
        started_at_ms: Option<f64>,
    ) -> Result<(), StorageError> {
        self.with("record session process", |conn| {
            execute(
                conn,
                "UPDATE sessions SET pid = ?, pid_started_at_ms = ? WHERE id = ?",
                params![pid, started_at_ms, id],
            )?;
            Ok(())
        })
    }

    pub fn end_session(&self, id: &str, end: &SessionEnd) -> Result<(), StorageError> {
        self.with("end session", |conn| {
            transaction(conn, true, || {
                let open: Option<Option<String>> = query_one(
                    conn,
                    "SELECT thread FROM sessions WHERE id = ? AND ended_at IS NULL",
                    params![id],
                    |row| row.get(0),
                )?;
                execute(
                    conn,
                    "UPDATE sessions SET ended_at = ?, outcome = ?, exit_code = ?, input_tokens = ?, cached_input_tokens = ?, output_tokens = ? WHERE id = ?",
                    params![
                        now(),
                        end.outcome,
                        end.exit_code,
                        end.tokens.map(|tokens| tokens.input_tokens),
                        end.tokens.map(|tokens| tokens.cached_input_tokens),
                        end.tokens.map(|tokens| tokens.output_tokens),
                        id,
                    ],
                )?;
                if let Some(thread) = open {
                    let mut text = format!("ended {}", end.outcome.as_str());
                    if let Some(tokens) = end.tokens {
                        let thousands = (i128::from(tokens.input_tokens) + i128::from(tokens.output_tokens) + 500) / 1000;
                        text.push_str(&format!(" {thousands}k tokens"));
                    }
                    journal::journal_in(conn, "session", thread.as_deref(), id, &text)?;
                }
                Ok(())
            })
        })
    }

    pub fn session(&self, id: &str) -> Result<Option<SessionRecord>, StorageError> {
        self.with("read session", |conn| {
            query_one(
                conn,
                "SELECT * FROM sessions WHERE id = ?",
                params![id],
                session_row,
            )
        })
    }

    pub fn open_sessions(&self) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read open sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE ended_at IS NULL ORDER BY started_at, rowid",
                [],
                session_row,
            )
        })
    }

    /// Workspace cleanup requires a session attributed to the active runtime.
    pub fn last_session_in_workspace(
        &self,
        workspace_id: &str,
        runtime: &str,
    ) -> Result<Option<SessionRecord>, StorageError> {
        self.with("read the last session in a workspace", |conn| {
            query_one(
                conn,
                "SELECT * FROM sessions WHERE workspace_id = ? AND runtime = ? ORDER BY started_at DESC, rowid DESC LIMIT 1",
                params![workspace_id, runtime],
                session_row,
            )
        })
    }

    pub fn paused(&self) -> Result<bool, StorageError> {
        if self.mode_hold.borrow().is_some() {
            return Ok(true);
        }
        self.with("read paused", |conn| {
            let paused: Option<i64> =
                query_value(conn, "SELECT paused FROM fleet_state WHERE id = 1", [])?;
            Ok(paused == Some(1))
        })
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), StorageError> {
        self.with("set paused", |conn| {
            execute(
                conn,
                "UPDATE fleet_state SET paused = ?, changed_at = ? WHERE id = 1",
                params![i64::from(paused), now()],
            )?;
            Ok(())
        })
    }

    /// `recordAsk`: the record and whether this call created it. An id
    /// already recorded, or recorded with `:<n>` appended, returns its latest
    /// ask until that ask's deadline, answered or not, unless a conversation
    /// (a pane, a Slack thread) repeats an answered one; otherwise the new ask
    /// takes the id with one past the latest's `n` appended (the bare id
    /// counts as 1), so a pruned older ask frees no id still in use.
    pub fn record_ask(&self, ask: &NewAsk) -> Result<(AskRecord, bool), StorageError> {
        self.with("record ask", |conn| {
            let last = query_one(
                conn,
                "SELECT * FROM asks WHERE id = ?1 OR substr(id, 1, length(?1) + 1) = ?1 || ':' ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![ask.id],
                ask_row,
            )?;
            let id = match last {
                // Before its deadline, the last ask dedupes, so a replayed
                // tick, callee or decider reads its answer. A conversation (a
                // pane, a Slack thread) asks an answered request again.
                Some(last)
                    if last.deadline_at > ask.created_at
                        && !(last.status == AskStatus::Answered
                            && Self::converses(conn, &ask.session_id)?) =>
                {
                    return Ok((last, false));
                }
                Some(last) => {
                    let rank = last
                        .id
                        .strip_prefix(&ask.id)
                        .and_then(|rest| rest.strip_prefix(':'))
                        .and_then(|n| n.parse::<u64>().ok())
                        .unwrap_or(1);
                    format!("{}:{}", ask.id, rank + 1)
                }
                None => ask.id.clone(),
            };
            execute(
                conn,
                "INSERT INTO asks (id, from_agent, to_agent, chain, stack, request, session_id, status, created_at, deadline_at) VALUES (?, ?, ?, ?, ?, ?, ?, 'open', ?, ?)",
                params![
                    id,
                    ask.from,
                    ask.to,
                    ask.chain,
                    json_text(&ask.stack)?,
                    ask.request,
                    ask.session_id,
                    ask.created_at,
                    ask.deadline_at,
                ],
            )?;
            let row = Self::select_ask(conn, &id)?
                .ok_or_else(|| Failure::Storage(StorageError::new("storage: ask row vanished")))?;
            Ok((row, true))
        })
    }

    /// Whether a session holds a conversation, whose repeated request is a
    /// new question: a pane, or a one-shot of a Slack thread itself. An agent
    /// asked from that thread answers one ask, so its replay dedupes.
    fn converses(conn: &Connection, session: &str) -> Res<bool> {
        let found: Option<bool> = query_one(
            conn,
            "SELECT kind = 'pane' OR (ask_id IS NULL AND coalesce(chain, '') LIKE 'slack:%') FROM sessions WHERE id = ?",
            params![session],
            |row| row.get(0),
        )?;
        Ok(found.unwrap_or(false))
    }

    fn select_ask(conn: &Connection, id: &str) -> Res<Option<AskRecord>> {
        query_one(
            conn,
            "SELECT * FROM asks WHERE id = ?",
            params![id],
            ask_row,
        )
    }

    pub fn ask(&self, id: &str) -> Result<Option<AskRecord>, StorageError> {
        self.with("read ask", |conn| Self::select_ask(conn, id))
    }

    pub fn expire_asks(&self, at: &str) -> Result<(), StorageError> {
        self.with("expire asks", |conn| {
            execute(
                conn,
                "UPDATE asks SET status = 'expired' WHERE status = 'open' AND deadline_at <= ?",
                params![at],
            )?;
            Ok(())
        })
    }

    pub fn answer_ask(
        &self,
        id: &str,
        answer: &str,
        session_id: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("answer ask", |conn| {
            Ok(execute(
                conn,
                "UPDATE asks SET answer = ?, answered_at = ?, answer_session_id = ?, status = CASE status WHEN 'open' THEN 'answered' ELSE status END WHERE id = ? AND answer IS NULL",
                params![answer, at, session_id, id],
            )? == 1)
        })
    }

    /// The oldest open, unexpired ask `from` waits on; a relayed steer
    /// (`event:` chain) expects no answer and never counts.
    pub fn awaited_ask(&self, from: &str, now: &str) -> Result<Option<String>, StorageError> {
        self.with("read awaited ask", |conn| {
            query_one(
                conn,
                "SELECT id FROM asks WHERE status = 'open' AND from_agent = ? AND deadline_at > ? AND chain NOT LIKE 'event:%' ORDER BY created_at, rowid LIMIT 1",
                params![from, now],
                |row| row.get(0),
            )
        })
    }

    pub fn open_asks(
        &self,
        agents: Option<&[String]>,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read open asks", |conn| match agents {
            None => query_all(
                conn,
                "SELECT * FROM asks WHERE status = 'open' ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![limit],
                ask_row,
            ),
            Some(agents) => {
                let list = json_text(agents)?;
                query_all(
                    conn,
                    "SELECT * FROM asks WHERE status = 'open' AND (from_agent IN (SELECT value FROM json_each(?)) OR to_agent IN (SELECT value FROM json_each(?))) ORDER BY created_at DESC, rowid DESC LIMIT ?",
                    params![list, list, limit],
                    ask_row,
                )
            }
        })
    }

    pub fn deliverable_asks(&self, at: &str) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read deliverable asks", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE status = 'open' AND deadline_at > ? AND to_agent NOT LIKE 'thread:%' ORDER BY created_at, rowid",
                params![at],
                ask_row,
            )
        })
    }

    pub fn thread_asks(&self, at: &str) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read thread asks", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE status = 'open' AND deadline_at > ? AND to_agent LIKE 'thread:%' AND typed_at IS NULL ORDER BY created_at, rowid",
                params![at],
                ask_row,
            )
        })
    }

    pub fn mark_ask_typed(&self, id: &str, at: &str) -> Result<(), StorageError> {
        self.with("mark ask typed", |conn| {
            execute(
                conn,
                "UPDATE asks SET typed_at = ? WHERE id = ? AND typed_at IS NULL",
                params![at, id],
            )?;
            Ok(())
        })
    }

    pub fn asks_from(&self, agent: &str, limit: i64) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read asks from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, limit],
                ask_row,
            )
        })
    }

    pub fn recent_asks_from(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read recent asks from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ?1 \
                 AND (status = 'open' \
                      OR (status = 'answered' AND answered_at > ?2) \
                      OR (status = 'expired' AND COALESCE(answered_at, deadline_at) > ?2)) \
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, \
                          CASE WHEN status = 'open' THEN created_at \
                               ELSE COALESCE(answered_at, deadline_at, created_at) END DESC, \
                          rowid DESC \
                 LIMIT ?3",
                params![agent, since, limit],
                ask_row,
            )
        })
    }

    pub fn asks_from_thread(
        &self,
        thread: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read asks from thread", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ? AND (status = 'open' OR (status = 'answered' AND answered_at > ?)) ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![format!("{THREAD_ASK}{thread}"), since, limit],
                ask_row,
            )
        })
    }

    /// Thread-scoped `self.asks` reader: open asks always sort ahead of
    /// recently answered or recently expired ones (including late answers
    /// recorded on expired asks within the recency window) so the 20-item cap
    /// never evicts an open ask.
    pub fn recent_asks_from_thread(
        &self,
        thread: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read recent asks from thread", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ?1 \
                 AND (status = 'open' \
                      OR (status = 'answered' AND answered_at > ?2) \
                      OR (status = 'expired' AND COALESCE(answered_at, deadline_at) > ?2)) \
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, \
                          CASE WHEN status = 'open' THEN created_at \
                               ELSE COALESCE(answered_at, deadline_at, created_at) END DESC, \
                          rowid DESC \
                 LIMIT ?3",
                params![format!("{THREAD_ASK}{thread}"), since, limit],
                ask_row,
            )
        })
    }

    /// The oldest open ask `thread` sent to an agent, not to a thread.
    pub fn open_agent_ask_from_thread(
        &self,
        thread: &str,
    ) -> Result<Option<AskRecord>, StorageError> {
        self.with("read open agent ask from thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM asks WHERE from_agent = ? AND to_agent NOT LIKE 'thread:%' AND status = 'open' ORDER BY created_at, rowid LIMIT 1",
                params![format!("{THREAD_ASK}{thread}")],
                ask_row,
            )
        })
    }

    /// How many asks `thread` sent to agents, not to threads, after `since`.
    pub fn agent_asks_from_thread_since(
        &self,
        thread: &str,
        since: &str,
    ) -> Result<i64, StorageError> {
        self.with("count agent asks from thread", |conn| {
            Ok(query_value::<i64>(
                conn,
                "SELECT COUNT(*) FROM asks WHERE from_agent = ? AND to_agent NOT LIKE 'thread:%' AND created_at > ?",
                params![format!("{THREAD_ASK}{thread}"), since],
            )?
            .unwrap_or(0))
        })
    }

    /// `recordQuestion`: the record and whether this call created it.
    pub fn record_question(
        &self,
        question: &NewQuestion,
    ) -> Result<(QuestionRecord, bool), StorageError> {
        self.with("record question", |conn| {
            transaction(conn, false, || record_question_in(conn, question))
        })
    }

    /// `askQuestion`: a thread session's question, recorded with what it
    /// changes in one transaction: handed to the coordinator when asked so,
    /// and, once created, the open questions earlier sessions of its thread
    /// left on its chain withdrawn; an open question asked again moves to
    /// the asking session.
    pub fn ask_question(
        &self,
        question: &NewQuestion,
        coordinator: bool,
        plan: bool,
    ) -> Result<(QuestionRecord, bool), StorageError> {
        self.with("ask question", |conn| {
            transaction(conn, false, || {
                let (mut record, created) = record_question_in(conn, question)?;
                if created && plan {
                    execute(
                        conn,
                        "UPDATE questions SET plan = 1 WHERE id = ?",
                        params![record.id],
                    )?;
                }
                let reopened = !created
                    && record.status == QuestionStatus::Withdrawn
                    && execute(
                        conn,
                        "UPDATE questions SET status = 'open', session_id = ?, coordinator = ?, answer_key = NULL, answer_text = NULL, answered_at = NULL, delivered_at = NULL, escalated_at = NULL, reminded_at = NULL, escalation = NULL, recommended = NULL, recommended_text = NULL, answered_by = NULL, decider_at = NULL, tick = NULL, opened = opened + 1 WHERE id = ? AND status = 'withdrawn'",
                        params![question.session_id, coordinator, record.id],
                    )? == 1;
                if !created && !reopened {
                    execute(
                        conn,
                        "UPDATE questions SET session_id = ? WHERE id = ? AND status = 'open'",
                        params![question.session_id, record.id],
                    )?;
                    return Ok((record, false));
                }
                if reopened {
                    record.status = QuestionStatus::Open;
                    record.answer = None;
                    record.coordinator = coordinator;
                    record.escalated_at = None;
                    record.escalation = None;
                    record.recommended = None;
                    record.recommended_text = None;
                    record.answered_by = None;
                    record.decider_at = None;
                    record.opened += 1;
                    journal::journal_in(
                        conn,
                        "question",
                        match &question.from {
                            QuestionFrom::Thread(thread) => Some(thread.as_str()),
                            QuestionFrom::Agent(_) => None,
                        },
                        &record.id,
                        &format!("asked again {} ({})", question.chain, record.opened),
                    )?;
                    // The reopened question is notified again.
                    execute(
                        conn,
                        "DELETE FROM interruptions WHERE key = ?",
                        params![format!("question:{}", record.id)],
                    )?;
                }
                if coordinator {
                    execute(
                        conn,
                        "UPDATE questions SET coordinator = 1 WHERE id = ?",
                        params![record.id],
                    )?;
                }
                record.coordinator = coordinator;
                if let QuestionFrom::Thread(thread) = &question.from {
                    execute(
                        conn,
                        "UPDATE questions SET status = 'withdrawn' WHERE from_thread = ? AND chain = ? AND status = 'open' AND session_id IS NOT ?",
                        params![thread, question.chain, question.session_id],
                    )?;
                }
                if reopened {
                    return Ok((record, false));
                }
                Ok((record, true))
            })
        })
    }

    pub fn question(&self, id: &str) -> Result<Option<QuestionRecord>, StorageError> {
        self.with("read question", |conn| {
            query_one(
                conn,
                "SELECT * FROM questions WHERE id = ?",
                params![id],
                question_row,
            )
        })
    }

    pub(crate) fn linear_question_approved(
        &self,
        project: &str,
        chain: &str,
        digest: &str,
    ) -> Result<bool, StorageError> {
        self.with("read Linear approval", |conn| {
            Ok(query_value::<i64>(conn,
                "SELECT 1 FROM questions WHERE from_agent IS NOT NULL AND project = ? AND chain = ? AND digest = ? AND session_id IS NULL AND status = 'answered' AND answer_key = 'go' AND answered_by = 'owner'",
                params![project, chain, digest],
            )?.is_some())
        })
    }

    pub fn question_chain(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("read question chain", |conn| {
            query_value(
                conn,
                "SELECT chain FROM questions WHERE id = ?",
                params![id],
            )
        })
    }

    pub fn answer_question(&self, id: &str, answer: &QuestionAnswer) -> Result<bool, StorageError> {
        self.with("answer question", |conn| answer_in(conn, id, answer, None))
    }

    pub fn answer_question_by(
        &self,
        id: &str,
        answer: &QuestionAnswer,
        by: &str,
    ) -> Result<bool, StorageError> {
        self.with("answer question", |conn| {
            answer_in(conn, id, answer, Some(by))
        })
    }

    pub fn withdraw_question(&self, id: &str) -> Result<bool, StorageError> {
        self.with("withdraw question", |conn| {
            Ok(execute(
                conn,
                "UPDATE questions SET status = 'withdrawn' WHERE id = ? AND status = 'open'",
                params![id],
            )? == 1)
        })
    }

    pub fn plan_answered(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read plan answered", |conn| {
            exists(
                conn,
                "SELECT 1 FROM questions WHERE from_thread = ? AND plan = 1 AND status = 'answered' AND answered_by = 'owner'",
                params![thread],
            )
        })
    }

    pub fn is_plan_question(&self, id: &str) -> Result<bool, StorageError> {
        self.with("read plan question", |conn| {
            Ok(
                query_value::<i64>(conn, "SELECT plan FROM questions WHERE id = ?", params![id])?
                    .is_some_and(|plan| plan != 0),
            )
        })
    }

    /// Hands an open question to the owner with its rephrasing and the
    /// recommended option key; whether it changed.
    pub fn escalate_question(
        &self,
        id: &str,
        text: &str,
        recommended: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.escalate_question_with_recommendation(id, text, recommended, None, at)
    }

    /// Hands a question to the owner with an option key or a free-text recommendation.
    pub fn escalate_question_with_recommendation(
        &self,
        id: &str,
        text: &str,
        recommended: Option<&str>,
        recommended_text: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("escalate question", |conn| {
            escalate_in(conn, id, text, recommended, recommended_text, at)
        })
    }

    /// The open questions the decider has not seen, oldest first.
    pub fn decider_questions(&self, limit: i64) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read decider questions", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE status = 'open' AND (coordinator = 0 OR EXISTS (SELECT 1 FROM threads w WHERE w.id = questions.from_thread AND w.parent IS NOT NULL AND NOT ",
                    open_coordinator!("w"),
                    ")) AND escalated_at IS NULL AND decider_at IS NULL ORDER BY created_at, rowid LIMIT ?"
                ),
                params![limit],
                question_row,
            )
        })
    }

    /// The pending or unknown proposals the decider has not seen, oldest first.
    pub fn decider_proposals(&self, limit: i64) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read decider proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') AND decider_at IS NULL ORDER BY created_at, rowid LIMIT ?",
                params![limit],
                proposal_row,
            )
        })
    }

    pub fn mark_decider(
        &self,
        question_ids: &[String],
        proposal_ids: &[String],
        thread_ids: &[String],
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("mark decider items", |conn| {
            transaction(conn, false, || {
                for id in question_ids {
                    execute(
                        conn,
                        "UPDATE questions SET decider_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                for id in proposal_ids {
                    execute(
                        conn,
                        "UPDATE proposals SET decider_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                for id in thread_ids {
                    execute(
                        conn,
                        "UPDATE threads SET decider_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn escalated_questions(&self) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read escalated questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND escalated_at IS NOT NULL ORDER BY created_at, rowid",
                [],
                question_row,
            )
        })
    }

    /// Marks each open plan question escalated at or before `escalated_before` and
    /// not yet reminded as reminded at `at`; the ids it marked. Once per question.
    pub fn remind_plan_questions(
        &self,
        escalated_before: &str,
        at: &str,
    ) -> Result<Vec<String>, StorageError> {
        self.with("remind plan questions", |conn| {
            transaction(conn, false, || {
                let ids: Vec<String> = query_all(
                    conn,
                    "SELECT id FROM questions WHERE status = 'open' AND plan = 1 AND escalated_at IS NOT NULL AND escalated_at <= ? AND reminded_at IS NULL ORDER BY created_at, rowid",
                    params![escalated_before],
                    |row| row.get(0),
                )?;
                for id in &ids {
                    execute(
                        conn,
                        "UPDATE questions SET reminded_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                Ok(ids)
            })
        })
    }

    /// The open questions reminded at or after `since`.
    pub fn reminded_questions(&self, since: &str) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read reminded questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND reminded_at >= ? ORDER BY reminded_at, rowid",
                params![since],
                question_row,
            )
        })
    }

    pub fn waiting_questions(
        &self,
        since: &str,
        before: &str,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read waiting questions", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE status = 'open' AND escalated_at IS NULL AND (coordinator = 0 OR EXISTS (SELECT 1 FROM threads w WHERE w.id = questions.from_thread AND w.parent IS NOT NULL AND NOT ",
                    open_coordinator!("w"),
                    ")) AND created_at <= ? AND created_at >= ? ORDER BY created_at, rowid"
                ),
                params![before, since],
                question_row,
            )
        })
    }

    pub fn owner_proposals(&self) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read owner proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') AND decider_at IS NOT NULL ORDER BY created_at, rowid",
                [],
                proposal_row,
            )
        })
    }

    /// The decisions since `since` the owner did not make, oldest first.
    pub fn decided_since(&self, since: &str) -> Result<Vec<Decided>, StorageError> {
        self.with("read decided", |conn| {
            let questions = query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'answered' AND answered_at > ? AND answered_by IS NOT NULL AND answered_by != 'owner'",
                params![since],
                question_row,
            )?;
            let mut decided: Vec<Decided> = questions
                .into_iter()
                .filter_map(|question| {
                    let answer = question.answer?;
                    let label = answer.key.as_ref().and_then(|key| {
                        question
                            .options
                            .iter()
                            .find(|option| &option.key == key)
                            .map(|option| option.label.clone())
                    });
                    let note = label.as_ref().and(answer.text.clone());
                    let from = match &question.from {
                        QuestionFrom::Agent(name) | QuestionFrom::Thread(name) => name.clone(),
                    };
                    Some(Decided {
                        at: answer.at,
                        by: question.answered_by?,
                        what: question.text,
                        answer: label.or(answer.text).or(answer.key).unwrap_or_default(),
                        kind: "question".to_string(),
                        project: question.project,
                        from: Some(from),
                        note,
                    })
                })
                .collect();
            decided.extend(query_all(
                conn,
                "SELECT decided_at AS at, decided_via AS by, summary AS what, status AS answer, project, agent, note FROM proposals WHERE decided_at > ? AND decided_via IS NOT NULL AND decided_via NOT IN ('board', 'cli', 'slack') UNION ALL SELECT settled_at, settled_via, summary, status, project, agent, note FROM proposals WHERE settled_at > ? AND settled_via IS NOT NULL AND settled_via NOT IN ('board', 'cli', 'slack')",
                params![since, since],
                |row| {
                    Ok(Decided {
                        at: row.get("at")?,
                        by: row.get("by")?,
                        what: row.get("what")?,
                        answer: row.get("answer")?,
                        kind: "proposal".to_string(),
                        project: row.get("project")?,
                        from: Some(row.get("agent")?),
                        note: row.get("note")?,
                    })
                },
            )?);
            decided.sort_by(|a, b| a.at.cmp(&b.at));
            Ok(decided)
        })
    }

    pub fn open_questions(
        &self,
        project: Option<&str>,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read open questions", |conn| match project {
            None => query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![limit],
                question_row,
            ),
            Some(project) => query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND project = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![project, limit],
                question_row,
            ),
        })
    }

    pub fn open_question_count(&self, project: Option<&str>) -> Result<i64, StorageError> {
        self.with("count open questions", |conn| {
            Ok(conn.query_row(
                "SELECT count(*) FROM questions WHERE status = 'open' AND (?1 IS NULL OR project = ?1)",
                params![project],
                |row| row.get(0),
            )?)
        })
    }

    pub fn questions_from(
        &self,
        agent: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read questions from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE from_agent = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, limit],
                question_row,
            )
        })
    }

    pub fn recent_questions_from(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read recent questions from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE from_agent = ?1 \
                 AND (status = 'open' OR COALESCE(answered_at, created_at) > ?2) \
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, \
                          CASE WHEN status = 'open' THEN created_at \
                               ELSE COALESCE(answered_at, created_at) END DESC, \
                          rowid DESC \
                 LIMIT ?3",
                params![agent, since, limit],
                question_row,
            )
        })
    }

    pub fn questions_from_thread(
        &self,
        thread: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read questions from thread", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE from_thread = ? AND ",
                    thread_chain!(),
                    " ORDER BY created_at DESC, rowid DESC LIMIT ?"
                ),
                params![thread, limit],
                question_row,
            )
        })
    }

    /// Thread-scoped `self.questions` reader: open questions always sort ahead
    /// of recently answered ones so the 20-item cap never evicts an open one.
    pub fn recent_questions_from_thread(
        &self,
        thread: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read recent questions from thread", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE from_thread = ?1 AND ",
                    thread_chain!(),
                    " AND (status = 'open' OR COALESCE(answered_at, created_at) > ?2) ",
                    "ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, ",
                    "CASE WHEN status = 'open' THEN created_at ELSE COALESCE(answered_at, created_at) END DESC, ",
                    "rowid DESC ",
                    "LIMIT ?3"
                ),
                params![thread, since, limit],
                question_row,
            )
        })
    }

    /// The owner-facing projection gives an escalated question priority even
    /// when it falls outside the global questions page.
    pub fn board_thread_question(
        &self,
        thread: &str,
    ) -> Result<Option<QuestionRecord>, StorageError> {
        self.with("read recipient of thread question", |conn| {
            query_one(conn, concat!(
                "SELECT * FROM questions WHERE from_thread=? AND status='open' AND ",
                thread_chain!(),
                " ORDER BY (escalated_at IS NOT NULL) DESC, coordinator DESC, created_at, rowid LIMIT 1"
            ), params![thread],question_row)
        })
    }

    /// The open question a thread raised in one chain, if any.
    pub fn open_thread_question_in(
        &self,
        thread: &str,
        chain: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read open thread question", |conn| {
            query_value(
                conn,
                "SELECT id FROM questions WHERE from_thread = ? AND chain = ? AND status = 'open' ORDER BY created_at, rowid LIMIT 1",
                params![thread, chain],
            )
        })
    }

    pub fn open_thread_question(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read open thread question", |conn| {
            query_value(
                conn,
                concat!(
                    "SELECT id FROM questions WHERE from_thread = ? AND status = 'open' AND ",
                    thread_chain!(),
                    " ORDER BY coordinator DESC, created_at, rowid LIMIT 1"
                ),
                params![thread],
            )
        })
    }

    /// `undeliveredAnswers`: `(thread, question)` pairs.
    pub fn undelivered_answers(&self) -> Result<Vec<(String, QuestionRecord)>, StorageError> {
        self.with("read undelivered answers", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT questions.*, from_thread AS thread FROM questions JOIN threads ON threads.id = questions.from_thread WHERE threads.state IN ('working', 'blocked', 'sleeping') AND questions.status = 'answered' AND questions.delivered_at IS NULL AND ",
                    thread_chain!(questions),
                    " ORDER BY questions.answered_at, questions.rowid LIMIT 100"
                ),
                [],
                |row| Ok((row.get("thread")?, question_row(row)?)),
            )
        })
    }

    pub fn workers_question(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read workers question", |conn| {
            exists(
                conn,
                "SELECT 1 FROM questions JOIN threads ON threads.id = questions.from_thread WHERE threads.parent = ? AND questions.status = 'open' AND questions.coordinator = 1",
                params![thread],
            )
        })
    }

    pub fn waiting_answer(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read waiting answer", |conn| {
            exists(
                conn,
                concat!(
                    "SELECT 1 FROM questions WHERE from_thread = ? AND status = 'answered' AND delivered_at IS NULL AND ",
                    thread_chain!()
                ),
                params![thread],
            )
        })
    }

    pub fn delivered(&self, id: &str) -> Result<bool, StorageError> {
        self.with("read answer delivered", |conn| {
            exists(
                conn,
                "SELECT 1 FROM questions WHERE id = ? AND delivered_at IS NOT NULL",
                params![id],
            )
        })
    }

    pub fn mark_delivered(&self, id: &str) -> Result<(), StorageError> {
        self.with("mark answer delivered", |conn| {
            execute(
                conn,
                "UPDATE questions SET delivered_at = ? WHERE id = ? AND delivered_at IS NULL",
                params![now(), id],
            )?;
            Ok(())
        })
    }

    pub fn latest_question(
        &self,
        from: &QuestionFrom,
        chain: &str,
    ) -> Result<Option<QuestionRecord>, StorageError> {
        self.with("read latest question", |conn| match from {
            QuestionFrom::Agent(agent) => query_one(
                conn,
                "SELECT * FROM questions WHERE from_agent = ? AND chain = ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![agent, chain],
                question_row,
            ),
            QuestionFrom::Thread(thread) => query_one(
                conn,
                "SELECT * FROM questions WHERE from_thread = ? AND chain = ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![thread, chain],
                question_row,
            ),
        })
    }

    pub fn pane_questions(&self, created_before: &str) -> Result<Vec<PaneQuestion>, StorageError> {
        self.with("read pane questions", |conn| {
            query_all(
                conn,
                "SELECT q.* FROM questions q JOIN sessions s ON s.id = q.session_id WHERE q.status = 'open' AND s.kind = 'pane' AND q.created_at <= ? ORDER BY q.created_at, q.rowid",
                params![created_before],
                |row| {
                    Ok(PaneQuestion {
                        question: question_row(row)?,
                        session_id: row.get("session_id")?,
                    })
                },
            )
        })
    }

    pub fn sessionless_questions(
        &self,
        created_before: &str,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read session-less questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND session_id IS NULL AND created_at <= ? ORDER BY created_at, rowid",
                params![created_before],
                question_row,
            )
        })
    }

    /// `recordProposal`: the record and whether this call created it.
    pub fn record_proposal(
        &self,
        proposal: &NewProposal,
    ) -> Result<(ProposalRecord, bool), StorageError> {
        self.with("record proposal", |conn| {
            let changes = execute(
                conn,
                "INSERT OR IGNORE INTO proposals (id, agent, project, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at, decided_at, decided_via) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    proposal.id,
                    proposal.agent,
                    proposal.project,
                    proposal.chain,
                    proposal.digest,
                    proposal.session_id,
                    proposal.tool,
                    js_stringify(&proposal.args),
                    proposal.summary,
                    json_text(&proposal.preconditions)?,
                    proposal.status,
                    proposal.created_at,
                    proposal.expires_at,
                    proposal.decision.as_ref().map(|decision| decision.at.as_str()),
                    proposal.decision.as_ref().map(|decision| decision.via.as_str()),
                ],
            )?;
            let row = query_one(
                conn,
                "SELECT * FROM proposals WHERE agent = ? AND chain = ? AND digest = ?",
                params![proposal.agent, proposal.chain, proposal.digest],
                proposal_row,
            )?
            .ok_or_else(|| Failure::Storage(StorageError::new("storage: proposal row vanished")))?;
            Ok((row, changes == 1))
        })
    }

    pub fn proposal(&self, id: &str) -> Result<Option<ProposalRecord>, StorageError> {
        self.with("read proposal", |conn| {
            query_one(
                conn,
                "SELECT * FROM proposals WHERE id = ?",
                params![id],
                proposal_row,
            )
        })
    }

    pub fn expire_proposals(&self, at: &str) -> Result<(), StorageError> {
        self.with("expire proposals", |conn| {
            execute(
                conn,
                "UPDATE proposals SET status = 'expired' WHERE status = 'pending' AND expires_at <= ?",
                params![at],
            )?;
            Ok(())
        })
    }

    /// `decideProposal`: `status` is `Approved` or `Rejected`.
    pub fn decide_proposal(
        &self,
        id: &str,
        status: ProposalStatus,
        decision: &ProposalDecision,
    ) -> Result<bool, StorageError> {
        self.with("decide proposal", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = ?, decided_at = ?, decided_via = ?, reject_reason = ?, note = ? WHERE id = ? AND status = 'pending'",
                params![status, decision.at, decision.via, decision.reason, decision.note, id],
            )? == 1)
        })
    }

    pub fn approve_memory(
        &self,
        id: &str,
        decision: &ProposalDecision,
        change: &MemoryChange,
    ) -> Result<bool, StorageError> {
        self.with("approve memory change", |conn| {
            transaction(conn, true, || {
                let changes = execute(
                    conn,
                    "UPDATE proposals SET status = 'done', decided_at = ?, decided_via = ? WHERE id = ? AND status = 'pending'",
                    params![decision.at, decision.via, id],
                )?;
                if changes != 1 {
                    return Ok(false);
                }
                execute(
                    conn,
                    "INSERT INTO memory (id, scope, owner, text, created_at) VALUES (?, ?, ?, ?, ?)",
                    params![id, change.scope, change.owner, change.text, decision.at],
                )?;
                Ok(true)
            })
        })
    }

    pub fn approve_applied(
        &self,
        id: &str,
        decision: &ProposalDecision,
        external_ref: &str,
    ) -> Result<bool, StorageError> {
        self.with("approve applied proposal", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = 'done', decided_at = ?, decided_via = ?, external_ref = ? WHERE id = ? AND status = 'pending'",
                params![decision.at, decision.via, external_ref, id],
            )? == 1)
        })
    }

    /// `settleProposal`: `status` is `Done` or `Failed`.
    pub fn settle_proposal(
        &self,
        id: &str,
        status: ProposalStatus,
        at: &str,
        via: &str,
    ) -> Result<bool, StorageError> {
        self.with("settle proposal", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = ?, settled_at = ?, settled_via = ? WHERE id = ? AND status = 'unknown'",
                params![status, at, via, id],
            )? == 1)
        })
    }

    pub fn executable_proposals(&self) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read executable proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('approved', 'executing') ORDER BY created_at, rowid",
                [],
                proposal_row,
            )
        })
    }

    /// `beginEffect`: the attempt number, `None` when the proposal is not
    /// approved or executing.
    pub fn begin_effect(&self, id: &str) -> Result<Option<i64>, StorageError> {
        self.with("commit effect intent", |conn| {
            query_value(
                conn,
                "UPDATE proposals SET status = 'executing', attempts = attempts + 1 WHERE id = ? AND status IN ('approved', 'executing') RETURNING attempts",
                params![id],
            )
        })
    }

    pub fn end_effect(
        &self,
        id: &str,
        status: EffectEnd,
        fields: &EffectFields,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record effect outcome", |conn| {
            Ok(execute(
                conn,
                "UPDATE proposals SET status = ?, external_ref = ?, failure = ?, settled_at = ? WHERE id = ? AND status = 'executing'",
                params![
                    status,
                    fields.external_ref,
                    fields.failure,
                    if status == EffectEnd::Unknown { None } else { Some(at) },
                    id,
                ],
            )? == 1)
        })
    }

    pub fn decision_queue(
        &self,
        project: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read the decision queue", |conn| match project {
            None => query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![limit],
                proposal_row,
            ),
            Some(project) => query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') AND project = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![project, limit],
                proposal_row,
            ),
        })
    }

    pub fn proposals_from(
        &self,
        agent: &str,
        limit: i64,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read proposals from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE agent = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, limit],
                proposal_row,
            )
        })
    }

    pub fn recent_proposals_from(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read recent proposals from agent", |conn| {
            query_all(
                conn,
                &format!(
                    "SELECT * FROM proposals WHERE agent = ?1 \
                     AND (status IN ('pending', 'approved', 'executing', 'unknown') \
                          OR COALESCE({OUTCOME_AT}, created_at) > ?2) \
                     ORDER BY CASE WHEN status IN ('pending', 'approved', 'executing', 'unknown') THEN 0 ELSE 1 END, \
                              CASE WHEN status IN ('pending', 'approved', 'executing', 'unknown') THEN created_at \
                                   ELSE COALESCE({OUTCOME_AT}, created_at) END DESC, \
                              rowid DESC \
                     LIMIT ?3"
                ),
                params![agent, since, limit],
                proposal_row,
            )
        })
    }

    pub fn memory(
        &self,
        scope: MemoryScope,
        owner: &str,
        limit: i64,
    ) -> Result<Vec<MemoryEntry>, StorageError> {
        self.with("read memory", |conn| {
            memory_entries(conn, scope, owner, limit)
        })
    }

    /// The newest `limit` memory entries of `owner` in `scope` and how many entries
    /// `owner` holds in all, read in one transaction so an approval between the two
    /// reads cannot skew the count.
    pub fn memory_window(
        &self,
        scope: MemoryScope,
        owner: &str,
        limit: i64,
    ) -> Result<(Vec<MemoryEntry>, i64), StorageError> {
        self.with("read memory window", |conn| {
            transaction(conn, false, || {
                let entries = memory_entries(conn, scope, owner, limit)?;
                let total = query_value::<i64>(
                    conn,
                    "SELECT COUNT(*) FROM memory WHERE scope = ? AND owner = ?",
                    params![scope, owner],
                )?
                .unwrap_or(0);
                Ok((entries, total))
            })
        })
    }

    pub fn schedule_cursor(
        &self,
        agent: &str,
        trigger: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read schedule cursor", |conn| {
            query_value(
                conn,
                "SELECT checked_at FROM schedule_cursors WHERE agent = ? AND trigger = ?",
                params![agent, trigger],
            )
        })
    }

    /// `advanceSchedule`: true when `tick` was admitted (first time).
    pub fn advance_schedule(
        &self,
        agent: &str,
        trigger: &str,
        at: &str,
        tick: Option<&NewTick>,
    ) -> Result<bool, StorageError> {
        self.with("admit tick", |conn| {
            transaction(conn, true, || {
                let created = match tick {
                    Some(tick) => {
                        let created = execute(
                            conn,
                            "INSERT OR IGNORE INTO ticks (id, agent, trigger, slot, admitted_at) VALUES (?, ?, ?, ?, ?)",
                            params![tick.id, tick.agent, tick.trigger, tick.slot, tick.admitted_at],
                        )? == 1;
                        if created {
                            journal::journal_in(
                                conn,
                                "tick",
                                None,
                                &tick.id,
                                &format!("admitted {} {}", tick.agent, tick.trigger),
                            )?;
                        }
                        created
                    }
                    None => false,
                };
                execute(
                    conn,
                    "INSERT INTO schedule_cursors (agent, trigger, checked_at) VALUES (?, ?, ?) ON CONFLICT (agent, trigger) DO UPDATE SET checked_at = excluded.checked_at",
                    params![agent, trigger, at],
                )?;
                Ok(created)
            })
        })
    }

    pub fn open_ticks(&self) -> Result<Vec<TickRecord>, StorageError> {
        self.with("read open ticks", |conn| {
            query_all(
                conn,
                "SELECT * FROM ticks WHERE outcome IS NULL ORDER BY admitted_at, rowid",
                [],
                tick_row,
            )
        })
    }

    pub fn end_tick(
        &self,
        id: &str,
        outcome: TickOutcome,
        session_id: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record tick outcome", |conn| {
            transaction(conn, false, || {
                let ended = execute(
                    conn,
                    "UPDATE ticks SET outcome = ?, session_id = ?, ended_at = ? WHERE id = ? AND outcome IS NULL",
                    params![outcome, session_id, at, id],
                )? == 1;
                if ended {
                    let (agent, trigger): (String, String) = conn.query_row(
                        "SELECT agent, trigger FROM ticks WHERE id = ?",
                        params![id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )?;
                    journal::journal_in(
                        conn,
                        "tick",
                        None,
                        id,
                        &format!("{} {agent} {trigger}", outcome.as_str()),
                    )?;
                }
                Ok(ended)
            })
        })
    }

    pub fn last_tick(&self, agent: &str) -> Result<Option<TickRecord>, StorageError> {
        self.with("read last tick", |conn| {
            query_one(
                conn,
                "SELECT * FROM ticks WHERE agent = ? ORDER BY admitted_at DESC, rowid DESC LIMIT 1",
                params![agent],
                tick_row,
            )
        })
    }

    /// The newest `limit` ticks of `agent` admitted after `since`, oldest first.
    pub fn ticks_since(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<TickRecord>, StorageError> {
        self.with("read ticks since", |conn| {
            let mut ticks = query_all(
                conn,
                "SELECT * FROM ticks WHERE agent = ? AND admitted_at > ? ORDER BY admitted_at DESC, rowid DESC LIMIT ?",
                params![agent, since, limit],
                tick_row,
            )?;
            ticks.reverse();
            Ok(ticks)
        })
    }

    pub fn last_failed_tick(&self, agent: &str) -> Result<Option<FailedTick>, StorageError> {
        self.with("read last failed tick", |conn| {
            query_one(
                conn,
                "SELECT t.*, s.exit_code AS exit_code FROM ticks t LEFT JOIN sessions s ON s.id = t.session_id WHERE t.agent = ? AND t.outcome IS NOT NULL AND t.outcome != 'ok' ORDER BY t.admitted_at DESC, t.rowid DESC LIMIT 1",
                params![agent],
                |row| {
                    Ok(FailedTick {
                        tick: tick_row(row)?,
                        exit_code: row.get("exit_code")?,
                    })
                },
            )
        })
    }

    /// The newest one-shot session of `agent` whose chain is not a tick's id:
    /// an ask, a triage, a decider run. Panes and tick sessions are left out.
    pub fn last_one_shot(&self, agent: &str) -> Result<Option<LastOneShot>, StorageError> {
        self.with("read last one-shot", |conn| {
            query_one(
                conn,
                "SELECT id, started_at, outcome FROM sessions s WHERE s.agent = ? AND s.kind = 'one-shot' AND NOT EXISTS (SELECT 1 FROM ticks t WHERE t.id = s.chain) ORDER BY s.started_at DESC, s.rowid DESC LIMIT 1",
                params![agent],
                |row| {
                    Ok(LastOneShot {
                        id: row.get("id")?,
                        started_at: row.get("started_at")?,
                        outcome: row.get("outcome")?,
                    })
                },
            )
        })
    }

    /// The one-shot sessions running or ended after `since`, newest first: its
    /// kind (the ask it answers, else from the chain: a tick's id, `decider`, a
    /// Slack thread, a ticket) and, for an ask, its request. The limit applies before
    /// the lookups, so a refresh reads a bounded number of rows.
    pub fn recent_one_shots(
        &self,
        since: &str,
        limit: i64,
    ) -> Result<Page<OneShotRow>, StorageError> {
        self.with("read recent one-shots", |conn| {
            let rows = query_all(
                conn,
                "SELECT x.id, x.agent, x.started_at, x.ended_at, x.outcome, x.total, substr(a.request, 1, 400) AS request, \
                 CASE WHEN a.id IS NOT NULL THEN 'ask' \
                      WHEN EXISTS (SELECT 1 FROM ticks t WHERE t.id = x.chain) THEN 'tick' \
                      WHEN x.chain = 'decider' THEN 'decider' \
                      WHEN x.chain LIKE 'slack:%' THEN 'slack' \
                      WHEN x.chain LIKE 'ticket:%' THEN 'triage' \
                      ELSE 'run' END AS kind \
                 FROM (SELECT *, count(*) OVER () AS total FROM ( \
                         SELECT rowid AS rid, id, agent, chain, ask_id, started_at, ended_at, outcome FROM sessions \
                         WHERE kind = 'one-shot' AND ended_at IS NULL \
                         UNION ALL \
                         SELECT rowid AS rid, id, agent, chain, ask_id, started_at, ended_at, outcome FROM sessions \
                         WHERE kind = 'one-shot' AND ended_at > ?) \
                       ORDER BY started_at DESC, rid DESC LIMIT ?) x \
                 LEFT JOIN asks a ON a.id = x.ask_id \
                 ORDER BY x.started_at DESC",
                params![since, limit],
                |row| {
                    Ok((
                        OneShotRow {
                            id: row.get("id")?,
                            agent: row.get("agent")?,
                            kind: row.get("kind")?,
                            request: row.get("request")?,
                            started_at: row.get("started_at")?,
                            ended_at: row.get("ended_at")?,
                            outcome: row.get("outcome")?,
                        },
                        row.get::<_, i64>("total")?,
                    ))
                },
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(row, _)| row).collect(),
                total,
            })
        })
    }

    /// `openAskCounts`: open asks per callee, thread asks excluded.
    pub fn open_ask_counts(&self) -> Result<BTreeMap<String, i64>, StorageError> {
        self.with("count open asks", |conn| {
            let rows = query_all(
                conn,
                "SELECT to_agent, count(*) AS n FROM asks WHERE status = 'open' AND to_agent NOT LIKE 'thread:%' GROUP BY to_agent",
                [],
                |row| Ok((row.get::<_, String>("to_agent")?, row.get::<_, i64>("n")?)),
            )?;
            Ok(rows.into_iter().collect())
        })
    }

    pub fn owner_queue(
        &self,
        status: ProposalStatus,
        limit: i64,
    ) -> Result<Page<ProposalRecord>, StorageError> {
        self.with("read the owner queue", |conn| {
            // Fetch the count in the same SQLite snapshot as the page. A
            // count-only caller still needs one row to carry the window total.
            let fetch_limit = if limit == 0 { 1 } else { limit };
            let rows = query_all(
                conn,
                "WITH page AS (
                     SELECT rowid AS position, count(*) OVER () AS total FROM proposals
                     WHERE status=?1 AND decider_at IS NOT NULL
                     ORDER BY expires_at,created_at,rowid LIMIT ?2
                 )
                 SELECT p.*,page.total FROM page JOIN proposals p ON p.rowid=page.position
                 ORDER BY p.expires_at,p.created_at,p.rowid",
                params![status, fetch_limit],
                |row| Ok((proposal_row(row)?, row.get("total")?)),
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            let items = if limit == 0 {
                Vec::new()
            } else {
                rows.into_iter().map(|(row, _)| row).collect()
            };
            Ok(Page { items, total })
        })
    }

    pub fn oldest_open_questions(&self, limit: i64) -> Result<Page<QuestionRecord>, StorageError> {
        self.with("read the oldest open questions", |conn| {
            let items = query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' ORDER BY created_at, rowid LIMIT ?",
                params![limit],
                question_row,
            )?;
            let total: Option<i64> = query_value(
                conn,
                "SELECT count(*) AS n FROM questions WHERE status = 'open'",
                [],
            )?;
            Ok(Page {
                items,
                total: total.unwrap_or(0),
            })
        })
    }

    pub fn ended_ticks(
        &self,
        agent: &str,
        trigger: &str,
        since: Option<&str>,
        limit: i64,
    ) -> Result<Vec<EndedTick>, StorageError> {
        self.with("read ended ticks", |conn| {
            query_all(
                conn,
                "SELECT t.id AS id, t.outcome AS outcome, s.exit_code AS exitCode FROM ticks t LEFT JOIN sessions s ON s.id = t.session_id WHERE t.agent = ? AND t.trigger = ? AND t.outcome IS NOT NULL AND (? IS NULL OR t.admitted_at > ?) ORDER BY t.admitted_at DESC, t.rowid DESC LIMIT ?",
                params![agent, trigger, since, since, limit],
                |row| {
                    Ok(EndedTick {
                        id: row.get("id")?,
                        outcome: row.get("outcome")?,
                        exit_code: row.get("exitCode")?,
                    })
                },
            )
        })
    }

    pub fn previous_tick_at(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("read previous tick", |conn| {
            query_value(
                conn,
                "SELECT p.admitted_at FROM ticks p JOIN ticks t ON t.id = ? WHERE p.agent = t.agent AND (p.admitted_at < t.admitted_at OR (p.admitted_at = t.admitted_at AND p.rowid < t.rowid)) ORDER BY p.admitted_at DESC, p.rowid DESC LIMIT 1",
                params![id],
            )
        })
    }

    pub fn proposal_outcomes(
        &self,
        agent: &str,
        since: Option<&str>,
        until: &str,
        limit: i64,
    ) -> Result<Vec<ProposalOutcome>, StorageError> {
        self.with("read proposal outcomes", |conn| {
            query_all(
                conn,
                &format!("SELECT * FROM (SELECT id, tool, summary, status, reject_reason, note, failure, rowid AS position, {OUTCOME_AT} AS at FROM proposals WHERE agent = ? AND status != 'pending') WHERE at IS NOT NULL AND (? IS NULL OR at > ?) AND at <= ? ORDER BY at DESC, position DESC LIMIT ?"),
                params![agent, since, since, until, limit],
                outcome_row,
            )
        })
    }

    pub fn interrupting_proposals(
        &self,
        now: &str,
        expiring_before: &str,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read interrupting proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status = 'unknown' OR (status = 'pending' AND expires_at > ? AND expires_at <= ?) ORDER BY created_at, rowid",
                params![now, expiring_before],
                proposal_row,
            )
        })
    }

    pub fn interrupted(&self, key: &str) -> Result<bool, StorageError> {
        self.with("read interruption", |conn| {
            exists(
                conn,
                "SELECT key FROM interruptions WHERE key = ?",
                params![key],
            )
        })
    }

    pub fn record_interruption(&self, key: &str, at: &str) -> Result<(), StorageError> {
        self.record_interruptions(&[key], at)
    }

    pub fn record_interruptions(&self, keys: &[&str], at: &str) -> Result<(), StorageError> {
        self.with("record interruption", |conn| {
            transaction(conn, true, || {
                for key in keys {
                    execute(
                        conn,
                        "INSERT OR IGNORE INTO interruptions (key, at) VALUES (?, ?)",
                        params![key, at],
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn owner_seen_at(&self) -> Result<Option<String>, StorageError> {
        self.with("read the owner's last input", |conn| {
            let seen: Option<Option<String>> =
                query_value(conn, "SELECT seen_at FROM fleet_state WHERE id = 1", [])?;
            Ok(seen.flatten())
        })
    }

    pub fn set_owner_seen_at(&self, at: &str) -> Result<(), StorageError> {
        self.with("set the owner's last input", |conn| {
            execute(
                conn,
                "UPDATE fleet_state SET seen_at = ? WHERE id = 1",
                params![at],
            )?;
            Ok(())
        })
    }

    pub fn proposal_changes(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<ProposalChange>, StorageError> {
        self.with("read proposal changes", |conn| {
            let rows = query_all(
                conn,
                &format!("SELECT *, count(*) OVER () AS total FROM (SELECT id, agent, tool, summary, status, reject_reason, note, failure, rowid AS position, {OUTCOME_AT} AS at FROM proposals WHERE status != 'pending') WHERE at > ? AND at <= ? ORDER BY at, position LIMIT ?"),
                params![since, until, limit],
                |row| {
                    Ok((
                        ProposalChange {
                            outcome: outcome_row(row)?,
                            agent: row.get("agent")?,
                        },
                        row.get::<_, i64>("total")?,
                    ))
                },
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(change, _)| change).collect(),
                total,
            })
        })
    }

    pub fn answered_questions(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<QuestionRecord>, StorageError> {
        self.with("read answered questions", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM questions WHERE status = 'answered' AND answered_at > ? AND answered_at <= ? AND chain NOT LIKE 'breaker:%' ORDER BY answered_at, rowid LIMIT ?",
                params![since, until, limit],
                question_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(question, _)| question).collect(),
                total,
            })
        })
    }

    pub fn tick_counts(&self, since: &str, until: &str) -> Result<Vec<TickCount>, StorageError> {
        self.with("count ended ticks", |conn| {
            query_all(
                conn,
                "SELECT agent, outcome, count(*) AS count FROM ticks WHERE outcome IS NOT NULL AND ended_at > ? AND ended_at <= ? GROUP BY agent, outcome ORDER BY min(min(ended_at)) OVER (PARTITION BY agent), agent, outcome",
                params![since, until],
                |row| {
                    Ok(TickCount {
                        agent: row.get("agent")?,
                        outcome: row.get("outcome")?,
                        count: row.get("count")?,
                    })
                },
            )
        })
    }

    /// `recordBrief`: inserts the brief and moves the owner's last input, in
    /// one transaction.
    pub fn record_brief(&self, brief: &NewBrief) -> Result<(), StorageError> {
        self.with("record brief", |conn| {
            transaction(conn, false, || {
                execute(
                    conn,
                    "INSERT INTO briefs (id, since, until, created_at, changes, synthesis_status, note) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    params![
                        brief.id,
                        brief.since,
                        brief.until,
                        brief.created_at,
                        json_text(&brief.changes)?,
                        brief.status,
                        brief.note,
                    ],
                )?;
                execute(
                    conn,
                    "UPDATE fleet_state SET seen_at = ? WHERE id = 1",
                    params![brief.seen_at],
                )?;
                Ok(())
            })
        })
    }

    pub fn set_brief_synthesis(
        &self,
        id: &str,
        update: &BriefSynthesis,
    ) -> Result<bool, StorageError> {
        self.with("set brief synthesis", |conn| {
            let synthesis = match &update.synthesis {
                None => None,
                Some(lines) => Some(json_text(lines)?),
            };
            Ok(execute(
                conn,
                "UPDATE briefs SET synthesis = ?, synthesis_status = ?, note = ? WHERE id = ? AND synthesis_status IN ('pending', 'retry')",
                params![synthesis, update.status, update.note, id],
            )? == 1)
        })
    }

    pub fn latest_brief(&self) -> Result<Option<BriefRecord>, StorageError> {
        self.with("read the latest brief", |conn| {
            query_one(
                conn,
                "SELECT * FROM briefs ORDER BY created_at DESC, rowid DESC LIMIT 1",
                [],
                brief_row,
            )
        })
    }

    pub fn record_thread(&self, thread: &NewThread) -> Result<ThreadRecord, StorageError> {
        self.record_thread_with_slack_review(thread, None)
    }

    pub fn record_thread_with_slack_review(
        &self,
        thread: &NewThread,
        review: Option<&SlackReview>,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(thread, review, None, None, None)
    }

    /// Records the thread queued start `item` becomes and sets the item
    /// `started` with it, in one transaction; writes nothing, thread
    /// included, when the item is not `queued`.
    pub fn record_queued_thread(
        &self,
        thread: &NewThread,
        item: &str,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(thread, None, Some(item), None, None)
    }

    /// Recheck the original specialist event and bind its worker in the admission transaction.
    pub fn record_specialist_pr_thread(
        &self,
        thread: &NewThread,
        guard: &SpecialistStart,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_pr_thread(thread, &guard.repo, guard.number, Some(guard))
    }

    pub(crate) fn record_pr_thread(
        &self,
        thread: &NewThread,
        repo: &str,
        number: i64,
        guard: Option<&SpecialistStart>,
    ) -> Result<ThreadRecord, StorageError> {
        let url = format!("https://github.com/{repo}/pull/{number}");
        self.record_thread_for(thread, None, None, guard, Some((number, &url)))
    }

    pub fn thread_pr_target(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read assigned PR", |conn| {
            query_value(
                conn,
                "SELECT url FROM thread_pr_targets WHERE thread=?",
                [thread],
            )
        })
    }

    fn record_thread_for(
        &self,
        thread: &NewThread,
        review: Option<&SlackReview>,
        item: Option<&str>,
        guard: Option<&SpecialistStart>,
        target: Option<(i64, &str)>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("record thread", |conn| transaction(conn, guard.is_some(), || {
            if let Some(guard) = guard {
                let status = guard.status_on(conn, true)?;
                if status == Followup::Busy {
                    // Not a storage fault: the start waits for the branch holder.
                    return Err(Failure::Refused(status.fact().into()));
                }
                if status != Followup::Missing {
                    return Err(Failure::Message(status.fact().into()));
                }
            }
            if review.is_some_and(|review| review.thread != thread.id || thread.kind != Some(ThreadKind::Discussion)) {
                return Err(Failure::Message("a Slack review must bind its admitted discussion".into()));
            }
            let at = now();
            execute(
                conn,
                "INSERT INTO threads (id, project, slug, repo, dir, task, kind, state, created_by, created_at, updated_at, parent, model, effort, harness, profile, done_when) VALUES (?, ?, ?, ?, ?, ?, ?, 'starting', ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    thread.id,
                    thread.project,
                    thread.slug,
                    thread.repo,
                    thread.dir,
                    thread.task,
                    thread.kind.unwrap_or(ThreadKind::Thread),
                    thread.created_by,
                    at,
                    at,
                    thread.parent,
                    thread.model,
                    thread.effort,
                    thread.harness.map(HarnessKind::as_str),
                    thread.profile,
                    thread.done_when,
                ],
            )?;
            if let Some(guard) = guard {
                guard.bind(conn, &thread.id)?;
            }
            if let Some((number,url))=target {
                execute(conn,"INSERT INTO thread_pr_targets(thread,url) VALUES(?,?)",params![thread.id,url])?;
                execute(conn,"UPDATE threads SET pr_number=?,pr_url=?,pr_state=? WHERE id=?",params![number,url,PrState::Open,thread.id])?;
            }
            if let Some(review) = review {
                insert_slack_review_on(conn, review)?;
            }
            if let Some(item) = item
                && execute(
                    conn,
                    "UPDATE queued_starts SET state = 'started', thread = ?, updated_at = ? WHERE id = ? AND state = 'queued'",
                    params![thread.id, at, item],
                )? != 1
            {
                return Err(Failure::Message(format!("queued start {item} is not queued")));
            }
            thread_by_id(conn, &thread.id)
        }))
    }

    /// Records a queued start; the count of `queued` items ahead of it in its
    /// queue.
    pub fn queue_add(&self, item: &NewQueuedStart) -> Result<i64, StorageError> {
        self.with("queue thread start", |conn| {
            transaction(conn, true, || {
                let ahead = query_value(
                    conn,
                    "SELECT count(*) FROM queued_starts WHERE queue = ? AND state = 'queued'",
                    params![item.queue],
                )?
                .unwrap_or(0);
                let at = now();
                execute(
                    conn,
                    "INSERT INTO queued_starts (id, queue, project, slug, params, created_by, parent, state, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, 'queued', ?, ?)",
                    params![
                        item.id,
                        item.queue,
                        item.project,
                        item.slug,
                        json_text(&item.params)?,
                        item.created_by,
                        item.parent,
                        at,
                        at,
                    ],
                )?;
                Ok(ahead)
            })
        })
    }

    pub fn queue_item(&self, id: &str) -> Result<Option<QueuedStart>, StorageError> {
        self.with("read queued start", |conn| {
            query_one(
                conn,
                "SELECT * FROM queued_starts WHERE id = ?",
                params![id],
                queued_start_row,
            )
        })
    }

    /// The listing, 200 rows at most: every `queued` item and the `started`
    /// items whose thread holds a slot, by queue and age, then the items that
    /// failed or were cancelled in the last 24 hours.
    pub fn queue_items(&self) -> Result<Vec<QueuedStart>, StorageError> {
        self.with("list queued starts", |conn| {
            query_all(
                conn,
                "SELECT q.* FROM queued_starts q LEFT JOIN threads t ON t.id = q.thread WHERE q.state = 'queued' OR (q.state = 'started' AND t.state IN ('starting', 'working', 'blocked')) OR (q.state IN ('failed', 'cancelled') AND q.updated_at >= ?) ORDER BY q.state IN ('failed', 'cancelled'), q.queue, q.created_at, q.rowid LIMIT 200",
                params![iso_string(now_ms() - 24 * 60 * 60 * 1000)],
                queued_start_row,
            )
        })
    }

    /// Every `queued` item, by queue name, oldest first in each queue.
    pub fn queue_waiting(&self) -> Result<Vec<QueuedStart>, StorageError> {
        self.with("read waiting queued starts", |conn| {
            query_all(
                conn,
                "SELECT * FROM queued_starts WHERE state = 'queued' ORDER BY queue, created_at, rowid",
                [],
                queued_start_row,
            )
        })
    }

    /// The oldest `queued` item of `queue`.
    pub fn queue_next(&self, queue: &str) -> Result<Option<QueuedStart>, StorageError> {
        self.with("read next queued start", |conn| {
            query_one(
                conn,
                "SELECT * FROM queued_starts WHERE state = 'queued' AND queue = ? ORDER BY created_at, rowid LIMIT 1",
                params![queue],
                queued_start_row,
            )
        })
    }

    /// The slots of `queue` in use: its `started` items whose thread is
    /// `starting`, `working` or `blocked`.
    pub fn queue_busy(&self, queue: &str) -> Result<i64, StorageError> {
        self.with("count busy queue slots", |conn| {
            Ok(query_value(
                conn,
                "SELECT count(*) FROM queued_starts q JOIN threads t ON t.id = q.thread WHERE q.queue = ? AND q.state = 'started' AND t.state IN ('starting', 'working', 'blocked')",
                params![queue],
            )?
            .unwrap_or(0))
        })
    }

    /// Ends a `queued` item `failed` or `cancelled` with `error`; false when
    /// it is not `queued` (or unknown).
    pub fn queue_end(
        &self,
        id: &str,
        state: QueuedStartState,
        error: &str,
    ) -> Result<bool, StorageError> {
        self.with("end queued start", |conn| {
            if !matches!(state, QueuedStartState::Failed | QueuedStartState::Cancelled) {
                return Err(Failure::Message(format!(
                    "a queued start cannot end {state}"
                )));
            }
            Ok(execute(
                conn,
                "UPDATE queued_starts SET state = ?, error = ?, updated_at = ? WHERE id = ? AND state = 'queued'",
                params![state, error, now(), id],
            )? == 1)
        })
    }

    /// Records a handover that waits for its thread; it expires
    /// [`DEFERRED_HANDOVER_TTL_MS`] after now. Refused while the thread has a
    /// waiting one.
    pub fn defer_handover(
        &self,
        item: &NewDeferredHandover,
    ) -> Result<DeferredHandover, StorageError> {
        self.with("defer handover", |conn| {
            transaction(conn, true, || {
                match query_value::<String>(
                    conn,
                    "SELECT state FROM threads WHERE id = ?",
                    params![item.thread],
                )?
                .as_deref()
                {
                    None => {
                        return Err(Failure::Message(format!("no thread {}", item.thread)));
                    }
                    Some("resolved") => {
                        return Err(Failure::Message(format!(
                            "thread {}: {THREAD_RESOLVED}",
                            item.thread
                        )));
                    }
                    Some(_) => {}
                }
                if let Some(waiting) = query_value::<String>(
                    conn,
                    "SELECT id FROM deferred_handovers WHERE thread = ? AND state = 'waiting'",
                    params![item.thread],
                )? {
                    return Err(Failure::Message(format!(
                        "thread {} already has a handover waiting ({waiting})",
                        item.thread
                    )));
                }
                let at = now_ms();
                execute(
                    conn,
                    "INSERT INTO deferred_handovers (id, thread, step, harness, profile, model, effort, author_kind, author_name, state, waits_on, created_at, expires_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'waiting', ?, ?, ?, ?)",
                    params![
                        item.id,
                        item.thread,
                        item.step,
                        item.harness.map(HarnessKind::as_str),
                        item.profile,
                        item.model,
                        item.effort,
                        item.author_kind,
                        item.author_name,
                        item.waits_on,
                        iso_string(at),
                        iso_string(at + DEFERRED_HANDOVER_TTL_MS),
                        iso_string(at),
                    ],
                )?;
                query_one(
                    conn,
                    "SELECT * FROM deferred_handovers WHERE id = ?",
                    params![item.id],
                    deferred_handover_row,
                )?
                .ok_or_else(|| Failure::Message("the handover is gone".into()))
            })
        })
    }

    pub fn deferred_handover(&self, id: &str) -> Result<Option<DeferredHandover>, StorageError> {
        self.with("read deferred handover", |conn| {
            query_one(
                conn,
                "SELECT * FROM deferred_handovers WHERE id = ?",
                params![id],
                deferred_handover_row,
            )
        })
    }

    /// The `waiting` handover of `thread`, if any.
    pub fn waiting_handover(&self, thread: &str) -> Result<Option<DeferredHandover>, StorageError> {
        self.with("read waiting handover", |conn| {
            query_one(
                conn,
                "SELECT * FROM deferred_handovers WHERE thread = ? AND state = 'waiting'",
                params![thread],
                deferred_handover_row,
            )
        })
    }

    /// Every `waiting` handover, oldest first.
    pub fn waiting_handovers(&self) -> Result<Vec<DeferredHandover>, StorageError> {
        self.with("list waiting handovers", |conn| {
            query_all(
                conn,
                "SELECT * FROM deferred_handovers WHERE state = 'waiting' ORDER BY created_at, rowid",
                [],
                deferred_handover_row,
            )
        })
    }

    /// The handovers that ended at or after `since_ms`, newest first.
    pub fn ended_handovers(&self, since_ms: i64) -> Result<Vec<DeferredHandover>, StorageError> {
        self.with("list ended handovers", |conn| {
            query_all(
                conn,
                "SELECT * FROM deferred_handovers WHERE state <> 'waiting' AND updated_at >= ? ORDER BY updated_at DESC, rowid DESC",
                params![iso_string(since_ms)],
                deferred_handover_row,
            )
        })
    }

    /// Ends a `waiting` handover `applied`, `expired` or `cancelled`, keeping
    /// its last `waits_on` and, for a cancellation, the `error` that says
    /// why; false when it is not `waiting` (or unknown).
    pub fn end_deferred_handover(
        &self,
        id: &str,
        state: DeferredHandoverState,
        waits_on: &str,
        error: Option<&str>,
    ) -> Result<bool, StorageError> {
        self.with("end deferred handover", |conn| {
            if state == DeferredHandoverState::Waiting {
                return Err(Failure::Message(
                    "a deferred handover cannot end waiting".into(),
                ));
            }
            Ok(execute(
                conn,
                "UPDATE deferred_handovers SET state = ?, waits_on = ?, error = ?, updated_at = ? WHERE id = ? AND state = 'waiting'",
                params![state, waits_on, error, now(), id],
            )? == 1)
        })
    }

    /// Keeps a `waiting` handover waiting on `waits_on`; false when it is
    /// not `waiting` or already waits on it.
    pub fn set_deferred_waits_on(&self, id: &str, waits_on: &str) -> Result<bool, StorageError> {
        self.with("set deferred handover wait", |conn| {
            Ok(execute(
                conn,
                "UPDATE deferred_handovers SET waits_on = ?, updated_at = ? WHERE id = ? AND state = 'waiting' AND waits_on <> ?",
                params![waits_on, now(), id, waits_on],
            )? == 1)
        })
    }

    /// Applies a `waiting` handover: its row turns `applied` and the
    /// handover is recorded, in one transaction. None, with nothing written,
    /// when the row is no longer `waiting` or its bound has passed.
    pub fn apply_deferred_handover(
        &self,
        item: &str,
        thread: &str,
        next: &Handover,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("apply deferred handover", |conn| {
            transaction(conn, false, || {
                let at = now();
                let applied = execute(
                    conn,
                    "UPDATE deferred_handovers SET state = 'applied', updated_at = ? WHERE id = ? AND thread = ? AND state = 'waiting' AND expires_at > ?",
                    params![at, item, thread, at],
                )? == 1;
                if !applied {
                    return Ok(None);
                }
                hand_over_in(conn, thread, next,None).map(Some)
            })
        })
    }

    /// The cap of `queue`: 1 until one is set.
    pub fn queue_cap(&self, queue: &str) -> Result<i64, StorageError> {
        self.with("read queue cap", |conn| {
            Ok(query_value(
                conn,
                "SELECT max FROM queue_caps WHERE queue = ?",
                params![queue],
            )?
            .unwrap_or(1))
        })
    }

    /// Sets the cap of `queue`; the schema refuses anything outside 1 to 8.
    pub fn set_queue_cap(&self, queue: &str, max: i64, set_by: &str) -> Result<(), StorageError> {
        self.with("set queue cap", |conn| {
            execute(
                conn,
                "INSERT INTO queue_caps (queue, max, set_by, updated_at) VALUES (?, ?, ?, ?) ON CONFLICT(queue) DO UPDATE SET max = excluded.max, set_by = excluded.set_by, updated_at = excluded.updated_at",
                params![queue, max, set_by, now()],
            )?;
            Ok(())
        })
    }

    /// The `queued` item that will start `project/slug`, if any.
    pub fn queued_slug(&self, project: &str, slug: &str) -> Result<Option<String>, StorageError> {
        self.with("read queued slug", |conn| {
            query_value(
                conn,
                "SELECT id FROM queued_starts WHERE state = 'queued' AND project = ? AND slug = ? ORDER BY created_at, rowid LIMIT 1",
                params![project, slug],
            )
        })
    }

    pub fn set_thread_plan(&self, id: &str) -> Result<(), StorageError> {
        self.with("set thread plan", |conn| {
            execute(
                conn,
                "UPDATE threads SET plan = 1 WHERE id = ?",
                params![id],
            )?;
            Ok(())
        })
    }

    pub fn set_budget_from(&self, id: &str, at: &str) -> Result<(), StorageError> {
        self.with("set thread budget start", |conn| {
            execute(
                conn,
                "UPDATE threads SET budget_from = ? WHERE id = ?",
                params![at, id],
            )?;
            Ok(())
        })
    }

    pub fn thread(&self, id: &str) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM threads WHERE id = ?",
                params![id],
                thread_row,
            )
        })
    }

    /// Top-level threads (an orphan worker included) of any kind but `discussion`, not resolved, created at or after `since`.
    pub fn progress_threads(&self, since: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read progress threads", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM threads WHERE (parent IS NULL OR ",
                    orphan!("threads"),
                    ") AND kind <> 'discussion' AND state <> 'resolved' AND created_at >= ? ORDER BY created_at, rowid"
                ),
                params![since],
                thread_row,
            )
        })
    }

    pub fn thread_label(&self, id: &str) -> Result<String, StorageError> {
        Ok(self.thread(id)?.map_or_else(
            || id.to_string(),
            |thread| format!("{}/{}", thread.project, thread.slug),
        ))
    }

    pub fn asker_label(&self, from: &QuestionFrom) -> Result<String, StorageError> {
        match from {
            QuestionFrom::Agent(name) => Ok(name.clone()),
            QuestionFrom::Thread(id) => self.thread_label(id),
        }
    }

    pub fn thread_by_ref(&self, reference: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        if let Some(thread) = self.thread(reference)? {
            return Ok(vec![thread]);
        }
        let (project, slug) = match reference.split_once('/') {
            Some((project, slug)) => (Some(project), slug),
            None => (None, reference),
        };
        self.with("read threads by slug", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE (state <> 'resolved' OR kept IS NOT NULL) AND slug = ? AND (? IS NULL OR project = ?) ORDER BY created_at, rowid",
                params![slug, project, project],
                thread_row,
            )
        })
    }

    pub fn resolved_threads_by_ref(
        &self,
        reference: &str,
    ) -> Result<Vec<ThreadRecord>, StorageError> {
        let (project, slug) = match reference.split_once('/') {
            Some((project, slug)) => (Some(project), slug),
            None => (None, reference),
        };
        self.with("read resolved thread by slug", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'resolved' AND slug = ? AND (? IS NULL OR project = ?) ORDER BY resolved_at DESC, rowid DESC",
                params![slug, project, project],
                thread_row,
            )
        })
    }

    /// `prepareThread(id, git)`: `git` is `(branch, base)` or none.
    pub fn prepare_thread(
        &self,
        id: &str,
        git: Option<(&str, &str)>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("prepare thread", |conn| {
            let at = now();
            execute(
                conn,
                "UPDATE threads SET branch = ?, base = ?, prepared_at = ?, updated_at = ? WHERE id = ?",
                params![git.map(|(branch, _)| branch), git.map(|(_, base)| base), at, at, id],
            )?;
            thread_by_id(conn, id)
        })
    }

    /// `setThreadState`: `state` is anything but `Resolved`
    /// (`resolve_thread` resolves).
    pub fn set_thread_state(
        &self,
        id: &str,
        state: ThreadState,
        fields: &ThreadFields,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("set thread state", |conn| {
            let at = now();
            execute(
                conn,
                // Another session drops the last one's note.
                "UPDATE threads SET state = ?1, session_id = coalesce(?2, session_id), note = CASE WHEN ?2 IS NULL OR session_id IS ?2 THEN note END, note_at = CASE WHEN ?2 IS NULL OR session_id IS ?2 THEN note_at END, error = ?3, updated_at = ?4, slept_at = CASE WHEN ?1 = 'sleeping' AND state <> 'sleeping' THEN ?4 ELSE slept_at END WHERE id = ?5",
                params![state, fields.session_id, fields.error, at, id],
            )?;
            thread_by_id(conn, id)
        })
    }

    pub fn live_threads(
        &self,
        project: Option<&str>,
        limit: i64,
    ) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read live threads", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM threads WHERE (state <> 'resolved' OR kept IS NOT NULL) AND (? IS NULL OR project = ?) ORDER BY state = 'resolved', created_at, rowid LIMIT ?",
                params![project, project, limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    pub fn recent_families(
        &self,
        since: &str,
        limit: i64,
    ) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read recent threads", |conn| {
            let rows = query_all(
                conn,
                "WITH recent AS (SELECT id, parent FROM threads WHERE state = 'resolved' AND resolved_at >= ?1) SELECT *, count(*) OVER () AS total FROM threads WHERE id IN (SELECT id FROM recent) OR id IN (SELECT parent FROM recent WHERE parent IS NOT NULL) OR parent IN (SELECT id FROM recent) OR parent IN (SELECT parent FROM recent WHERE parent IS NOT NULL) ORDER BY created_at, rowid LIMIT ?2",
                params![since, limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    pub fn resolved_threads(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read resolved threads", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM threads WHERE state = 'resolved' AND resolved_at > ? AND resolved_at <= ? ORDER BY resolved_at, rowid LIMIT ?",
                params![since, until, limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    pub(crate) fn cache_cleanup_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read cache cleanup threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE repo IS NOT NULL AND state IN ('sleeping', 'resolved', 'working', 'blocked', 'failed')",
                [],
                thread_row,
            )
        })
    }

    pub fn kept_threads(&self, limit: i64) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read kept threads", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM threads WHERE state = 'resolved' AND kept IS NOT NULL ORDER BY resolved_at, rowid LIMIT ?",
                params![limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    /// `resolveThread`: `None` when the thread is unknown, starting or
    /// already resolved.
    pub fn resolve_thread(
        &self,
        id: &str,
        resolved: &Resolved,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("resolve thread", |conn| {
            transaction(conn, false, || {
                let at = now();
                let done = execute(
                    conn,
                    "UPDATE threads SET state = 'resolved', session_id = NULL, error = NULL, resolution = ?, resolved_at = ?, resolved_head = ?, kept = ?, updated_at = ? WHERE id = ? AND state NOT IN ('starting', 'resolved')",
                    params![resolved.resolution, at, resolved.head, resolved.kept, at, id],
                )?;
                if done == 0 {
                    return Ok(None);
                }
                execute(
                    conn,
                    "UPDATE questions SET status = 'withdrawn' WHERE from_thread = ? AND status = 'open'",
                    params![id],
                )?;
                execute(
                    conn,
                    "UPDATE asks SET status = 'expired' WHERE to_agent = ? AND status = 'open'",
                    params![format!("{THREAD_ASK}{id}")],
                )?;
                execute(
                    conn,
                    "UPDATE deferred_handovers SET state = 'cancelled', error = ?, updated_at = ? WHERE thread = ? AND state = 'waiting'",
                    params![THREAD_RESOLVED, at, id],
                )?;
                Ok(Some(thread_by_id(conn, id)?))
            })
        })
    }

    pub fn set_thread_branch(&self, id: &str, branch: &str) -> Result<(), StorageError> {
        self.with("set thread branch", |conn| {
            execute(
                conn,
                "UPDATE threads SET branch = ?, updated_at = ? WHERE id = ?",
                params![branch, now(), id],
            )?;
            Ok(())
        })
    }

    pub fn set_thread_kept(
        &self,
        id: &str,
        kept: Option<&str>,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("set thread kept", |conn| {
            let done = execute(
                conn,
                "UPDATE threads SET kept = ?, updated_at = ? WHERE id = ? AND state = 'resolved'",
                params![kept, now(), id],
            )?;
            if done == 0 {
                Ok(None)
            } else {
                Ok(Some(thread_by_id(conn, id)?))
            }
        })
    }

    /// Records a failed cleanup of a kept worktree: the attempts so far and
    /// when to try again, `None` once it is given up.
    pub fn kept_retry(
        &self,
        id: &str,
        attempts: i64,
        retry_at: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("set kept retry", |conn| {
            execute(
                conn,
                "UPDATE threads SET kept_attempts = ?, kept_retry_at = ? WHERE id = ? AND state = 'resolved'",
                params![attempts, retry_at, id],
            )?;
            Ok(())
        })
    }

    pub fn kept_to_clean(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read kept threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'resolved' AND kept IS NOT NULL AND decider_at IS NULL ORDER BY resolved_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn starting_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read starting threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'starting' ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// `prThreads`: live threads with a branch.
    pub fn pr_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read PR threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE branch IS NOT NULL AND state IN ('working', 'blocked', 'sleeping') ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn set_thread_pr(
        &self,
        id: &str,
        pr: Option<&ThreadPr>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("set thread PR", |conn| {
            let at = now();
            let passed = pr.is_some_and(|pr| {
                pr.state == PrState::Open
                    && pr.waiting.as_deref() != Some("checks running")
                    && pr.waiting.as_deref() != Some("checks failed")
            });
            execute(
                conn,
                "UPDATE threads SET pr_number = ?, pr_url = ?, pr_state = ?, pr_waiting = ?, updated_at = ?, checks_passed_at = CASE WHEN ? THEN ? ELSE checks_passed_at END WHERE id = ?",
                params![
                    pr.map(|pr| pr.number),
                    pr.map(|pr| pr.url.as_str()),
                    pr.map(|pr| pr.state),
                    pr.and_then(|pr| pr.waiting.as_deref()),
                    at,
                    i64::from(passed),
                    at,
                    id,
                ],
            )?;
            thread_by_id(conn, id)
        })
    }

    pub fn set_thread_ready(&self, id: &str, head: Option<&str>) -> Result<(), StorageError> {
        self.with("set thread ready", |conn| {
            execute(
                conn,
                "UPDATE threads SET pr_ready = ? WHERE id = ? AND pr_ready IS NOT ?",
                params![head, id, head],
            )?;
            Ok(())
        })
    }

    pub fn open_children(&self, parent: &str) -> Result<i64, StorageError> {
        self.with("count open children", |conn| {
            let open: Option<i64> = query_value(
                conn,
                "SELECT count(*) AS open FROM threads t WHERE t.parent = ? AND (t.state NOT IN ('resolved', 'failed') OR (t.state = 'failed' AND EXISTS (SELECT 1 FROM sessions s WHERE s.thread = t.id AND s.ended_at IS NULL)))",
                params![parent],
            )?;
            Ok(open.unwrap_or(0))
        })
    }

    /// Each specialist with the repos it lists, lowercased.
    pub fn set_specialists(&self, roster: impl IntoIterator<Item = (String, Vec<String>)>) {
        *self.specialists.borrow_mut() = roster.into_iter().collect();
    }

    /// The live rules that start a worker on a PR event.
    pub fn set_live_starts(&self, rules: impl IntoIterator<Item = LiveStart>) {
        *self.live_starts.borrow_mut() = rules.into_iter().collect();
    }

    /// A live start rule takes this PR event: same kind and repo, a trusted
    /// wake for feedback, raised after the rule began, and the rule has not
    /// failed on it. A failed start leaves the event to the specialist.
    fn live_start_covers(&self, event: &OwnerEvent) -> Result<bool, StorageError> {
        let repo = event.text("repo").to_lowercase();
        let rules: Vec<String> = self
            .live_starts
            .borrow()
            .iter()
            .filter(|rule| {
                rule.kind == event.kind
                    && (rule.repos.is_empty() || rule.repos.contains(&repo))
                    && (event.kind != EventKind::Feedback || event.has_trusted_wake())
            })
            .map(|rule| rule.name.clone())
            .collect();
        for name in rules {
            let covered = self.with("read live start rule", |conn| {
                let since: Option<String> = query_value(
                    conn,
                    "SELECT since FROM automation_rules WHERE name = ?",
                    params![name],
                )?;
                Ok(since.is_some_and(|since| event.created_at >= since)
                    && !exists(
                        conn,
                        "SELECT 1 FROM automation_runs WHERE automation = ? AND event = ? AND outcome = 'failed'",
                        params![name, event.id],
                    )?)
            })?;
            if covered {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A source the daemon polls, expected from `since` (ms).
    pub fn expect_source(&self, name: &str, since: i64) {
        self.reads
            .borrow_mut()
            .entry(name.to_string())
            .or_insert((since, None));
    }

    /// A source was read at `at` (ms).
    pub fn note_read(&self, name: &str, at: i64) {
        let mut reads = self.reads.borrow_mut();
        let entry = reads.entry(name.to_string()).or_insert((at, None));
        entry.1 = Some(at);
    }

    /// A source with nothing to poll: no freshness to show until it reads again.
    pub fn forget_source(&self, name: &str) {
        self.reads.borrow_mut().remove(name);
    }

    /// Each expected source with when it was expected and last read, by name.
    pub fn source_reads(&self) -> Vec<(String, i64, Option<i64>)> {
        self.reads
            .borrow()
            .iter()
            .map(|(name, (since, read))| (name.clone(), *since, *read))
            .collect()
    }

    pub fn is_specialist(&self, agent: &str) -> bool {
        self.specialists.borrow().contains_key(agent)
    }

    /// The specialist that lists `repo` (`owner/name`, any case), the first
    /// by name.
    pub fn repo_specialist(&self, repo: &str) -> Option<String> {
        let repo = repo.to_lowercase();
        self.specialists
            .borrow()
            .iter()
            .find(|(_, repos)| repos.contains(&repo))
            .map(|(agent, _)| agent.clone())
    }

    /// The specialist an open event wakes: a PR event with no thread on a
    /// repo it lists (the first by name) that no live start rule takes, or a
    /// failed thread one of its sessions started.
    pub fn event_specialist(&self, event: &OwnerEvent) -> Result<Option<String>, StorageError> {
        match event.kind {
            EventKind::Feedback | EventKind::Red | EventKind::Conflict
                if event.thread.is_none() =>
            {
                let Some(owner) = self.specialist_pr_owner(event)? else {
                    return Ok(None);
                };
                if owner.covered_by_live_sibling() {
                    Ok(None)
                } else if owner.tick.is_some() {
                    Ok(owner.agent)
                } else if self.live_start_covers(event)? {
                    Ok(None)
                } else {
                    Ok(self.repo_specialist(event.text("repo")))
                }
            }
            EventKind::Thread => match self.thread(&event.subject)? {
                Some(thread) => self.specialist_of(&thread),
                None => Ok(None),
            },
            _ => Ok(None),
        }
    }

    /// The specialist whose session started `thread`, if one did.
    pub fn specialist_of(&self, thread: &ThreadRecord) -> Result<Option<String>, StorageError> {
        Ok(self
            .session(&thread.created_by)?
            .and_then(|session| session.agent)
            .filter(|agent| self.is_specialist(agent)))
    }

    /// The newest `limit` threads the sessions of `agent` started after
    /// `since`, oldest first.
    pub fn threads_started_by(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read threads started by agent", |conn| {
            let mut threads = query_all(
                conn,
                "SELECT * FROM threads WHERE created_by IN (SELECT id FROM sessions WHERE agent = ?) AND created_at > ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, since, limit],
                thread_row,
            )?;
            threads.reverse();
            Ok(threads)
        })
    }

    pub fn thread_children(&self, parent: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read thread children", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE parent = ? ORDER BY created_at, rowid",
                params![parent],
                thread_row,
            )
        })
    }

    pub fn newest_thread(
        &self,
        project: &str,
        slug: &str,
        since: &str,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read newest thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM threads WHERE project = ? AND slug = ? AND created_at >= ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![project, slug, since],
                thread_row,
            )
        })
    }

    /// The newest top-level, non-discussion thread of `slug` in any project
    /// since `since`.
    pub fn newest_thread_anywhere(
        &self,
        slug: &str,
        since: &str,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read newest thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM threads WHERE slug = ? AND parent IS NULL AND COALESCE(kind, '') <> 'discussion' AND created_at >= ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![slug, since],
                thread_row,
            )
        })
    }

    /// Whether `thread` has a coordinator that is neither resolved nor failed.
    pub fn has_open_coordinator(&self, thread: &ThreadRecord) -> Result<bool, StorageError> {
        Ok(match thread.parent.as_deref() {
            Some(parent) => self.thread(parent)?.is_some_and(|parent| {
                !matches!(parent.state, ThreadState::Resolved | ThreadState::Failed)
            }),
            None => false,
        })
    }

    /// An open worker whose coordinator is resolved, failed or gone: it is
    /// treated as a top-level thread.
    pub fn is_orphan(&self, thread: &ThreadRecord) -> Result<bool, StorageError> {
        Ok(thread.parent.is_some()
            && !matches!(thread.state, ThreadState::Resolved | ThreadState::Failed)
            && !self.has_open_coordinator(thread)?)
    }

    pub fn child_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read child threads", |conn| {
            query_all(
                conn,
                "SELECT t.* FROM threads t JOIN threads p ON p.id = t.parent WHERE p.state NOT IN ('resolved', 'failed') ORDER BY t.created_at, t.rowid",
                [],
                thread_row,
            )
        })
    }

    /// One transaction: the thread's next harness, model, effort and step,
    /// the session still to end, and the wake that starts the next session.
    pub fn hand_over(&self, id: &str, next: &Handover) -> Result<ThreadRecord, StorageError> {
        self.hand_over_for_retry(id, next, None)
    }

    pub(crate) fn hand_over_for_retry(
        &self,
        id: &str,
        next: &Handover,
        own_event: Option<&str>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("hand over thread", |conn| {
            transaction(conn, true, || hand_over_in(conn, id, next, own_event))
        })
    }

    /// A thread's kind and profile after `fleet.toml` changed under it;
    /// `reset` drops the model and effort chosen for another kind.
    pub fn set_thread_profile(
        &self,
        id: &str,
        harness: Option<HarnessKind>,
        profile: Option<&str>,
        reset: bool,
    ) -> Result<(), StorageError> {
        self.with("set thread profile", |conn| {
            execute(
                conn,
                "UPDATE threads SET model = CASE WHEN ?4 THEN NULL ELSE model END, effort = CASE WHEN ?4 THEN NULL ELSE effort END, harness = ?1, profile = ?2 WHERE id = ?3",
                params![harness.map(HarnessKind::as_str), profile, id, reset],
            )?;
            Ok(())
        })
    }

    /// When the usage limit a thread's last turn stopped on resets; none
    /// once its resume wake is recorded.
    pub fn set_limited_until(&self, id: &str, until: Option<&str>) -> Result<(), StorageError> {
        self.with("set limited until", |conn| {
            execute(
                conn,
                "UPDATE threads SET limited_until = ? WHERE id = ?",
                params![until, id],
            )?;
            Ok(())
        })
    }

    /// The progress line of a thread and when it was written; none clears both.
    pub fn set_thread_note(
        &self,
        id: &str,
        note: Option<(&str, &str)>,
    ) -> Result<(), StorageError> {
        self.with("set thread note", |conn| {
            execute(
                conn,
                "UPDATE threads SET note = ?, note_at = ? WHERE id = ?",
                params![note.map(|(text, _)| text), note.map(|(_, at)| at), id],
            )?;
            Ok(())
        })
    }

    pub fn clear_handover(&self, id: &str) -> Result<(), StorageError> {
        self.with("clear handover", |conn| {
            execute(
                conn,
                "UPDATE threads SET handover_from = NULL WHERE id = ?",
                params![id],
            )?;
            Ok(())
        })
    }

    /// Threads whose handover has a session still to end.
    pub fn handing_over(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read handovers", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE handover_from IS NOT NULL ORDER BY updated_at",
                [],
                thread_row,
            )
        })
    }

    pub fn set_thread_reported(&self, id: &str, reported: &str) -> Result<(), StorageError> {
        self.with("set thread reported", |conn| {
            execute(
                conn,
                "UPDATE threads SET reported = ? WHERE id = ?",
                params![reported, id],
            )?;
            Ok(())
        })
    }

    /// Records why the chief resolved a thread.
    pub fn set_resolve_reason(&self, id: &str, reason: &str) -> Result<(), StorageError> {
        self.with("set resolve reason", |conn| {
            execute(
                conn,
                "UPDATE threads SET resolve_reason = ? WHERE id = ?",
                params![reason, id],
            )?;
            Ok(())
        })
    }

    /// Records what a thread says proves it is done.
    pub fn set_done_evidence(&self, id: &str, evidence: &str) -> Result<(), StorageError> {
        self.with("set done evidence", |conn| {
            execute(
                conn,
                "UPDATE threads SET done_evidence = ? WHERE id = ?",
                params![evidence, id],
            )?;
            Ok(())
        })
    }

    pub fn mark_thread_done(&self, id: &str, at: &str) -> Result<bool, StorageError> {
        self.with("mark thread done", |conn| {
            Ok(execute(
                conn,
                "UPDATE threads SET done_at = ?, updated_at = ? WHERE id = ? AND kind = 'discussion' AND state IN ('working', 'blocked') AND done_at IS NULL",
                params![at, at, id],
            )? == 1)
        })
    }

    pub fn done_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read done threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE done_at IS NOT NULL AND state IN ('working', 'blocked') ORDER BY done_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// `prune(before)`: deletes what finished before the cut, in one
    /// immediate transaction, and counts it.
    pub fn prune(&self, before: &str) -> Result<PruneCounts, StorageError> {
        self.with("prune", |conn| {
            transaction(conn, true, || {
                let run = |sql: &str| -> Res<i64> {
                    Ok(i64::try_from(execute(conn, sql, params![before])?).unwrap_or(i64::MAX))
                };
                let gone = "SELECT id FROM threads WHERE state = 'resolved' AND kept IS NULL AND resolved_at < ?";
                let (threads, wakes, source_asks) = thread_prune::delete_thread_rows(conn, gone, &before)?;
                let questions = run(
                    "DELETE FROM questions WHERE status <> 'open' AND created_at < ?
                     AND (from_thread IS NULL AND chain NOT LIKE 'breaker:%' OR from_thread NOT IN (SELECT id FROM threads))
                     AND id NOT IN (SELECT question_id FROM wakes WHERE question_id IS NOT NULL)
                     AND id NOT IN (SELECT question FROM tickets WHERE state = 'asking' AND question IS NOT NULL)
                     AND (project IS NULL OR session_id IS NOT NULL OR from_agent IS NULL OR status <> 'answered' OR answer_key IS NOT 'go'
                          OR NOT EXISTS (
                              SELECT 1 FROM tickets t
                              WHERE t.project = questions.project
                                AND 'ticket:' || t.identifier = questions.chain
                                AND t.state NOT IN ('skipped', 'done', 'stopped')
                          ))",
                )?;
                let asks = source_asks + run("DELETE FROM asks WHERE status <> 'open' AND created_at < ?")?;
                let proposals = run("DELETE FROM proposals WHERE status IN ('rejected', 'expired', 'done', 'failed') AND created_at < ?")?;
                let ticks = i64::try_from(execute(
                    conn,
                    "DELETE FROM ticks WHERE id IN (SELECT id FROM (SELECT id, outcome, ended_at, row_number() OVER (PARTITION BY agent, trigger ORDER BY admitted_at DESC, rowid DESC) AS n FROM ticks) WHERE n > ? AND outcome IS NOT NULL AND ended_at < ?) AND id NOT IN (SELECT tick FROM owner_events WHERE tick IS NOT NULL AND closed_at IS NULL AND kind IN ('red','feedback','conflict'))",
                    params![KEPT_TICKS, before],
                )?)
                .unwrap_or(i64::MAX);
                run(&format!("DELETE FROM slack_posts WHERE kind <> 'ready' AND closed_at < ? AND NOT (kind = 'review' AND item IN (SELECT thread FROM slack_reviews WHERE reaction = 'pending')) AND NOT (kind = 'event' AND item IN (SELECT id FROM owner_events WHERE {ROUTINE_REPORT}))"))?;
                run("DELETE FROM slack_posts WHERE kind = 'ready' AND closed_at < ? AND thread NOT IN (SELECT id FROM threads)")?;
                run("DELETE FROM slack_notification_routes WHERE created_at < ? AND NOT EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind=slack_notification_routes.kind AND p.item=slack_notification_routes.item AND p.generation=slack_notification_routes.generation) AND NOT EXISTS (SELECT 1 FROM slack_sending s WHERE s.kind=slack_notification_routes.kind AND s.item=slack_notification_routes.item AND s.generation=slack_notification_routes.generation)")?;
                run("DELETE FROM slack_reviews WHERE reacted_at < ? AND thread NOT IN (SELECT id FROM threads WHERE state <> 'resolved') AND NOT EXISTS (SELECT 1 FROM slack_review_sources s JOIN slack_reviews pending ON pending.channel = s.channel AND s.ts IN (pending.request_ts, pending.root_ts) WHERE s.thread = slack_reviews.thread AND pending.reaction = 'pending')")?;
                execute(
                    conn,
                    "DELETE FROM slack_digest WHERE posted_at < ? AND NOT (kind = 'event' AND item IN (SELECT id FROM owner_events WHERE closed_at IS NULL))",
                    params![iso_string(now_ms() - DIGEST_KEPT_MS)],
                )?;
                run("DELETE FROM journal WHERE at < ?")?;
                run("DELETE FROM review_followups WHERE state = 'closed' AND updated_at < ?")?;
                run("DELETE FROM slack_inbox WHERE state IN ('done', 'interrupted') AND created_at < ? AND NOT (kind = 'chief' AND target IS NOT NULL AND ts = (SELECT max(ts) FROM slack_inbox AS mark WHERE mark.channel = slack_inbox.channel AND mark.kind = 'chief' AND mark.target IS NOT NULL AND coalesce(mark.thread_ts, mark.ts) = coalesce(slack_inbox.thread_ts, slack_inbox.ts)))")?;
                run(&format!("DELETE FROM owner_events WHERE closed_at < ? AND id NOT IN (SELECT item FROM slack_posts WHERE kind = 'event') AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed')) AND NOT (kind IN ('red','feedback','conflict') AND thread IS NOT NULL AND thread IN (SELECT id FROM threads WHERE state IN ('starting','working','blocked','sleeping'))) AND NOT (kind IN ('red','feedback','conflict') AND tick IS NOT NULL AND tick IN (SELECT id FROM ticks WHERE ended_at IS NULL AND trigger='events')) AND NOT ({ROUTINE_REPORT})"))?;
                run(&format!("DELETE FROM slack_posts WHERE kind = 'event' AND item IN ({ROUTINE_GONE})"))?;
                run(&format!("DELETE FROM owner_events WHERE id IN ({ROUTINE_GONE})"))?;
                let reviews = run("DELETE FROM reviews WHERE state <> 'running' AND coalesce(ended_at, seen_at) < ? AND rowid <> (SELECT max(rowid) FROM reviews AS last WHERE last.repo = reviews.repo AND last.number = reviews.number)")?;
                let briefs = run("DELETE FROM briefs WHERE created_at < ? AND id <> (SELECT id FROM briefs ORDER BY created_at DESC, rowid DESC LIMIT 1)")?;
                run("DELETE FROM queued_starts WHERE state IN ('failed', 'cancelled') AND updated_at < ?")?;
                run("DELETE FROM deferred_handovers WHERE state <> 'waiting' AND updated_at < ?")?;
                let sessions = run(&format!("DELETE FROM sessions WHERE ended_at IS NOT NULL AND ended_at < ? AND (thread IS NULL OR thread NOT IN (SELECT id FROM threads)) AND coalesce(chain, '') NOT IN (SELECT '{ADVERSARY_CHAIN}' || id FROM threads) {}", thread_prune::SESSION_REFERENCES))?;
                let runs = run("DELETE FROM daemon_runs WHERE ended_at IS NOT NULL AND ended_at < ? AND id NOT IN (SELECT run_id FROM sessions) AND id < (SELECT max(id) - 1 FROM daemon_runs)")?;
                execute(conn, "DELETE FROM health_buckets WHERE hour + 3600000 <= ?", params![parse_ms(before).unwrap_or(i64::MIN)])?;
                Ok(PruneCounts {
                    threads,
                    wakes,
                    questions,
                    asks,
                    proposals,
                    ticks,
                    reviews,
                    briefs,
                    sessions,
                    runs,
                })
            })
        })
    }

    /// Records a post Slack accepted; false when its `(kind, item, generation)`
    /// or `(channel, ts)` is already tracked.
    pub fn insert_slack_post(&self, post: &NewSlackPost) -> Result<bool, StorageError> {
        self.with("insert slack post", |conn| {
            transaction(conn, true, || {
                let inserted = execute(
                    conn,
                    "INSERT OR IGNORE INTO slack_posts (channel, ts, kind, item, thread, generation, posted_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    params![
                        post.channel,
                        post.ts,
                        post.kind,
                        post.item,
                        post.thread,
                        post.generation,
                        post.posted_at
                    ],
                )? == 1;
                execute(
                    conn,
                    "DELETE FROM slack_sending WHERE kind = ? AND item = ? AND generation = ?",
                    params![post.kind, post.item, post.generation],
                )?;
                Ok(inserted)
            })
        })
    }

    pub fn slack_notification_route(
        &self,
        item: &str,
    ) -> Result<Option<SlackNotificationRoute>, StorageError> {
        self.with("read notification route", |conn| query_one(conn,
            "SELECT channel, subject, root_ts, created_at FROM slack_notification_routes WHERE kind='event' AND item=? AND generation=''",
            params![item], |row| Ok(SlackNotificationRoute { channel: row.get(0)?, subject: row.get(1)?, root_ts: row.get(2)?, created_at: row.get(3)? })))
    }

    pub fn slack_notification_parent(
        &self,
        channel: &str,
        subject: &str,
        since: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read notification parent", |conn| query_value(conn,
            "SELECT p.ts FROM slack_notification_routes r JOIN slack_posts p ON p.kind=r.kind AND p.item=r.item AND p.generation=r.generation AND p.channel=r.channel WHERE r.channel=? AND r.subject=? AND r.root_ts IS NULL AND r.retired=0 AND r.created_at>=? ORDER BY r.created_at, p.ts LIMIT 1",
            params![channel, subject, since]))
    }

    pub fn retire_slack_notification_root(
        &self,
        channel: &str,
        root: &str,
    ) -> Result<(), StorageError> {
        self.with("retire notification root", |conn| {
            execute(conn, "UPDATE slack_notification_routes SET retired=1 WHERE channel=? AND root_ts IS NULL AND EXISTS (SELECT 1 FROM slack_posts p WHERE p.channel=? AND p.ts=? AND p.kind=slack_notification_routes.kind AND p.item=slack_notification_routes.item AND p.generation=slack_notification_routes.generation)",params![channel,channel,root])?;
            Ok(())
        })
    }

    pub fn slack_notification_root_pending(
        &self,
        channel: &str,
        subject: &str,
        since: &str,
    ) -> Result<bool, StorageError> {
        self.with("read pending notification root", |conn| exists(conn,
            "SELECT r.item FROM slack_notification_routes r JOIN slack_sending s ON s.kind=r.kind AND s.item=r.item AND s.generation=r.generation AND s.channel=r.channel WHERE r.channel=? AND r.subject=? AND r.root_ts IS NULL AND s.started_at>?",
            params![channel, subject, since]))
    }

    pub fn begin_slack_notification_sending(
        &self,
        item: &str,
        route: &SlackNotificationRoute,
    ) -> Result<(), StorageError> {
        self.with("claim notification route", |conn| transaction(conn, true, || {
            if exists(conn, "SELECT item FROM slack_sending WHERE kind='event' AND item=? AND generation=''", params![item])? { return Ok(()); }
            execute(conn, "INSERT INTO slack_notification_routes (kind,item,generation,channel,subject,root_ts,created_at) VALUES ('event',?,'',?,?,?,?) ON CONFLICT(kind,item,generation) DO UPDATE SET channel=excluded.channel,subject=excluded.subject,root_ts=excluded.root_ts,created_at=excluded.created_at", params![item,route.channel,route.subject,route.root_ts,route.created_at])?;
            execute(conn, "INSERT INTO slack_sending (kind,item,generation,channel,started_at) VALUES ('event',?,'',?,?)", params![item,route.channel,route.created_at])?;
            Ok(())
        }))
    }

    pub fn slack_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<Option<SlackSending>, StorageError> {
        self.with("read slack sending", |conn| {
            query_one(
                conn,
                "SELECT channel, started_at FROM slack_sending WHERE kind = ? AND item = ? AND generation = ?",
                params![kind, item, generation],
                |row| {
                    Ok(SlackSending {
                        channel: row.get(0)?,
                        started_at: row.get(1)?,
                    })
                },
            )
        })
    }

    /// Slack time of the post recorded last in `channel` (highest `rowid`, no date compared).
    pub fn last_slack_post_ts(&self, channel: &str) -> Result<Option<String>, StorageError> {
        self.with("read last slack post", |conn| {
            query_one(
                conn,
                "SELECT ts FROM slack_posts WHERE channel = ? ORDER BY rowid DESC LIMIT 1",
                params![channel],
                |row| row.get(0),
            )
        })
    }

    pub fn slack_sending_keys(&self) -> Result<Vec<(SlackKind, String, String)>, StorageError> {
        self.with("read slack sending keys", |conn| {
            let mut statement = conn.prepare_cached(
                "SELECT kind, item, generation FROM slack_sending ORDER BY started_at, item",
            )?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub fn begin_slack_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
        channel: &str,
        started_at: &str,
    ) -> Result<(), StorageError> {
        self.with("begin slack sending", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_sending (kind, item, generation, channel, started_at) VALUES (?, ?, ?, ?, ?)",
                params![kind, item, generation, channel, started_at],
            )?;
            Ok(())
        })
    }

    pub fn end_slack_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<(), StorageError> {
        self.with("end slack sending", |conn| {
            execute(
                conn,
                "DELETE FROM slack_sending WHERE kind = ? AND item = ? AND generation = ?",
                params![kind, item, generation],
            )?;
            Ok(())
        })
    }

    pub fn slack_watch(&self) -> Result<Option<SlackWatch>, StorageError> {
        self.with("read slack watch", |conn| {
            query_one(
                conn,
                "SELECT channel, message_id, post_at FROM slack_watch WHERE id = 1",
                [],
                |row| {
                    Ok(SlackWatch {
                        channel: row.get(0)?,
                        message_id: row.get(1)?,
                        post_at: row.get(2)?,
                    })
                },
            )
        })
    }

    pub fn set_slack_watch(&self, watch: &SlackWatch) -> Result<(), StorageError> {
        self.with("set slack watch", |conn| {
            execute(
                conn,
                "INSERT OR REPLACE INTO slack_watch (id, channel, message_id, post_at) VALUES (1, ?, ?, ?)",
                params![watch.channel, watch.message_id, watch.post_at],
            )?;
            Ok(())
        })
    }

    pub fn clear_slack_watch(&self) -> Result<(), StorageError> {
        self.with("clear slack watch", |conn| {
            execute(conn, "DELETE FROM slack_watch WHERE id = 1", [])?;
            Ok(())
        })
    }

    pub fn slack_post(&self, channel: &str, ts: &str) -> Result<Option<SlackPost>, StorageError> {
        self.with("read slack post", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_posts WHERE channel = ? AND ts = ?",
                params![channel, ts],
                slack_post_row,
            )
        })
    }

    pub fn slack_post_of(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<Option<SlackPost>, StorageError> {
        self.with("read slack post of item", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_posts WHERE kind = ? AND item = ? AND generation = ?",
                params![kind, item, generation],
                slack_post_row,
            )
        })
    }

    /// The `(kind, item, generation)` of every tracked post.
    pub fn slack_post_keys(&self) -> Result<HashSet<(SlackKind, String, String)>, StorageError> {
        self.with("read slack post keys", |conn| {
            let mut statement =
                conn.prepare_cached("SELECT kind, item, generation FROM slack_posts")?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
        })
    }

    pub fn capture_digest(
        &self,
        kind: &str,
        item: &str,
        generation: &str,
        line: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("capture digest line", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_digest (kind, item, generation, line, captured_at) VALUES (?, ?, ?, ?, ?)",
                params![kind, item, generation, line, at],
            )?;
            Ok(())
        })
    }

    pub fn digest_pending(&self) -> Result<Vec<DigestLine>, StorageError> {
        self.with("read pending digest lines", |conn| {
            query_all(
                conn,
                "SELECT kind, item, generation, line, captured_at FROM slack_digest WHERE posted_at IS NULL ORDER BY captured_at, rowid",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
        })
    }

    pub fn digest_posted_since(&self, at: &str) -> Result<bool, StorageError> {
        self.with("read digest posts", |conn| {
            exists(
                conn,
                "SELECT 1 FROM slack_digest WHERE posted_at >= ?",
                params![at],
            )
        })
    }

    pub fn mark_digest_posted(&self, captured_until: &str, at: &str) -> Result<(), StorageError> {
        self.with("mark digest lines posted", |conn| {
            execute(
                conn,
                "UPDATE slack_digest SET posted_at = ? WHERE posted_at IS NULL AND captured_at <= ?",
                params![at, captured_until],
            )?;
            Ok(())
        })
    }

    /// Posts still open, behind their `rev`, or with an update of unknown
    /// result, oldest first.
    pub fn slack_posts_to_check(&self) -> Result<Vec<SlackPost>, StorageError> {
        self.with("read slack posts to check", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_posts WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL ORDER BY posted_at, ts",
                [],
                slack_post_row,
            )
        })
    }

    /// Sets `mode` and bumps `rev` when `rev` is still `from_rev`; the new
    /// `rev`, or `None` when the post moved on.
    pub fn slack_set_mode(
        &self,
        channel: &str,
        ts: &str,
        from_rev: i64,
        mode: SlackMode,
    ) -> Result<Option<i64>, StorageError> {
        self.with("set slack mode", |conn| {
            query_value(
                conn,
                "UPDATE slack_posts SET mode = ?, rev = rev + 1 WHERE channel = ? AND ts = ? AND rev = ? AND closed_at IS NULL RETURNING rev",
                params![mode, channel, ts, from_rev],
            )
        })
    }

    /// An update at `rev` was confirmed, sent at `sent_at`: `rendered_rev`
    /// never goes back, `unsure_at` clears only when the update was sent over
    /// 60 s after it, and `closed_at` is kept once set.
    pub fn slack_mark_rendered(
        &self,
        channel: &str,
        ts: &str,
        rev: i64,
        sent_at: &str,
        closed_at: Option<&str>,
    ) -> Result<(), StorageError> {
        let settled = parse_ms(sent_at).map_or_else(String::new, |ms| iso_string(ms - 60_000));
        self.with("mark slack post rendered", |conn| {
            execute(
                conn,
                "UPDATE slack_posts SET rendered_rev = max(rendered_rev, ?), closed_at = coalesce(closed_at, ?), unsure_at = CASE WHEN unsure_at IS NOT NULL AND unsure_at < ? THEN NULL ELSE unsure_at END WHERE channel = ? AND ts = ?",
                params![rev, closed_at, settled, channel, ts],
            )?;
            Ok(())
        })
    }

    pub fn watched_repos(&self) -> Result<HashSet<String>, StorageError> {
        self.with("read watched repos", |conn| {
            let mut statement = conn.prepare_cached("SELECT repo FROM watched_repos")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<HashSet<String>>>()?)
        })
    }

    pub fn owner_prs(&self) -> Result<Vec<OwnerPr>, StorageError> {
        self.with("read owner prs", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_prs ORDER BY repo, number",
                [],
                owner_pr_row,
            )
        })
    }

    pub fn owner_pr(&self, repo: &str, number: i64) -> Result<Option<OwnerPr>, StorageError> {
        self.with("read owner pr", |conn| {
            query_one(
                conn,
                "SELECT * FROM owner_prs WHERE repo = ? AND number = ?",
                params![repo, number],
                owner_pr_row,
            )
        })
    }

    pub fn apply_events(
        &self,
        changes: &EventChanges,
        at: &str,
    ) -> Result<Vec<String>, StorageError> {
        self.with("apply owner events", |conn| {
            transaction(conn, true, || {
                for repo in &changes.repos {
                    execute(
                        conn,
                        "INSERT OR IGNORE INTO watched_repos (repo, since) VALUES (?, ?)",
                        params![repo, at],
                    )?;
                }
                for pr in &changes.prs {
                    execute(
                        conn,
                        "INSERT OR REPLACE INTO owner_prs (repo, number, url, title, draft, ready, red, conflict, seen, review) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        params![
                            pr.repo,
                            pr.number,
                            pr.url,
                            pr.title,
                            pr.draft,
                            pr.ready,
                            pr.red,
                            pr.conflict,
                            json_text(&pr.seen)?,
                            json_text(&pr.review)?
                        ],
                    )?;
                }
                for (repo, number) in &changes.gone {
                    execute(
                        conn,
                        "DELETE FROM owner_prs WHERE repo = ? AND number = ?",
                        params![repo, number],
                    )?;
                }
                for (id, outcome) in &changes.closes {
                    if execute(
                        conn,
                        "UPDATE owner_events SET closed_at = ?, outcome = ? WHERE id = ? AND closed_at IS NULL",
                        params![at, outcome, id],
                    )? > 0
                    {
                        execute(conn, BUMP_EVENT_POSTS, params![id])?;
                    }
                }
                for id in &changes.bumps {
                    execute(conn, BUMP_EVENT_POSTS, params![id])?;
                }
                for (id, thread) in &changes.threads {
                    if execute(
                        conn,
                        "UPDATE owner_events SET thread = ? WHERE id = ? AND closed_at IS NULL AND thread IS NULL",
                        params![thread, id],
                    )? > 0
                    {
                        execute(conn, BUMP_EVENT_POSTS, params![id])?;
                    }
                }
                let mut added = Vec::new();
                for event in &changes.events {
                    let id = crate::ids::ulid(parse_ms(at).unwrap_or_else(now_ms));
                    if execute(
                        conn,
                        "INSERT OR IGNORE INTO owner_events (id, kind, subject, body, thread, created_at, closed_at) SELECT ?1, ?2, ?3, ?4, ?5, ?6, CASE WHEN ?2 IN ('ended', 'approved') THEN ?6 END WHERE ?2 <> 'ended' OR EXISTS (SELECT 1 FROM owner_events WHERE subject = ?3 AND kind <> 'ended')",
                        params![
                            id,
                            event.kind,
                            event.subject,
                            json_text(&event.body)?,
                            event.thread,
                            at
                        ],
                    )? > 0
                    {
                        added.push(id);
                    }
                }
                Ok(added)
            })
        })
    }

    pub fn event(&self, id: &str) -> Result<Option<OwnerEvent>, StorageError> {
        self.with("read owner event", |conn| {
            query_one(
                conn,
                "SELECT * FROM owner_events WHERE id = ?",
                params![id],
                event_row,
            )
        })
    }

    /// Closed feedback still needs admission when a breaker held it before a push.
    pub fn unbridged_pr_feedback(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read unbridged PR feedback", |conn| {
            query_all(conn, "SELECT e.* FROM owner_events e JOIN owner_prs p ON p.repo = json_extract(e.body, '$.repo') AND p.number = json_extract(e.body, '$.number') WHERE e.kind = 'feedback' AND e.thread IS NOT NULL AND json_array_length(e.body, '$.wakes') > 0 AND NOT EXISTS (SELECT 1 FROM json_each(p.seen) WHERE value = 'woke:' || e.id) ORDER BY e.created_at, e.rowid", [], event_row)
        })
    }

    pub fn mark_pr_feedback_bridged(&self, event: &OwnerEvent) -> Result<(), StorageError> {
        self.with("mark PR feedback bridged", |conn| {
            execute(conn, "UPDATE owner_prs SET seen = json_insert(seen, '$[#]', ?) WHERE repo = ? AND number = ? AND NOT EXISTS (SELECT 1 FROM json_each(seen) WHERE value = ?)", params![format!("woke:{}", event.id), event.text("repo"), event.body["number"].as_i64(), format!("woke:{}", event.id)])?;
            Ok(())
        })
    }

    /// Whether an event of `kind` with `subject` was ever raised, open or closed.
    pub fn has_event(&self, kind: EventKind, subject: &str) -> Result<bool, StorageError> {
        self.with("read owner event by subject", |conn| {
            Ok(conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM owner_events WHERE kind = ?1 AND subject = ?2)",
                params![kind, subject],
                |row| row.get::<_, bool>(0),
            )?)
        })
    }

    pub fn open_events(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read open owner events", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_events WHERE closed_at IS NULL ORDER BY created_at, rowid",
                [],
                event_row,
            )
        })
    }

    /// Open events a specialist may own that no event tick has taken yet.
    pub fn unticked_events(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read unticked owner events", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_events WHERE closed_at IS NULL AND tick IS NULL AND kind IN ('feedback', 'red', 'conflict', 'thread') ORDER BY created_at, rowid",
                [],
                event_row,
            )
        })
    }

    /// Open, unescalated worker questions no event tick has taken yet.
    pub fn unticked_worker_questions(&self) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read unticked worker questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND coordinator = 1 AND escalated_at IS NULL AND tick IS NULL AND from_thread IS NOT NULL ORDER BY created_at, rowid",
                [],
                question_row,
            )
        })
    }

    /// Open, unescalated questions whose tick is no longer open: one a
    /// crash left between the tick's end and its questions' release.
    pub fn stranded_tick_questions(&self) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read stranded tick questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND escalated_at IS NULL AND tick IS NOT NULL AND tick NOT IN (SELECT id FROM ticks WHERE outcome IS NULL) ORDER BY created_at, rowid",
                [],
                question_row,
            )
        })
    }

    /// The questions an event tick took, oldest first (migration 44).
    pub fn tick_questions(&self, tick: &str) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read tick questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE tick = ? ORDER BY created_at, rowid",
                params![tick],
                question_row,
            )
        })
    }

    /// Handed tickets still starting that no event tick has taken yet.
    pub fn unticked_tickets(&self) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read unticked tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE state = 'starting' AND specialist IS NOT NULL AND tick IS NULL ORDER BY created_at, rowid",
                [],
                ticket_row,
            )
        })
    }

    /// The tickets an event tick took, oldest first (migration 45).
    pub fn tick_tickets(&self, tick: &str) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read tick tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE tick = ? ORDER BY created_at, rowid",
                params![tick],
                ticket_row,
            )
        })
    }

    /// Handed tickets still starting whose tick is no longer open.
    pub fn stranded_tickets(&self) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read stranded tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE state = 'starting' AND specialist IS NOT NULL AND tick IS NOT NULL AND tick NOT IN (SELECT id FROM ticks WHERE outcome IS NULL) ORDER BY created_at, rowid",
                [],
                ticket_row,
            )
        })
    }

    /// Admits an event tick and gives it its items: owner events
    /// (migration 43), questions (44) and handed tickets (45). True when the
    /// tick is new. An item another tick took stays with it.
    pub fn admit_event_tick(
        &self,
        tick: &NewTick,
        items: &TickItems,
    ) -> Result<bool, StorageError> {
        self.with("admit event tick", |conn| {
            transaction(conn, true, || {
                // Check all siblings before assigning this batch so matching
                // events can still be delivered together to the same new tick.
                let mut events = Vec::with_capacity(items.events.len());
                for id in &items.events {
                    if !specialist_pr::specialist_assignment(conn, id)?.is_some_and(|owner| owner.tick.is_some() || owner.covered_by_live_sibling()) {
                        events.push(id);
                    }
                }
                if !items.events.is_empty() && events.is_empty() && items.tickets.is_empty() && items.questions.is_empty() {
                    return Ok(false);
                }
                if execute(
                    conn,
                    "INSERT OR IGNORE INTO ticks (id, agent, trigger, slot, admitted_at) VALUES (?, ?, ?, ?, ?)",
                    params![tick.id, tick.agent, tick.trigger, tick.slot, tick.admitted_at],
                )? == 0
                {
                    return Ok(false);
                }
                journal::journal_in(
                    conn,
                    "tick",
                    None,
                    &tick.id,
                    &format!("admitted {} {}", tick.agent, tick.trigger),
                )?;
                for id in events {
                    execute(
                        conn,
                        "UPDATE owner_events SET tick = ? WHERE id = ? AND tick IS NULL",
                        params![tick.id, id],
                    )?;
                }
                for id in &items.questions {
                    execute(
                        conn,
                        "UPDATE questions SET tick = ? WHERE id = ? AND tick IS NULL",
                        params![tick.id, id],
                    )?;
                }
                for id in &items.tickets {
                    execute(
                        conn,
                        "UPDATE tickets SET tick = ? WHERE id = ? AND tick IS NULL AND state = 'starting'",
                        params![tick.id, id],
                    )?;
                }
                Ok(true)
            })
        })
    }

    /// The events an event tick took, oldest first.
    pub fn tick_events(&self, tick: &str) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read tick events", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_events WHERE tick = ? ORDER BY created_at, rowid",
                params![tick],
                event_row,
            )
        })
    }

    /// Detaches the open, unclaimed events a tick took so the next event
    /// tick of their specialist can admit them again.
    pub fn release_tick_events(&self, tick: &str) -> Result<usize, StorageError> {
        self.with("release tick events", |conn| {
            execute(
                conn,
                "UPDATE owner_events SET tick = NULL WHERE tick = ? AND closed_at IS NULL AND acted_at IS NULL AND thread IS NULL",
                params![tick],
            )
        })
    }

    pub fn events_to_show(&self, since: &str) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read owner events to show", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_events WHERE closed_at IS NULL OR (kind IN ('ended', 'report', 'approved') AND created_at >= ?) ORDER BY created_at, rowid",
                params![since],
                event_row,
            )
        })
    }

    pub fn record_report(
        &self,
        id: &str,
        subject: &str,
        body: &Value,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record report event", |conn| {
            Ok(execute(
                conn,
                "INSERT INTO owner_events (id, kind, subject, body, thread, created_at, closed_at) SELECT ?1, 'report', ?2, ?3, NULL, ?4, ?4 WHERE NOT EXISTS (SELECT 1 FROM owner_events WHERE kind = 'report' AND subject = ?2)",
                params![id, subject, json_text(body)?, at],
            )? == 1)
        })
    }

    /// The routine's last recorded report by insertion order (`rowid`), never by date, so a
    /// clock set back cannot bring an older one forward. The subject prefix is compared as an
    /// exact string, not as a `LIKE` pattern where `_` matches any character.
    pub fn latest_routine_report(
        &self,
        name: &str,
        label: &str,
    ) -> Result<Option<OwnerEvent>, StorageError> {
        self.with("read latest routine report", |conn| {
            let prefix = format!("{ROUTINE_SUBJECT}{name}:{label}:");
            query_one(
                conn,
                "SELECT * FROM owner_events WHERE kind = 'report' AND substr(subject, 1, length(?1)) = ?1 AND json_extract(body, '$.label') = ?2 ORDER BY rowid DESC LIMIT 1",
                params![prefix, label],
                event_row,
            )
        })
    }

    /// The routine reports Slack has not taken, whatever their age: for each routine name and
    /// label only the one recorded first (lowest `rowid`), the next waits until it has its post
    /// or is pruned. Insertion order between routines, not `created_at`.
    pub fn routine_reports_to_post(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read routine reports to post", |conn| {
            query_all(
                conn,
                "SELECT e.* FROM owner_events e WHERE e.kind = 'report' AND substr(e.subject, 1, length(?1)) = ?1 AND NOT EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'event' AND p.item = e.id) AND NOT EXISTS (SELECT 1 FROM owner_events o WHERE o.kind = 'report' AND substr(o.subject, 1, length(?1)) = ?1 AND o.rowid < e.rowid AND json_extract(o.body, '$.routine') IS json_extract(e.body, '$.routine') AND json_extract(o.body, '$.label') IS json_extract(e.body, '$.label') AND NOT EXISTS (SELECT 1 FROM slack_posts q WHERE q.kind = 'event' AND q.item = o.id)) ORDER BY e.rowid",
                params![ROUTINE_SUBJECT],
                event_row,
            )
        })
    }

    /// Whether a report whose subject starts with `prefix` has been posted to Slack, or is
    /// being sent with its `expires` (ms) still ahead of `now`. A send mark on an expired
    /// report does not count.
    pub fn report_delivered(&self, prefix: &str, now: i64) -> Result<bool, StorageError> {
        self.with("read report delivery", |conn| {
            Ok(conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM owner_events e WHERE e.kind = 'report' AND substr(e.subject, 1, length(?1)) = ?1 AND (EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'event' AND p.item = e.id) OR EXISTS (SELECT 1 FROM slack_sending s WHERE s.kind = 'event' AND s.item = e.id AND COALESCE(json_extract(e.body, '$.expires'), ?2 + 1) > ?2)))",
                params![prefix, now],
                |row| row.get::<_, bool>(0),
            )?)
        })
    }

    pub fn claim_event(&self, id: &str, at: &str, stale: &str) -> Result<bool, StorageError> {
        self.with("claim owner event", |conn| {
            transaction(conn, true, || claim_owner_event(conn, id, at, stale))
        })
    }

    pub fn release_claimed_event(&self, id: &str, claim: &str) -> Result<(), StorageError> {
        self.with("release clicked event", |conn| transaction(conn,true,|| {
            if execute(conn,"UPDATE owner_events SET acted_at=NULL WHERE id=? AND acted_at=? AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))", params![id,claim])?==1 {
                execute(conn,BUMP_EVENT_POSTS,[id])?;
            }
            Ok(())
        }))
    }

    pub fn release_event(&self, id: &str) -> Result<(), StorageError> {
        self.with("release owner event", |conn| {
            execute(
                conn,
                "UPDATE owner_events SET acted_at = NULL WHERE id = ? AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))",
                params![id],
            )?;
            execute(conn, BUMP_EVENT_POSTS, params![id])?;
            Ok(())
        })
    }

    pub fn release_claims(&self) -> Result<(), StorageError> {
        self.with("release owner event claims", |conn| {
            execute(
                conn,
                "UPDATE slack_posts SET rev = rev + 1 WHERE kind = 'event' AND closed_at IS NULL AND item IN (SELECT id FROM owner_events WHERE acted_at IS NOT NULL AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed')))",
                [],
            )?;
            execute(
                conn,
                "UPDATE owner_events SET acted_at = NULL WHERE acted_at IS NOT NULL AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))",
                [],
            )?;
            Ok(())
        })
    }

    pub fn close_event(&self, id: &str, outcome: &str, at: &str) -> Result<(), StorageError> {
        let changes = EventChanges {
            closes: vec![(id.to_string(), outcome.to_string())],
            ..EventChanges::default()
        };
        self.apply_events(&changes, at).map(|_| ())
    }

    pub fn set_owner_pr_draft(
        &self,
        repo: &str,
        number: i64,
        draft: bool,
    ) -> Result<(), StorageError> {
        self.with("set owner pr draft", |conn| {
            execute(
                conn,
                "UPDATE owner_prs SET draft = ? WHERE repo = ? AND number = ?",
                params![draft, repo, number],
            )?;
            Ok(())
        })
    }

    pub fn threads_on_branch(&self, branch: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read threads on branch", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE branch = ? AND repo IS NOT NULL ORDER BY created_at DESC, rowid DESC",
                params![branch],
                thread_row,
            )
        })
    }

    pub fn failed_threads(&self, since: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read failed threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'failed' AND updated_at >= ? ORDER BY updated_at, rowid",
                params![since],
                thread_row,
            )
        })
    }

    pub fn threads_over_budget(
        &self,
        now: &str,
        budget_ms: i64,
    ) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read threads over budget", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads t WHERE t.state NOT IN ('resolved', 'failed') AND t.kind != 'discussion' AND (SELECT COALESCE(SUM(MAX(0, CAST(ROUND((MIN(julianday(COALESCE(s.ended_at, ?1)), julianday(?1)) - MAX(julianday(s.started_at), julianday(COALESCE(t.budget_from, t.created_at)))) * 86400000) AS INTEGER))), 0) FROM sessions s WHERE s.thread = t.id AND s.kind = 'pane') >= ?2 ORDER BY t.created_at, t.rowid",
                params![now, budget_ms],
                thread_row,
            )
        })
    }

    pub fn stuck_tickets(
        &self,
        failed_since: &str,
        starting_before: &str,
    ) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read stuck tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE state = 'failed' AND updated_at >= ? OR state = 'starting' AND starting_at <= ? ORDER BY created_at, rowid",
                params![failed_since, starting_before],
                ticket_row,
            )
        })
    }

    /// An update whose result is unknown (a timeout) may still land.
    pub fn slack_set_unsure(&self, channel: &str, ts: &str, at: &str) -> Result<(), StorageError> {
        self.with("set slack post unsure", |conn| {
            execute(
                conn,
                "UPDATE slack_posts SET unsure_at = ? WHERE channel = ? AND ts = ?",
                params![at, channel, ts],
            )?;
            Ok(())
        })
    }

    /// Queues an owner message; false when it was already received.
    pub fn insert_slack_inbox(&self, row: &SlackInboxRow) -> Result<bool, StorageError> {
        self.with("insert slack inbox", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO slack_inbox (channel, ts, thread_ts, kind, target, text, state, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    row.channel,
                    row.ts,
                    row.thread_ts,
                    row.kind,
                    row.target,
                    row.text,
                    row.state,
                    row.created_at
                ],
            )? == 1)
        })
    }

    pub fn insert_slack_review(&self, row: &SlackReview) -> Result<(), StorageError> {
        self.with("insert slack review", |conn| {
            transaction(conn, false, || insert_slack_review_on(conn, row))
        })
    }

    pub fn set_slack_review_receipt(&self, id: &str, receipt: &str) -> Result<(), StorageError> {
        self.with("record watcher receipt", |conn| {
            execute(conn, "UPDATE slack_reviews SET receipt = ? WHERE thread = ? AND executor = 'watcher' AND receipt IS NULL", params![receipt,id])?;
            Ok(())
        })
    }

    /// The last lifecycle evidence of a watcher review: `(key, at)`.
    pub fn slack_review_evidence(
        &self,
        id: &str,
    ) -> Result<Option<(String, String)>, StorageError> {
        self.with("read watcher review evidence", |conn| {
            query_one(
                conn,
                "SELECT evidence_key, evidence_at FROM slack_reviews WHERE thread = ? AND evidence_key IS NOT NULL AND evidence_at IS NOT NULL",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
    }

    pub fn set_slack_review_evidence(
        &self,
        id: &str,
        key: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("record watcher review evidence", |conn| {
            execute(
                conn,
                "UPDATE slack_reviews SET evidence_key = ?, evidence_at = ? WHERE thread = ? AND executor = 'watcher'",
                params![key, at, id],
            )?;
            Ok(())
        })
    }

    pub fn pending_slack_review_for(
        &self,
        repo: &str,
        number: i64,
        head: &str,
        reviewer: &str,
    ) -> Result<Option<SlackReview>, StorageError> {
        self.with("read active slack review", |conn| {
            query_one(conn, "SELECT * FROM slack_reviews WHERE lower(repo) = lower(?) AND number = ? AND head = ? AND lower(reviewer) = lower(?) AND reaction = 'pending' AND executor = 'thread' ORDER BY created_at LIMIT 1", params![repo,number,head,reviewer], slack_review_row)
        })
    }

    /// The review a Slack message started, if any.
    pub fn slack_review_from(
        &self,
        channel: &str,
        request_ts: &str,
    ) -> Result<Option<SlackReview>, StorageError> {
        self.with("read slack review by request", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_reviews WHERE channel = ? AND request_ts = ?",
                params![channel, request_ts],
                slack_review_row,
            )
        })
    }

    pub fn slack_review(&self, thread: &str) -> Result<Option<SlackReview>, StorageError> {
        self.with("read slack review", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_reviews WHERE thread = ?",
                params![thread],
                slack_review_row,
            )
        })
    }

    pub fn pending_slack_reviews(&self) -> Result<Vec<SlackReview>, StorageError> {
        self.with("read pending slack reviews", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_reviews WHERE reaction = 'pending' ORDER BY created_at,thread",
                [],
                slack_review_row,
            )
        })
    }

    pub fn recent_slack_reviews(
        &self,
        since: &str,
        limit: i64,
    ) -> Result<Page<SlackReviewStatus>, StorageError> {
        self.with("read recent slack reviews", |conn| {
            let rows = query_all(
                conn,
                "SELECT r.*, p.item IS NOT NULL AS posted_to_slack, t.state AS thread_state, count(*) OVER () AS total FROM slack_reviews r LEFT JOIN slack_posts p ON p.kind='review' AND p.item=r.thread AND p.generation='' LEFT JOIN threads t ON t.id=r.thread WHERE r.reaction='pending' OR r.reacted_at>=?1 ORDER BY (r.reaction='pending') DESC, coalesce(r.reacted_at,r.created_at) DESC, r.thread LIMIT ?2",
                params![since, limit.clamp(1, 100)],
                |row| Ok((SlackReviewStatus {
                    review: slack_review_row(row)?,
                    posted_to_slack: row.get("posted_to_slack")?,
                    thread_state: row.get("thread_state")?,
                }, row.get::<_, i64>("total")?)),
            )?;
            Ok(Page {
                total: rows.first().map_or(0, |(_, total)| *total),
                items: rows.into_iter().map(|(row, _)| row).collect(),
            })
        })
    }

    pub fn begin_slack_review_verification(
        &self,
        thread: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("begin slack review verification", |conn| {
            execute(conn, "UPDATE slack_reviews SET verify_started_at = coalesce(verify_started_at, ?) WHERE thread = ?", params![at,thread])?;
            Ok(())
        })
    }

    pub fn set_slack_review_result(&self, thread: &str, result: &str) -> Result<(), StorageError> {
        self.with("set slack review result", |conn| {
            execute(
                conn,
                "UPDATE slack_reviews SET result = ? WHERE thread = ? AND result IS NULL",
                params![result, thread],
            )?;
            Ok(())
        })
    }

    pub fn update_unposted_slack_review_result(
        &self,
        thread: &str,
        result: &str,
    ) -> Result<bool, StorageError> {
        self.with("refresh unposted slack review", |conn| {
            Ok(execute(conn, "UPDATE slack_reviews SET result = ? WHERE thread = ? AND NOT EXISTS (SELECT 1 FROM slack_posts WHERE kind='review' AND item=? AND generation='') AND NOT EXISTS (SELECT 1 FROM slack_sending WHERE kind='review' AND item=? AND generation='')", params![result,thread,thread,thread])? == 1)
        })
    }

    pub fn attach_slack_review_source(
        &self,
        thread: &str,
        channel: &str,
        ts: &str,
    ) -> Result<bool, StorageError> {
        self.with("attach slack review source", |conn| {
            transaction(conn, false, || {
                let added = execute(conn, "INSERT OR REPLACE INTO slack_review_sources(thread,channel,ts,reset_status) SELECT ?1,?2,?3,1 FROM slack_reviews WHERE thread=?1 AND reaction='pending' AND (SELECT count(*) FROM slack_review_sources WHERE thread=?1)<64 AND NOT EXISTS(SELECT 1 FROM slack_review_sources WHERE thread=?1 AND channel=?2 AND ts=?3)", params![thread,channel,ts])? == 1;
                if added {
                    execute(conn, "DELETE FROM slack_review_sources WHERE thread<>?1 AND channel=?2 AND ts=?3 AND thread IN (SELECT o.thread FROM slack_reviews o JOIN slack_reviews r ON lower(o.repo)=lower(r.repo) AND o.number=r.number WHERE r.thread=?1)", params![thread,channel,ts])?;
                }
                Ok(added)
            })
        })
    }

    pub fn slack_review_sources(
        &self,
        thread: &str,
    ) -> Result<Vec<SlackReviewSource>, StorageError> {
        self.with("read slack review sources", |conn| query_all(conn, "SELECT id,channel,ts,eyes_done,reset_status FROM slack_review_sources WHERE thread=? ORDER BY id", [thread], |r| Ok(SlackReviewSource { id: r.get(0)?, channel: r.get(1)?, ts: r.get(2)?, eyes_done: r.get(3)?, reset_status: r.get(4)? })))
    }

    /// The reviews a message currently carries, oldest first: the latest review of
    /// each PR among those it anchors (request or root) or follows as a source.
    pub fn slack_message_reviews(
        &self,
        channel: &str,
        ts: &str,
    ) -> Result<Vec<SlackReview>, StorageError> {
        self.with("read slack message reviews", |conn| {
            let all = query_all(
                conn,
                "SELECT r.* FROM slack_reviews r WHERE (r.channel=?1 AND ?2 IN (r.request_ts, r.root_ts)) OR EXISTS (SELECT 1 FROM slack_review_sources s WHERE s.thread=r.thread AND s.channel=?1 AND s.ts=?2) ORDER BY r.created_at, r.rowid",
                params![channel, ts],
                slack_review_row,
            )?;
            let mut latest: Vec<SlackReview> = Vec::new();
            for review in all {
                latest.retain(|kept| {
                    kept.number != review.number || !kept.repo.eq_ignore_ascii_case(&review.repo)
                });
                latest.push(review);
            }
            Ok(latest)
        })
    }

    pub fn mark_slack_review_source_eyes(&self, id: i64) -> Result<(), StorageError> {
        self.with("mark slack review source eyes", |conn| {
            execute(
                conn,
                "UPDATE slack_review_sources SET eyes_done=1 WHERE id=?",
                [id],
            )?;
            Ok(())
        })
    }

    pub fn mark_slack_review_source_reset(&self, id: i64) -> Result<(), StorageError> {
        self.with("mark slack review source reset", |conn| {
            execute(
                conn,
                "UPDATE slack_review_sources SET reset_status=0 WHERE id=?",
                [id],
            )?;
            Ok(())
        })
    }

    pub fn finish_slack_review_reaction(
        &self,
        thread: &str,
        unavailable: bool,
        at: &str,
        max_id: i64,
    ) -> Result<bool, StorageError> {
        self.with("finish slack review reaction", |conn| {
            Ok(execute(conn, "UPDATE slack_reviews SET reaction=?, reacted_at=? WHERE thread=? AND reaction='pending' AND NOT EXISTS(SELECT 1 FROM slack_review_sources WHERE thread=? AND id>?)", params![if unavailable { "unavailable" } else { "done" },at,thread,thread,max_id])? == 1)
        })
    }

    pub fn slack_inbox(
        &self,
        channel: &str,
        ts: &str,
    ) -> Result<Option<SlackInboxRow>, StorageError> {
        self.with("read slack inbox", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_inbox WHERE channel = ? AND ts = ?",
                params![channel, ts],
                slack_inbox_row,
            )
        })
    }

    /// The timestamp of the newest owner DM message stored, in any state.
    pub fn slack_inbox_latest_dm(&self) -> Result<Option<String>, StorageError> {
        self.with("read slack inbox latest", |conn| {
            query_one(
                conn,
                "SELECT ts FROM slack_inbox WHERE channel LIKE 'D%' ORDER BY CAST(ts AS REAL) DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
        })
    }

    /// Whether the owner wrote the chief a message in this thread: its root or
    /// a reply, queued as `chief` or `mention`.
    pub fn slack_owner_thread(&self, channel: &str, root: &str) -> Result<bool, StorageError> {
        self.with("read slack owner thread", |conn| {
            query_one(
                conn,
                "SELECT 1 FROM slack_inbox WHERE channel = ? AND kind IN ('chief', 'mention') AND (ts = ? OR thread_ts = ?) LIMIT 1",
                params![channel, root, root],
                |row| row.get::<_, i64>(0),
            )
            .map(|row| row.is_some())
        })
    }

    pub fn slack_thread_viewed(
        &self,
        channel: &str,
        root: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read slack thread view", |conn| {
            query_one(
                conn,
                "SELECT target FROM slack_inbox WHERE channel = ? AND kind = 'chief' AND target IS NOT NULL AND (ts = ? OR thread_ts = ?) ORDER BY ts DESC LIMIT 1",
                params![channel, root, root],
                |row| row.get(0),
            )
        })
    }

    /// Rows to handle (queued or running), oldest message first.
    pub fn slack_inbox_pending(&self) -> Result<Vec<SlackInboxRow>, StorageError> {
        self.with("read slack inbox pending", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_inbox WHERE state IN ('queued', 'running') ORDER BY ts, channel",
                [],
                slack_inbox_row,
            )
        })
    }

    /// The oldest queued message for the chief.
    pub fn next_chief_inbox(&self) -> Result<Option<SlackInboxRow>, StorageError> {
        self.with("read next chief inbox", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_inbox WHERE kind IN ('chief', 'mention') AND state = 'queued' ORDER BY ts, channel LIMIT 1",
                [],
                slack_inbox_row,
            )
        })
    }

    pub fn set_slack_inbox_state(
        &self,
        channel: &str,
        ts: &str,
        state: SlackInboxState,
    ) -> Result<(), StorageError> {
        self.with("set slack inbox state", |conn| {
            execute(
                conn,
                "UPDATE slack_inbox SET state = ? WHERE channel = ? AND ts = ?",
                params![state, channel, ts],
            )?;
            Ok(())
        })
    }

    /// `recordReview`: true when the review was new.
    pub fn record_review(&self, review: &NewReview) -> Result<bool, StorageError> {
        self.with("record review", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO reviews (id, repo, number, head, url, title, author, state, note, seen_at, ended_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    review.id,
                    review.repo,
                    review.number,
                    review.head,
                    review.url,
                    review.title,
                    review.author,
                    review.state,
                    review.note,
                    review.seen_at,
                    review.ended_at,
                ],
            )? == 1)
        })
    }

    pub fn reviews_in(
        &self,
        states: &[ReviewState],
        limit: i64,
    ) -> Result<Vec<ReviewRecord>, StorageError> {
        self.with("read reviews", |conn| {
            let marks = vec!["?"; states.len()].join(", ");
            let sql = format!(
                "{REVIEW_SELECT} WHERE state IN ({marks}) ORDER BY seen_at DESC, rowid DESC LIMIT ?"
            );
            let mut values: Vec<&dyn ToSql> =
                states.iter().map(|state| state as &dyn ToSql).collect();
            values.push(&limit);
            query_all(conn, &sql, values.as_slice(), review_row)
        })
    }

    pub fn set_review(&self, id: &str, patch: &ReviewPatch) -> Result<(), StorageError> {
        self.with("set review", |conn| {
            let mut columns: Vec<&str> = Vec::new();
            let mut values: Vec<&dyn ToSql> = Vec::new();
            if let Some(state) = &patch.state {
                columns.push("state = ?");
                values.push(state);
            }
            if let Some(note) = &patch.note {
                columns.push("note = ?");
                values.push(note);
            }
            if let Some(attempts) = &patch.attempts {
                columns.push("attempts = ?");
                values.push(attempts);
            }
            if let Some(session_id) = &patch.session_id {
                columns.push("session_id = ?");
                values.push(session_id);
            }
            if let Some(report) = &patch.report {
                columns.push("report = ?");
                values.push(report);
            }
            if let Some(verdict) = &patch.verdict {
                columns.push("verdict = ?");
                values.push(verdict);
            }
            if let Some(started_at) = &patch.started_at {
                columns.push("started_at = ?");
                values.push(started_at);
            }
            if let Some(ended_at) = &patch.ended_at {
                columns.push("ended_at = ?");
                values.push(ended_at);
            }
            if columns.is_empty() {
                return Ok(());
            }
            values.push(&id);
            execute(
                conn,
                &format!("UPDATE reviews SET {} WHERE id = ?", columns.join(", ")),
                values.as_slice(),
            )?;
            Ok(())
        })
    }

    /// `recordTicket`: true when the ticket was new.
    pub fn record_ticket(&self, ticket: &NewTicket) -> Result<bool, StorageError> {
        self.with("record ticket", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO tickets (id, identifier, team, team_id, project, title, url, state, seen_updated_at, note, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    ticket.id,
                    ticket.identifier,
                    ticket.team,
                    ticket.team_id,
                    ticket.project,
                    ticket.title,
                    ticket.url,
                    ticket.state,
                    ticket.seen_updated_at,
                    ticket.note,
                    ticket.created_at,
                    ticket.created_at,
                ],
            )? == 1)
        })
    }

    pub fn ticket(&self, id: &str) -> Result<Option<TicketRecord>, StorageError> {
        self.with("read ticket", |conn| {
            query_one(
                conn,
                "SELECT * FROM tickets WHERE id = ?",
                params![id],
                ticket_row,
            )
        })
    }

    pub fn ticket_by_identifier(
        &self,
        identifier: &str,
    ) -> Result<Option<TicketRecord>, StorageError> {
        self.with("read ticket by identifier", |conn| {
            query_one(
                conn,
                "SELECT * FROM tickets WHERE identifier = ? ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                params![identifier],
                ticket_row,
            )
        })
    }

    pub fn thread_ticket(&self, thread: &str) -> Result<Option<TicketRecord>, StorageError> {
        self.with("read the ticket of a thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM tickets WHERE thread = ? ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                params![thread],
                ticket_row,
            )
        })
    }

    /// Open tickets first, followed by recently closed tickets. Count the exact
    /// same rows as the page, including when more than a page is still open.
    pub(crate) fn board_tickets(
        &self,
        open: &[TicketState],
        closed: &[TicketState],
        since: &str,
        limit: i64,
    ) -> Result<Page<TicketRecord>, StorageError> {
        self.with("read board tickets", |conn| {
            let rows = query_all(
                conn,
                "WITH visible AS (
                    SELECT rowid AS position, 0 AS closed, created_at AS ordered_at FROM tickets
                        WHERE state IN (SELECT value FROM json_each(?1))
                    UNION ALL
                    SELECT rowid, 1, updated_at FROM tickets
                        WHERE state IN (SELECT value FROM json_each(?2)) AND updated_at >= ?3
                 ), page AS (
                    SELECT *, count(*) OVER () AS total FROM visible
                    ORDER BY closed, ordered_at, position LIMIT ?4
                 )
                 SELECT t.*, page.total FROM page JOIN tickets t ON t.rowid = page.position
                 ORDER BY page.closed, page.ordered_at, page.position",
                params![json_text(open)?, json_text(closed)?, since, limit],
                |row| Ok((ticket_row(row)?, row.get("total")?)),
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                total,
                items: rows.into_iter().map(|(ticket, _)| ticket).collect(),
            })
        })
    }

    /// The tickets in any of `states`, oldest first.
    pub fn tickets_since(
        &self,
        states: &[TicketState],
        since: &str,
    ) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read recent tickets", |conn| {
            let marks = vec!["?"; states.len()].join(", ");
            let sql = format!(
                "SELECT * FROM tickets WHERE state IN ({marks}) AND updated_at >= ? ORDER BY updated_at, rowid"
            );
            let mut values: Vec<&dyn ToSql> =
                states.iter().map(|state| state as &dyn ToSql).collect();
            values.push(&since);
            query_all(conn, &sql, values.as_slice(), ticket_row)
        })
    }

    pub fn tickets_in(
        &self,
        states: &[TicketState],
        limit: i64,
    ) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read tickets", |conn| {
            let marks = vec!["?"; states.len()].join(", ");
            let sql = format!(
                "SELECT * FROM tickets WHERE state IN ({marks}) ORDER BY created_at, rowid LIMIT ?"
            );
            let mut values: Vec<&dyn ToSql> =
                states.iter().map(|state| state as &dyn ToSql).collect();
            values.push(&limit);
            query_all(conn, &sql, values.as_slice(), ticket_row)
        })
    }

    pub fn set_ticket(&self, id: &str, patch: &TicketPatch, at: &str) -> Result<(), StorageError> {
        self.with("set ticket", |conn| {
            update_ticket(conn, id, None, patch, at)?;
            Ok(())
        })
    }

    /// `set_ticket` only while the ticket is in `state` at `revision`: true
    /// when a row changed.
    pub fn set_ticket_if(
        &self,
        id: &str,
        state: TicketState,
        revision: i64,
        patch: &TicketPatch,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("set ticket", |conn| {
            Ok(update_ticket(conn, id, Some((state, revision)), patch, at)? == 1)
        })
    }

    pub fn review_launches_since(&self, at: &str) -> Result<i64, StorageError> {
        self.with("count review launches", |conn| {
            let count: Option<i64> = query_value(
                conn,
                "SELECT coalesce(sum(attempts + (state IN ('running', 'reviewed'))), 0) AS count FROM reviews WHERE started_at >= ?",
                params![at],
            )?;
            Ok(count.unwrap_or(0))
        })
    }

    /// `recordWakes`: the wakes that were new, in input order.
    pub fn record_wakes(
        &self,
        thread: &str,
        wakes: &[NewWake],
    ) -> Result<Vec<WakeRecord>, StorageError> {
        self.with("record wakes", |conn| {
            transaction(conn, false, || {
                let at = now();
                let mut recorded = Vec::new();
                for wake in wakes {
                    let row = query_one(
                        conn,
                        "INSERT INTO wakes (key, thread, rule, event, cause, question_id, created_at, session_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT (key) DO NOTHING RETURNING *",
                        params![
                            wake.key,
                            thread,
                            wake.rule,
                            wake.event,
                            wake.cause,
                            wake.question_id,
                            at,
                            wake.session_id,
                        ],
                        wake_row,
                    )?;
                    if let Some(row) = &row && wake.rule == WakeRuleName::ChecksFailed {
                        execute(conn, "UPDATE ci_incidents SET wake=?1 WHERE wake IS NULL
                            AND id=(SELECT incident FROM ci_reads WHERE thread=?2 AND checks='failed' AND unobserved=0 AND ?3=thread || ':checks-failed:' || head)
                            AND ?3=thread || ':checks-failed:' || failed_head",params![row.id,thread,wake.key])?;
                    }
                    if let Some(row) = &row {
                        journal::journal_wake(conn, thread, &row.key, row.rule, row.cause.as_deref())?;
                    }
                    recorded.extend(row);
                }
                Ok(recorded)
            })
        })
    }

    /// Records the PR head a wake was raised at; a wake without one stays unknown.
    pub fn stamp_wake_head(&self, key: &str, head: &str) -> Result<(), StorageError> {
        self.with("stamp wake head", |conn| {
            execute(
                conn,
                "UPDATE wakes SET head = ?1 WHERE key = ?2 AND head IS NULL",
                params![head, key],
            )?;
            Ok(())
        })
    }

    pub fn pending_wakes(&self, thread: &str) -> Result<Vec<WakeRecord>, StorageError> {
        self.with("read pending wakes", |conn| {
            query_all(
                conn,
                "SELECT * FROM wakes WHERE thread = ? AND started_at IS NULL ORDER BY id",
                params![thread],
                wake_row,
            )
        })
    }

    pub fn wake(&self, key: &str) -> Result<Option<WakeRecord>, StorageError> {
        self.with("read wake", |conn| {
            query_one(
                conn,
                "SELECT * FROM wakes WHERE key = ?",
                params![key],
                wake_row,
            )
        })
    }

    pub fn cause_wakes(
        &self,
        thread: &str,
        rule: WakeRuleName,
        since: Option<&str>,
        limit: i64,
    ) -> Result<Vec<WakeRecord>, StorageError> {
        self.with("read cause wakes", |conn| {
            query_all(
                conn,
                "SELECT * FROM wakes WHERE thread = ? AND rule = ? AND created_at > ? ORDER BY id DESC LIMIT ?",
                params![thread, rule, since.unwrap_or(""), limit],
                wake_row,
            )
        })
    }

    /// The rule's wakes since `since`, one entry per handoff, newest first.
    /// Wakes typed together share their `started_at`; pending ones form one
    /// group. `cause` is the group's cause when all its wakes share it.
    pub fn cause_deliveries(
        &self,
        thread: &str,
        rule: WakeRuleName,
        since: Option<&str>,
        limit: i64,
    ) -> Result<Vec<WakeDelivery>, StorageError> {
        self.with("read cause deliveries", |conn| {
            query_all(
                conn,
                // A handoff's cause reads all its wakes; the cutoff applies to the handoff.
                "WITH d AS (SELECT MAX(id) AS newest, MAX(started_at) AS started_at, \
                 CASE WHEN COUNT(DISTINCT IFNULL(cause, '')) = 1 THEN MAX(cause) END AS cause \
                 FROM wakes WHERE thread = ?1 AND rule = ?2 GROUP BY started_at \
                 HAVING MAX(created_at) > ?3) \
                 SELECT w.key, d.cause, d.started_at, w.head FROM d JOIN wakes w ON w.id = d.newest \
                 ORDER BY d.newest DESC LIMIT ?4",
                params![thread, rule, since.unwrap_or(""), limit],
                |row| {
                    Ok(WakeDelivery {
                        key: row.get(0)?,
                        cause: row.get(1)?,
                        started_at: row.get(2)?,
                        head: row.get(3)?,
                    })
                },
            )
        })
    }

    pub fn waking_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read waking threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state IN ('working', 'blocked', 'sleeping') AND id IN (SELECT thread FROM wakes WHERE started_at IS NULL) ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn sleeping_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read sleeping threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'sleeping' AND session_id IS NOT NULL ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn working_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read working threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'working' ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Live threads stopped on a usage limit or running on a fallback.
    pub fn limited_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read limited threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state <> 'resolved' AND (limited_until IS NOT NULL OR primary_profile IS NOT NULL) ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Ends a thread's fallback with no handover: `back` names the
    /// primary's kind and profile, which its next wake runs; none keeps the
    /// profile it runs.
    pub fn end_fallback(
        &self,
        id: &str,
        back: Option<(HarnessKind, &str)>,
    ) -> Result<(), StorageError> {
        self.with("end fallback", |conn| {
            match back {
                Some((harness, profile)) => execute(
                    conn,
                    "UPDATE threads SET harness = ?, profile = ?, model = NULL, effort = NULL, primary_profile = NULL, primary_until = NULL WHERE id = ?",
                    params![harness.as_str(), profile, id],
                )?,
                None => execute(
                    conn,
                    "UPDATE threads SET primary_profile = NULL, primary_until = NULL WHERE id = ?",
                    params![id],
                )?,
            };
            Ok(())
        })
    }

    /// The harness and argv of every session of the thread's siblings: the
    /// other threads of its parent. None for a thread with no parent.
    pub fn sibling_sessions(&self, id: &str) -> Result<Vec<SessionArgv>, StorageError> {
        self.with("read sibling sessions", |conn| {
            query_all(
                conn,
                "SELECT s.harness, s.args FROM sessions s JOIN threads t ON s.thread = t.id WHERE t.parent = (SELECT parent FROM threads WHERE id = ?1) AND t.id <> ?1 ORDER BY s.started_at, s.rowid",
                params![id],
                |row| {
                    let args: Option<String> = row.get(1)?;
                    Ok((
                        row.get(0)?,
                        args.and_then(|text| serde_json::from_str(&text).ok()),
                    ))
                },
            )
        })
    }

    /// Sleeping threads whose last turn stopped on a usage limit.
    pub fn limited_sleepers(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read limited sleepers", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'sleeping' AND limited_until IS NOT NULL ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn rotating_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read rotating threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state IN ('working', 'blocked') ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Dates a pending wake now: a relaunch counts from when its pane starts.
    pub fn touch_wake(&self, key: &str) -> Result<(), StorageError> {
        self.with("touch wake", |conn| {
            execute(
                conn,
                "UPDATE wakes SET created_at = ? WHERE key = ? AND started_at IS NULL",
                params![now(), key],
            )?;
            Ok(())
        })
    }

    pub fn drop_wake(&self, key: &str) -> Result<(), StorageError> {
        self.with("drop wake", |conn| {
            transaction(conn, true, || {
                let wake: Option<(String, String)> = conn
                    .query_row(
                        "SELECT thread, rule FROM wakes WHERE key = ? AND started_at IS NULL",
                        params![key],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                let dropped = execute(
                    conn,
                    "DELETE FROM wakes WHERE key = ? AND started_at IS NULL",
                    params![key],
                )? == 1;
                if let (true, Some((thread, rule))) = (dropped, wake) {
                    journal::journal_in(
                        conn,
                        "wake",
                        Some(&thread),
                        key,
                        &format!("dropped {rule}"),
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn rotated_at(
        &self,
        thread: &str,
        session_id: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read rotation time", |conn| {
            let at: Option<Option<String>> = query_value(
                conn,
                "SELECT max(created_at) AS at FROM wakes WHERE thread = ? AND session_id = ? AND rule = 'rotated'",
                params![thread, session_id],
            )?;
            Ok(at.flatten())
        })
    }

    pub fn wake_session(&self, thread: &str, session_id: &str) -> Result<(), StorageError> {
        self.with("stamp wake session", |conn| {
            transaction(conn, false, || {
                execute(
                    conn,
                    "UPDATE wakes SET session_id = ? WHERE thread = ? AND started_at IS NULL",
                    params![session_id, thread],
                )?;
                execute(
                    conn,
                    // A new session drops the last one's note.
                    "UPDATE threads SET session_id = ?1, note = CASE WHEN session_id IS ?1 THEN note END, note_at = CASE WHEN session_id IS ?1 THEN note_at END, updated_at = ?2 WHERE id = ?3",
                    params![session_id, now(), thread],
                )?;
                Ok(())
            })
        })
    }

    /// `sleepInterrupted`: false when the thread is not working or blocked.
    pub fn sleep_interrupted(&self, thread: &str, wake: &NewWake) -> Result<bool, StorageError> {
        self.with("sleep interrupted thread", |conn| {
            transaction(conn, false, || {
                let at = now();
                let slept = execute(
                    conn,
                    "UPDATE threads SET state = 'sleeping', updated_at = ?, slept_at = ? WHERE id = ? AND state IN ('working', 'blocked')",
                    params![at, at, thread],
                )?;
                if slept == 0 {
                    return Ok(false);
                }
                let inserted = execute(
                    conn,
                    "INSERT INTO wakes (key, thread, rule, event, question_id, created_at) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (key) DO NOTHING",
                    params![wake.key, thread, wake.rule, wake.event, wake.question_id, at],
                )? == 1;
                if inserted {
                    journal::journal_wake(conn, thread, &wake.key, wake.rule, None)?;
                }
                Ok(true)
            })
        })
    }

    /// `finishWake`: `state` is `Working` or `Blocked`.
    pub fn finish_wake(
        &self,
        thread: &str,
        ids: &[i64],
        shown: &[i64],
        session_id: &str,
        state: ThreadState,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("finish wake", |conn| {
            transaction(conn, false, || {
                let at = now();
                for id in shown {
                    let delivered = execute(conn, "INSERT INTO ci_steps(incident,kind,head,at) SELECT id,'delivered',failed_head,?1 FROM ci_incidents WHERE thread=?2 AND wake=?3 ON CONFLICT(incident) WHERE kind='delivered' DO NOTHING",params![at,thread,id])? == 1;
                    if delivered {
                        let (incident, head): (i64, String) = conn.query_row(
                            "SELECT id, failed_head FROM ci_incidents WHERE thread = ? AND wake = ?",
                            params![thread, id],
                            |row| Ok((row.get(0)?, row.get(1)?)),
                        )?;
                        journal::journal_ci(conn, incident, "delivered", &head)?;
                    }
                    execute(
                        conn,
                        "UPDATE questions SET delivered_at = ? WHERE delivered_at IS NULL AND id = (SELECT question_id FROM wakes WHERE thread = ? AND id = ?)",
                        params![at, thread, id],
                    )?;
                }
                for id in ids {
                    execute(
                        conn,
                        "UPDATE wakes SET session_id = ?, started_at = ? WHERE thread = ? AND id = ? AND started_at IS NULL",
                        params![session_id, at, thread, id],
                    )?;
                }
                execute(
                    conn,
                    // A new session drops the last one's note: it described that session's phase.
                    "UPDATE threads SET state = ?1, session_id = ?2, error = NULL, note = CASE WHEN session_id IS ?2 THEN note END, note_at = CASE WHEN session_id IS ?2 THEN note_at END, updated_at = ?3 WHERE id = ?4",
                    params![state, session_id, at, thread],
                )?;
                thread_by_id(conn, thread)
            })
        })
    }

    pub fn thread_sessions(&self, id: &str) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read thread sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE thread = ? ORDER BY started_at, rowid",
                params![id],
                session_row,
            )
        })
    }

    /// The pane sessions that ran at or after `since`, oldest first.
    pub fn pane_sessions_since(&self, since: &str) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read pane sessions since", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE kind = 'pane' AND (ended_at IS NULL OR ended_at >= ?) ORDER BY started_at, rowid",
                params![since],
                session_row,
            )
        })
    }

    /// The plan adversary one-shots run for thread `id`, oldest first.
    pub fn adversary_sessions(&self, id: &str) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read adversary sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE chain = ? ORDER BY started_at, rowid",
                params![format!("{ADVERSARY_CHAIN}{id}")],
                session_row,
            )
        })
    }
}

#[path = "routing.rs"]
mod routing;
pub use routing::{FollowupRecord, LadderRow, SourceEvent, Subscription};
#[path = "ahead.rs"]
mod ahead;
#[path = "automations.rs"]
mod automations;
pub use ahead::{AheadJob, AheadProcess, AheadRun};
pub use automations::{AutomationResult, AutomationRun};

impl Storage {
    pub(crate) fn write_health(
        &self,
        buckets: &BTreeMap<(i64, String), crate::health::Counts>,
    ) -> Result<(), StorageError> {
        self.with("flush health", |conn| transaction(conn, true, || {
            for ((hour, key), c) in buckets {
                execute(conn, "INSERT INTO health_buckets(hour,key,calls,ok,failed,timeouts,cancelled,duration_us,max_us)
                    VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                    ON CONFLICT(hour,key) DO UPDATE SET calls=calls+excluded.calls,
                    ok=ok+excluded.ok, failed=failed+excluded.failed, timeouts=timeouts+excluded.timeouts,
                    cancelled=cancelled+excluded.cancelled, duration_us=duration_us+excluded.duration_us,
                    max_us=max(max_us,excluded.max_us)",
                    params![hour,key,c.calls,c.ok,c.failed,c.timeouts,c.cancelled,c.duration_us,c.max_us])?;
            }
            Ok(())
        }))
    }

    fn health_metrics(&self, since: &str, until: &str) -> Result<Value, StorageError> {
        let since = parse_ms(since).ok_or_else(|| StorageError::new("health: invalid since"))?;
        let until = parse_ms(until).ok_or_else(|| StorageError::new("health: invalid until"))?;
        let hour = crate::health::HOUR_MS;
        let floor = since.div_euclid(hour) * hour;
        let ceil =
            until.div_euclid(hour) * hour + if until.rem_euclid(hour) == 0 { 0 } else { hour };
        self.with("read health", |conn| {
            let mut result = serde_json::json!({"since":iso_string(floor),"until":iso_string(ceil),
                "bucketMs":hour,"crashLossBoundMs":crate::health::FLUSH_MS,
                "host":{},"command":{},"socket":{},"board":{},"runtime":{}});
            let mut stmt = conn.prepare_cached("SELECT key,sum(calls),sum(ok),sum(failed),sum(timeouts),sum(cancelled),sum(duration_us),max(max_us) FROM health_buckets WHERE hour >= ?1 AND hour < ?2 GROUP BY key ORDER BY key")?;
            let mut rows = stmt.query(params![floor,ceil])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                let Some((category, name)) = key.split_once('.') else { continue; };
                if !matches!(category, "host" | "command" | "socket" | "board" | "runtime") { continue; }
                let calls: i64 = row.get(1)?;
                let duration: i64 = row.get(6)?;
                result[category][name] = serde_json::json!({"calls":calls,"ok":row.get::<_,i64>(2)?,
                    "failed":row.get::<_,i64>(3)?,"timeouts":row.get::<_,i64>(4)?,"cancelled":row.get::<_,i64>(5)?,
                    "totalDurationMs":duration as f64 / 1000.0,
                    "meanMs":if calls == 0 { None } else { Some(duration as f64 / 1000.0 / calls as f64) },
                    "maxMs":row.get::<_,i64>(7)? as f64 / 1000.0});
            }
            Ok(result)
        })
    }
}
