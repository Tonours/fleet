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
pub(crate) mod work_results;
pub use ci_recovery::{CiChecks, CiIncident, CiResults, CiSeen};
mod specialist_pr;
pub(crate) use specialist_pr::FollowupRead;
pub use specialist_pr::{Checkout, Followup, PR_FOLLOWUPS, SpecialistStart};
mod attention;
pub use attention::DesktopWatch;
pub(crate) mod agent_dialogue;
mod conversation;
pub(crate) use conversation::{NewTurn, ReturnCounts};
pub use conversation::{ProfileIdentity, ReadPoint, Turn};
mod missions;
pub(crate) mod proofs;
pub(crate) mod review_requests;
pub(crate) mod review_tracking;
pub(crate) use decisions::{Decision, Member, Registration};
pub(crate) use missions::{Idea, Mission, MissionBinding, MissionPlan, Proposal};
mod desktop;
mod journal;
pub(crate) use desktop::{HistoryKey, JournalWindow};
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
mod unsynced;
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
/// it (`breaker:`, `relay:`, `watchdog`, `failed-group`).
macro_rules! thread_chain {
    () => {
        "chain NOT LIKE 'breaker:%' AND chain NOT LIKE 'relay:%' AND chain NOT IN ('watchdog', 'failed-group')"
    };
    (questions) => {
        "questions.chain NOT LIKE 'breaker:%' AND questions.chain NOT LIKE 'relay:%' AND questions.chain NOT IN ('watchdog', 'failed-group')"
    };
}

/// SQL: question `$q` is a check Fleet opened itself, not a decision an agent asked for.
/// `relay:` and `ticket:` stay out: they ask for a go, a decision only the owner makes.
macro_rules! own_check {
    ($q:literal) => {
        concat!(
            "(",
            $q,
            ".chain LIKE 'breaker:%' OR ",
            $q,
            ".chain IN ('ladder', 'report', 'done', 'followup', 'watchdog', 'failed-group'))"
        )
    };
}

/// SQL: what became of an answer to thread `t`, which got it at `$at`. A receipt and
/// the conversation of the Chief say it in the same words.
macro_rules! delivery {
    ($at:literal) => {
        concat!(
            "CASE WHEN ",
            $at,
            " IS NOT NULL THEN 'delivered'
              WHEN t.id IS NULL OR t.state = 'resolved' THEN 'unreachable'
              ELSE 'pending' END"
        )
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

mod asks;
pub(crate) mod board_rows;
mod decisions;
mod events;
pub use events::THREADS_OVER_BUDGET;
mod fix_grants;
mod reuse;
pub use fix_grants::FixGrant;
mod dispatches;
mod migrations;
pub use dispatches::{DispatchRecord, DispatchState, NewDispatch, Receipt};
pub(crate) use threads::DispatchLink;
mod orders;
pub(crate) use orders::OrderWindow;
pub use orders::{NewOrder, Order, OrderFact, OrderPhase};
mod learning;
pub(crate) use learning::{FactoryWork, Launch, ReplayBinding};
pub use learning::{Learning, Subject};
mod studies;
pub use studies::{Improvement, ImprovementState, Study, StudySnapshot, StudyStatus};
pub(crate) mod proposals;
mod questions;
mod queue;
mod reviews;
mod runs_sessions;
mod slack;
mod slack_origins;
mod slack_review_retries;
mod slack_reviews;
mod slack_tickets;
pub use slack_tickets::{FixCreated, SlackTicket, TicketFix};
mod threads;
mod ticks;
mod wakes;
pub use migrations::{MIGRATIONS, SCHEMA_VERSION};
use migrations::{back_up_before_migration, migrate};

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

impl EventKind {
    /// True for the events the PR watch stores.
    pub fn is_pr(self) -> bool {
        matches!(
            self,
            Self::Approved
                | Self::Ready
                | Self::Feedback
                | Self::Red
                | Self::Conflict
                | Self::Ended
        )
    }
}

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
pub struct SlackSayRecord {
    pub dedup_key: String,
    pub channel: String,
    pub thread_ts: Option<String>,
    pub text_hash: String,
    pub attempt: String,
    pub floor_ts: Option<String>,
    pub ts: Option<String>,
    pub permalink: Option<String>,
    pub state: String,
    pub started_at: String,
    pub posted_at: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct NewSlackSay<'a> {
    pub dedup_key: &'a str,
    pub channel: &'a str,
    pub thread_ts: Option<&'a str>,
    pub text_hash: &'a str,
    pub attempt: &'a str,
    pub floor_ts: Option<&'a str>,
    pub started_at: &'a str,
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

/// A review that ended without a verdict and starts again by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackReviewRetry {
    /// How many times it started again, the waiting one included.
    pub attempt: i64,
    /// When it starts again; `None` while that attempt runs.
    pub due_at: Option<String>,
    /// The error that asked for it: resolving the failed discussion clears its own.
    pub result: String,
    /// The request moved to a later commit than the one its discussion reviewed.
    pub stale_report: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackReviewSource {
    pub id: i64,
    pub reset_status: bool,
    pub channel: String,
    pub ts: String,
    pub eyes_done: bool,
}

/// What a thread started from Slack records with it, in its admission transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlackStart {
    /// A Slack review run bound to its discussion.
    Review(Box<SlackReview>),
    /// The same, for a message whose earlier review of the PR it replaces.
    ReviewAgain(Box<SlackReview>),
    /// Another attempt of the pending review `from`, whose request it takes over.
    ReviewRetry {
        from: String,
        review: Box<SlackReview>,
    },
    /// A discussion started by a Slack command: its questions stay in the owner's DM.
    Origin,
    /// A ticket discussion started by a Slack command, as `Origin`, that owes its Slack
    /// thread the ticket's link.
    Ticket(SlackTicketStart),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackTicketStart {
    pub channel: String,
    pub root_ts: String,
    /// Set for a keyless `@fleet fix`: Fleet creates the drafted ticket and takes it.
    pub fix: Option<SlackFixStart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackFixStart {
    /// The ts of the owner's fix message.
    pub since: String,
    /// Whether only the owner wrote the thread, so the take also grants the intake's go.
    pub direct: bool,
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
    /// The digest of the request of the order its last start asked for.
    pub order_request: Option<String>,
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
    pub order_request: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWake {
    pub head: Option<String>,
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
    // A review only posts comments; older rows may link a change request.
    let states: &[&str] = match result["verdict"].as_str() {
        Some("approved") => &["APPROVED"],
        Some("changes-requested") => &["COMMENTED", "CHANGES_REQUESTED"],
        Some("commented") => &["COMMENTED"],
        _ => return false,
    };
    metrics_review_endpoint(review).is_some()
        && actual["state"]
            .as_str()
            .is_some_and(|state| states.contains(&state))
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

/// A repeated question keeps its id, but its asking session can change.
/// A retained session proves the order even after its thread is pruned.
/// A sessionless question needs a live thread with only one recorded order.
fn question_order(conn: &Connection, question: &NewQuestion) -> Res<Option<String>> {
    let QuestionFrom::Thread(thread) = &question.from else {
        return Ok(None);
    };
    query_one(
        conn,
        "SELECT o.id FROM factory_orders o
         WHERE o.closed_at IS NULL AND o.thread = ?1 AND (?2 IS NULL OR o.project = ?2)
             AND ((?3 IS NOT NULL AND EXISTS (
                 SELECT 1 FROM sessions s WHERE s.id = ?3
                     AND s.thread = o.thread AND s.factory_order = o.id
             )) OR (?3 IS NULL AND ?4 >= o.created_at AND o.thread_pruned = 0 AND EXISTS (
                 SELECT 1 FROM threads t WHERE t.id = o.thread
                     AND t.created_at = o.created_at AND t.project = o.project
                     AND t.slug = o.slug AND t.repo = o.repo
             ) AND NOT EXISTS (
                 SELECT 1 FROM factory_orders other WHERE other.thread = o.thread AND other.id <> o.id
             )))
         ORDER BY o.rowid DESC LIMIT 1",
        params![thread, question.project, question.session_id, question.created_at],
        |r| r.get(0),
    )
}

fn record_question_in(conn: &Connection, question: &NewQuestion) -> Res<(QuestionRecord, bool)> {
    insert_question(conn, question, question_order(conn, question)?.as_deref())
}

fn insert_question(
    conn: &Connection,
    question: &NewQuestion,
    order: Option<&str>,
) -> Res<(QuestionRecord, bool)> {
    let (from_agent, from_thread) = match &question.from {
        QuestionFrom::Agent(agent) => (Some(agent.as_str()), None),
        QuestionFrom::Thread(thread) => (None, Some(thread.as_str())),
    };
    let changes = execute(
        conn,
        "INSERT OR IGNORE INTO questions (id, from_agent, from_thread, project, chain, digest,
             session_id, text, options, status, created_at, factory_order)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'open', ?, ?)",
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
            order,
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
    transaction(conn, false, || write_answer(conn, id, answer, by))
}

fn write_answer(
    conn: &Connection,
    id: &str,
    answer: &QuestionAnswer,
    by: Option<&str>,
) -> Res<bool> {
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
        if by == Some("owner") {
            orders::keep_late_owner_answer(conn, id)?;
        }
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
/// What the event of an order that waits for its owner is about.
pub const ORDER_SUBJECT: &str = "order:";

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

/// `again`: the message asks for this PR anew, so its earlier review gives up its key and keeps
/// its thread and its result. Without it a second row for the same request is refused.
fn insert_slack_review_on(conn: &Connection, row: &SlackReview, again: bool) -> Res<()> {
    let asked_again = again
        && execute(
            conn,
            "UPDATE slack_reviews SET request_ts = 'replaced-' || thread WHERE channel = ? AND request_ts = ? AND repo = ? AND number = ?",
            params![row.channel, row.request_ts, row.repo, row.number],
        )? == 1;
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
    anchor_slack_review_on(conn, row, asked_again)
}

/// Gives the request and root messages of `row` to it, whichever review showed on them.
fn anchor_slack_review_on(conn: &Connection, row: &SlackReview, asked_again: bool) -> Res<()> {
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
                 UNION
                 SELECT ?2, ?3 WHERE ?5
             )",
            params![row.thread, row.channel, row.request_ts, row.root_ts, asked_again],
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
        order_request: row.get("order_request")?,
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
        tick,
        order_request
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

/// Why a discussion was resolved when its review only needed its name for another attempt.
/// No caller of `thread-resolve` can give it.
pub const FREED_FOR_RETRY: &str = "retried";

/// On `threads t`: no Slack review request handles its failure. One whose attempt is long due,
/// or whose failure nothing read, is stuck (no Slack token) and its failure must show.
const NOT_A_PENDING_REVIEW: &str = "NOT EXISTS (SELECT 1 FROM slack_reviews p
    LEFT JOIN slack_review_retries w ON w.thread = p.thread
    WHERE p.thread = t.id AND p.reaction = 'pending' AND p.executor = 'thread' AND p.own = 0
    AND julianday(coalesce(w.due_at, t.updated_at)) > julianday('now', '-10 minutes'))";

/// The state shown for the discussion `t` of review request `r`: one waiting for its next
/// attempt is starting, or failed when nothing starts it, whatever became of the previous one.
const REVIEW_THREAD_STATE: &str = "coalesce((SELECT CASE WHEN julianday(w.due_at) > julianday('now', '-10 minutes') THEN 'starting' ELSE 'failed' END
    FROM slack_review_retries w WHERE w.thread = r.thread AND w.due_at IS NOT NULL), t.state)";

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
// These operations also participate in a sweep's outer write snapshot.
// A savepoint keeps a failed operation atomic even if a caller handles its error.
fn batchable<T>(conn: &Connection, immediate: bool, body: impl FnOnce() -> Res<T>) -> Res<T> {
    if conn.is_autocommit() {
        return transaction(conn, immediate, body);
    }
    conn.execute_batch("SAVEPOINT sweep_row")?;
    match body() {
        Ok(value) => {
            conn.execute_batch("RELEASE sweep_row")?;
            Ok(value)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK TO sweep_row; RELEASE sweep_row");
            Err(error)
        }
    }
}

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

fn configure(conn: &Connection) -> Res<()> {
    conn.execute_batch("PRAGMA busy_timeout = 2000")?;
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return Err(Failure::Storage(StorageError::new(format!(
            "storage: cannot enable WAL (got {mode})"
        ))));
    }
    conn.execute_batch(
        "PRAGMA synchronous = FULL; PRAGMA temp_store = MEMORY; PRAGMA cache_size = -16384",
    )?;
    migrate(conn)?;
    // Read indexes add no writer requirement. Older daemons can reopen the same database.
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_reviews_seen ON reviews(seen_at DESC, id DESC);
        CREATE INDEX IF NOT EXISTS idx_slack_history ON slack_reviews(created_at DESC, thread DESC) WHERE own=0;
        CREATE INDEX IF NOT EXISTS idx_slack_reacted ON slack_reviews(reacted_at);
        CREATE INDEX IF NOT EXISTS idx_questions_decided ON questions(status, answered_at) WHERE status='answered' AND answered_by IS NOT NULL AND answered_by!='owner';
        CREATE INDEX IF NOT EXISTS idx_proposals_decided ON proposals(decided_at) WHERE decided_via IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_proposals_settled ON proposals(settled_at) WHERE settled_via IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_live ON threads((state='resolved'), created_at) WHERE state<>'resolved' OR kept IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_kept ON threads(state, resolved_at) WHERE state='resolved' AND kept IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_live_slug ON threads(slug, created_at) WHERE state<>'resolved' OR kept IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_questions_board ON questions(from_thread, (escalated_at IS NOT NULL) DESC, coordinator DESC, created_at) WHERE status='open';
        CREATE INDEX IF NOT EXISTS idx_questions_open_thread ON questions(from_thread, coordinator DESC, created_at) WHERE status='open';
        CREATE INDEX IF NOT EXISTS idx_relays_live ON relays(created_at) WHERE phase<>'stopped';
        CREATE INDEX IF NOT EXISTS idx_owner_events_feedback ON owner_events(kind, created_at) WHERE kind='feedback' AND thread IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_owner_events_routine ON owner_events(json_extract(body,'$.label'), json_extract(body,'$.routine')) WHERE kind='report' AND substr(subject,1,8)='routine:';
        CREATE INDEX IF NOT EXISTS idx_owner_events_kind_subject ON owner_events(kind, subject);
        CREATE INDEX IF NOT EXISTS idx_owner_events_tick ON owner_events(tick) WHERE tick IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_owner_events_thread ON owner_events(thread) WHERE thread IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_questions_tick ON questions(tick) WHERE tick IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_tickets_tick ON tickets(tick) WHERE tick IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_decisions_replaces ON decision_groups(replaces);
        CREATE INDEX IF NOT EXISTS idx_choices_batch ON review_choices(batch, question);
        CREATE INDEX IF NOT EXISTS idx_batches_request ON review_batches(request, id DESC);
        CREATE INDEX IF NOT EXISTS idx_deliveries_ask ON source_deliveries(ask);
        CREATE INDEX IF NOT EXISTS idx_source_recent ON source_events(created_at DESC, id DESC);
        CREATE INDEX IF NOT EXISTS idx_followups_open ON followups(created_at) WHERE closed_at IS NULL;
        CREATE INDEX IF NOT EXISTS idx_sessions_chain ON sessions(chain, started_at) WHERE chain IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_turns_sent ON desktop_turns(conversation, sent DESC);
        CREATE INDEX IF NOT EXISTS schedule_ticks_order ON ticks(agent, trigger, admitted_at);
        CREATE INDEX IF NOT EXISTS schedule_ended_ticks ON ticks(agent, trigger, ended_at) WHERE ended_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS schedule_open_ticks ON ticks(agent, trigger) WHERE outcome IS NULL;
        CREATE INDEX IF NOT EXISTS schedule_attempts ON sessions(chain, agent) WHERE kind='one-shot';
        CREATE INDEX IF NOT EXISTS schedule_reports ON owner_events(created_at)
            WHERE kind='report' AND subject GLOB 'pr-recap:*';
        CREATE INDEX IF NOT EXISTS idx_tickets_thread ON tickets(thread, updated_at DESC) WHERE thread IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_sessions_open ON sessions(started_at) WHERE ended_at IS NULL;
        CREATE INDEX IF NOT EXISTS idx_sessions_oneshot_agent ON sessions(agent, started_at DESC) WHERE kind = 'one-shot';
        CREATE INDEX IF NOT EXISTS idx_sessions_workspace ON sessions(workspace_id, started_at DESC) WHERE workspace_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_sessions_run ON sessions(run_id);
        CREATE INDEX IF NOT EXISTS idx_threads_parent ON threads(parent, created_at) WHERE parent IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_branch ON threads(branch, created_at DESC) WHERE branch IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_handover ON threads(updated_at) WHERE handover_from IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_resolved ON threads(state, resolved_at) WHERE state = 'resolved';
        CREATE INDEX IF NOT EXISTS idx_threads_session ON threads(session_id) WHERE session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_threads_created_by ON threads(created_by);
        CREATE INDEX IF NOT EXISTS idx_owner_events_open_created ON owner_events(created_at) WHERE closed_at IS NULL;
        CREATE INDEX IF NOT EXISTS idx_owner_events_subject_nocase ON owner_events(subject COLLATE NOCASE, closed_at);
        CREATE INDEX IF NOT EXISTS idx_questions_undelivered ON questions(answered_at) WHERE status = 'answered' AND delivered_at IS NULL;
        CREATE INDEX IF NOT EXISTS idx_questions_session ON questions(session_id) WHERE session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_slack_reviews_reaction ON slack_reviews(reaction, created_at);
        CREATE INDEX IF NOT EXISTS idx_asks_session ON asks(session_id) WHERE session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_asks_answer_session ON asks(answer_session_id) WHERE answer_session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_wakes_session ON wakes(session_id) WHERE session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_wakes_question ON wakes(question_id) WHERE question_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_reviews_session ON reviews(session_id) WHERE session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_ticks_session ON ticks(session_id) WHERE session_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_proposals_session ON proposals(session_id);
        CREATE INDEX IF NOT EXISTS idx_followups_thread ON followups(thread) WHERE thread IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_queued_starts_thread ON queued_starts(thread) WHERE thread IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_watchdog_reports_thread ON watchdog_reports(thread, created_at);
        CREATE INDEX IF NOT EXISTS idx_source_deliveries_thread ON source_deliveries(thread);",
    )?;
    conn.set_prepared_statement_cache_capacity(256);
    Ok(())
}

/// The open store. Methods take `&self`; `close` ends the connection and
/// later calls fail with a `StorageError`, as the TS object does.
pub struct Storage {
    pub(crate) review_followup: std::cell::Cell<bool>,
    health: RefCell<Option<crate::health::Recorder>>,
    conn: RefCell<Option<Connection>>,
    /// Results a read-only connection may give again; none on the others.
    reuse: Option<RefCell<reuse::Reuse>>,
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
    /// Holds one permit once a commit stored new PR events.
    pr_events: tokio::sync::Notify,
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
            review_followup: Default::default(),
            health: RefCell::default(),
            conn: RefCell::new(Some(conn)),
            reuse: None,
            specialists: RefCell::default(),
            live_starts: RefCell::default(),
            reads: RefCell::default(),
            mode: RefCell::default(),
            mode_hold: RefCell::default(),
            pr_events: tokio::sync::Notify::new(),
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
    // SQLite accepts a function pointer for its busy callback. The main
    // connection lives on this thread. The worker alone owns the strong token,
    // so cancellation or panic cannot strand a writer waiting for the runtime.
    pub(crate) fn prune_wait(
        &self,
        worker: Option<std::sync::Weak<()>>,
    ) -> Result<(), StorageError> {
        thread_local! {
            static LAST_PRUNE: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
            static WORKER: RefCell<std::sync::Weak<()>> = const { RefCell::new(std::sync::Weak::new()) };
        }
        fn wait(attempt: i32) -> bool {
            // Leave a full busy timeout for the next writer after prune commits.
            if attempt == 0 || WORKER.with(|w| w.borrow().strong_count() != 0) {
                LAST_PRUNE.set(attempt);
            }
            if attempt - LAST_PRUNE.get() >= 400 {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            true
        }
        self.with("prune contention", |conn| {
            if let Some(worker) = worker {
                WORKER.with(|w| *w.borrow_mut() = worker);
                conn.busy_handler(Some(wait))?;
            } else {
                conn.busy_timeout(std::time::Duration::from_secs(2))?;
            }
            Ok(())
        })
    }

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
                        .filter(|v| matches!(*v, "approved" | "changes-requested" | "commented" | "clean" | "inconclusive" | "failed"))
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
            query_all(conn, "SELECT DISTINCT key FROM health_buckets WHERE hour > ? - 3600000 ORDER BY key LIMIT 292", params![now_ms() - 30 * 24 * crate::health::HOUR_MS], |row| row.get::<_,String>(0))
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
        self.with_unsynced("flush health", |conn| transaction(conn, true, || {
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
                "bucketMs":hour,"crashLossBoundMs":crate::health::FLUSH_MS,"powerLossBoundMs":null,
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
