//! The blocked pane agents, observed for the owner on an explicit gesture. It
//! writes nothing, answers no dialog and offers no gesture on a row.
//!
//! An observation says what the host showed at one time. It never proves that
//! the block lasted, nor that it is the one an earlier page showed. Each open
//! pane session counts once: blocked, not blocked, or unresolved with a reason.
use super::desktop_attention::{Cursor, Keys, hex, label};
use super::panes::Panes;
use super::socket::{CallError, CallResult};
use crate::harness::run::AbortSignal;
use crate::runtime::{AgentStatus, PaneObservation, PaneRuntime, RuntimeError, code};
use crate::storage::db::{SessionKind, SessionRecord, Storage, StorageError};
use crate::time::{Clock, now_ms, parse_ms};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout, timeout_at};

pub const METHOD: &str = "desktop-blockages";
const PAGE: usize = 100;
/// For the wait behind another read and the whole observation.
const BUDGET: Duration = Duration::from_secs(3);
/// For one host list, or for the three commands of one pane. Only this reader
/// stops waiting: the host connection keeps its own deadline.
const READ: Duration = Duration::from_millis(500);
/// Panes read together where the host has no list.
const TOGETHER: usize = 4;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: String,
    instance: Option<String>,
    cursor: Option<String>,
}

/// Why the status of an open session is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Gap {
    /// Another runtime, or none recorded.
    Foreign,
    /// Starting or closing.
    Transition,
    /// A trust dialog hides the agent.
    Dialog,
    /// No process proven to be the recorded one.
    Identity,
    /// The agent is not in front of its pane.
    Background,
    /// No pane at this address, or more than one claim on it.
    Pane,
    /// The host gave a status Fleet does not know.
    Unknown,
    Unreadable,
    Timeout,
    /// The budget ran out first.
    Skipped,
}

impl Gap {
    const ALL: [Self; 10] = [
        Self::Foreign,
        Self::Transition,
        Self::Dialog,
        Self::Identity,
        Self::Background,
        Self::Pane,
        Self::Unknown,
        Self::Unreadable,
        Self::Timeout,
        Self::Skipped,
    ];
}

impl From<RuntimeError> for Gap {
    /// The message stays here: it can name a folder or quote the host.
    fn from(error: RuntimeError) -> Self {
        match error.code.as_str() {
            code::TIMEOUT => Self::Timeout,
            code::PANE_NOT_FOUND => Self::Pane,
            _ => Self::Unreadable,
        }
    }
}

/// A live pane whose process is the recorded one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seat {
    pub workspace: String,
    pub pane: String,
    pub root_pid: i32,
    pub started: f64,
}

impl Seat {
    fn holds(&self, shell: Option<i64>, workspace: Option<&str>) -> bool {
        shell == Some(i64::from(self.root_pid)) && workspace == Some(&self.workspace)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// With what the host says of the pane's creation and last status change.
    /// A difference ends a traversal. Equality proves nothing.
    Blocked {
        created: Option<i64>,
        changed: Option<i64>,
    },
    Clear,
    Gap(Gap),
}

impl Found {
    fn of(status: Option<AgentStatus>, created: Option<i64>, changed: Option<i64>) -> Self {
        match status {
            None => Self::Gap(Gap::Background),
            Some(AgentStatus::Unknown) => Self::Gap(Gap::Unknown),
            Some(AgentStatus::Blocked) => Self::Blocked { created, changed },
            Some(AgentStatus::Idle | AgentStatus::Working | AgentStatus::Done) => Self::Clear,
        }
    }
}

/// The rank of a session among the open ones of the same name.
#[derive(Clone, Copy, Serialize)]
struct Rank {
    ordinal: usize,
    total: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    reference: String,
    agent: Option<String>,
    rank: Rank,
    opened_at: Option<i64>,
    state: &'static str,
}

/// The open pane sessions, in the order of the rows.
struct Scope {
    epoch: String,
    sessions: Vec<SessionRecord>,
}

impl Scope {
    fn load(db: &Storage) -> Result<Self, StorageError> {
        db.read_snapshot(|| {
            let mut sessions = db.open_sessions()?;
            sessions.retain(|session| session.kind == SessionKind::Pane);
            sessions.sort_by(|a, b| (&a.started_at, &a.id).cmp(&(&b.started_at, &b.id)));
            Ok(Self {
                epoch: db.journal_epoch()?,
                sessions,
            })
        })
    }

    /// What names a session and binds it to a pane. Its tokens, thread or
    /// stage can change under a read without changing what was read.
    fn identity(session: &SessionRecord) -> Value {
        json!([
            session.id,
            session.started_at,
            session.agent_name,
            session.runtime,
            session.workspace_id,
            session.pane_id,
            session.pid,
            session.pid_started_at_ms,
        ])
    }

    fn same(&self, other: &Self) -> bool {
        let bound = |scope: &Self| {
            scope
                .sessions
                .iter()
                .map(Self::identity)
                .collect::<Vec<_>>()
        };
        self.epoch == other.epoch && bound(self) == bound(other)
    }
}

struct List {
    rows: Vec<Row>,
    fingerprint: String,
    clear: usize,
    reasons: HashMap<Gap, usize>,
}

pub struct DesktopBlockages {
    storage: Rc<Storage>,
    panes: Rc<Panes>,
    keys: Keys,
    clock: Box<Clock>,
    budget: Duration,
    read: Duration,
    admission: Semaphore,
    /// The first session the last exhausted budget left out. The next read
    /// starts there.
    tail: RefCell<Option<String>>,
}

fn invalid() -> CallError {
    CallError::range("invalid blockages request")
}

fn state(name: &str) -> Value {
    json!({"version":1,"state":name})
}

/// One pane where the host has no list. The shell is proven again after the
/// agent answered: the pane may have changed hands between the two.
async fn inspect(runtime: &dyn PaneRuntime, seat: &Seat) -> Result<Found, Gap> {
    let root = i64::from(seat.root_pid);
    let prove = async || {
        let shown = runtime.pane_process_info(&seat.pane).await?;
        match shown {
            _ if shown.shell_pid != Some(root) => Err(Gap::Identity),
            _ if shown.foreground_process_group_id == Some(root) => Err(Gap::Background),
            _ => Ok(()),
        }
    };
    prove().await?;
    let agent = runtime.agent_get(&seat.pane).await?;
    prove().await?;
    let agent = agent.ok_or(Gap::Background)?;
    if agent.pane_id != seat.pane || agent.workspace_id != seat.workspace {
        return Err(Gap::Identity);
    }
    Ok(Found::of(Some(agent.status), None, None))
}

fn listed(list: &[PaneObservation], seat: &Seat) -> Found {
    let mut named = list.iter().filter(|pane| pane.pane_id == seat.pane);
    let (Some(pane), None) = (named.next(), named.next()) else {
        return Found::Gap(Gap::Pane);
    };
    if !seat.holds(pane.shell_pid, pane.workspace.as_deref()) {
        return Found::Gap(Gap::Identity);
    }
    Found::of(pane.status, pane.created_ms, pane.status_ms)
}

impl DesktopBlockages {
    pub fn new(storage: Rc<Storage>, panes: Rc<Panes>) -> Self {
        Self {
            storage,
            panes,
            keys: Keys::default(),
            clock: Box::new(now_ms),
            budget: BUDGET,
            read: READ,
            admission: Semaphore::new(1),
            tail: RefCell::new(None),
        }
    }

    /// Each session's pane. A pane two open sessions claim belongs to neither.
    fn seats(&self, scope: &Scope) -> Vec<Result<Seat, Gap>> {
        let runtime = Some(self.panes.runtime_name());
        let mut claims: HashMap<&str, usize> = HashMap::new();
        for session in &scope.sessions {
            if session.runtime.as_deref() == runtime
                && let Some(pane) = &session.pane_id
            {
                *claims.entry(pane).or_default() += 1;
            }
        }
        let seat = |session| {
            let seat = self.panes.seat(session)?;
            match claims.get(seat.pane.as_str()) {
                Some(1) => Ok(seat),
                _ => Err(Gap::Pane),
            }
        };
        scope.sessions.iter().map(seat).collect()
    }

    /// Asks the host once for every seat, or pane by pane where it has no
    /// list. A list that failed is never retried that way.
    async fn observe(
        &self,
        scope: &Scope,
        seats: &[Result<Seat, Gap>],
        deadline: Instant,
    ) -> Vec<Found> {
        let mut found: Vec<_> = seats
            .iter()
            .map(|seat| Found::Gap(*seat.as_ref().err().unwrap_or(&Gap::Skipped)))
            .collect();
        let mut seated: Vec<_> = seats
            .iter()
            .enumerate()
            .filter_map(|(at, seat)| Some((at, seat.as_ref().ok()?)))
            .collect();
        if seated.is_empty() {
            return found;
        }
        let runtime = self.panes.runtime();
        let until = deadline.min(Instant::now() + self.read);
        let list = timeout_at(until, runtime.observe_panes()).await;
        let whole = match list {
            Err(_) => Some(Err(Gap::Timeout)),
            Ok(Err(error)) => Some(Err(match Gap::from(error) {
                Gap::Timeout => Gap::Timeout,
                _ => Gap::Unreadable,
            })),
            Ok(Ok(Some(list))) => Some(Ok(list)),
            Ok(Ok(None)) => None,
        };
        if let Some(whole) = whole {
            for (at, seat) in seated {
                found[at] = match &whole {
                    Ok(list) => listed(list, seat),
                    Err(gap) => Found::Gap(*gap),
                };
            }
            return found;
        }
        let first = self.tail.borrow_mut().take().and_then(|id| {
            let of = |(at, _): &(usize, &Seat)| scope.sessions[*at].id == id;
            seated.iter().position(of)
        });
        seated.rotate_left(first.unwrap_or(0));
        let mut reads = futures_util::stream::iter(seated)
            .map(|(at, seat)| {
                let runtime = &*runtime;
                async move {
                    // A pane that cannot have its whole delay is left for the
                    // next read rather than blamed for being late.
                    if Instant::now() + self.read > deadline {
                        return (at, Found::Gap(Gap::Skipped));
                    }
                    let read = timeout(self.read, inspect(runtime, seat)).await;
                    let read = read.unwrap_or(Err(Gap::Timeout));
                    (at, read.unwrap_or_else(Found::Gap))
                }
            })
            .buffered(TOGETHER);
        while let Some((at, read)) = reads.next().await {
            if read == Found::Gap(Gap::Skipped) && self.tail.borrow().is_none() {
                *self.tail.borrow_mut() = Some(scope.sessions[at].id.clone());
            }
            found[at] = read;
        }
        found
    }

    fn list(&self, scope: &Scope, found: &[Found]) -> List {
        let names: Vec<_> = scope
            .sessions
            .iter()
            .map(|session| label(session.agent_name.as_deref()))
            .collect();
        let mut totals: HashMap<&Option<String>, usize> = HashMap::new();
        for name in &names {
            *totals.entry(name).or_default() += 1;
        }
        let mut ordinals: HashMap<&Option<String>, usize> = HashMap::new();
        let (mut rows, mut facts, mut clear) = (Vec::new(), Vec::new(), 0);
        let mut reasons: HashMap<Gap, usize> = HashMap::new();
        // hc gives one word to a blocked agent and to one in error.
        let blocked = match self.panes.runtime_name() {
            "hc" => "blockedOrError",
            _ => "blocked",
        };
        for ((session, name), found) in scope.sessions.iter().zip(&names).zip(found) {
            let ordinal = ordinals.entry(name).or_default();
            *ordinal += 1;
            let reference = self.keys.seal("row", &Scope::identity(session));
            // Idle and working are one fact: an agent going about its work
            // does not end the owner's traversal.
            facts.push(match found {
                Found::Blocked { created, changed } => {
                    json!([reference, "blocked", created, changed])
                }
                Found::Clear => json!([reference, "clear"]),
                Found::Gap(gap) => json!([reference, "gap", gap]),
            });
            match found {
                Found::Blocked { .. } => rows.push(Row {
                    reference,
                    agent: name.clone(),
                    rank: Rank {
                        ordinal: *ordinal,
                        total: totals[name],
                    },
                    opened_at: parse_ms(&session.started_at),
                    state: blocked,
                }),
                Found::Clear => clear += 1,
                Found::Gap(gap) => *reasons.entry(*gap).or_default() += 1,
            }
        }
        List {
            rows,
            fingerprint: self.keys.seal("list", &json!(facts)),
            clear,
            reasons,
        }
    }

    /// `evaluated` dates the traversal and never moves. `observed` dates the
    /// rows of this page.
    fn page(
        &self,
        epoch: &str,
        list: List,
        [evaluated, observed]: [i64; 2],
        from: Option<&Cursor>,
    ) -> Value {
        let rows = &list.rows;
        if from.is_some_and(|c| c.fingerprint != list.fingerprint || c.position >= rows.len()) {
            return state("stale");
        }
        let start = from.map_or(0, |c| c.position);
        let end = rows.len().min(start + PAGE);
        let of = |gap: &Gap| list.reasons.get(gap).copied().unwrap_or_default();
        // A read the budget cut short is no list to continue.
        let next = (end < rows.len() && of(&Gap::Skipped) == 0).then(|| {
            let cursor = Cursor {
                at: evaluated,
                position: end,
                fingerprint: list.fingerprint.clone(),
            };
            self.keys.issue(epoch, &cursor)
        });
        let unresolved: usize = list.reasons.values().sum();
        let reasons: serde_json::Map<_, _> = Gap::ALL
            .iter()
            .filter_map(|gap| Some((json!(gap).as_str()?.to_owned(), json!(of(gap)))))
            .collect();
        json!({
            "version":1, "state":"page", "instance":self.keys.instance, "epoch":epoch,
            "evaluatedAt":evaluated, "observedAt":observed,
            "partial":!rows.is_empty() || unresolved > 0,
            "counts":{
                "open":rows.len() + list.clear + unresolved,
                "blocked":rows.len(),
                "clear":list.clear,
                "unresolved":unresolved,
                "reasons":reasons,
            },
            "observed":end, "omitted":rows.len() - end, "rows":rows[start..end], "next":next,
        })
    }

    pub async fn call(
        self: Rc<Self>,
        input: Option<Value>,
        signal: Rc<AbortSignal>,
    ) -> CallResult<Value> {
        let req: Request =
            serde_json::from_value(input.unwrap_or_default()).map_err(|_| invalid())?;
        let shaped = req.epoch.len() <= 128
            && req.instance.as_ref().is_none_or(|id| hex(id, 32))
            && req.instance.is_some() == req.cursor.is_some();
        if !shaped {
            return Err(invalid());
        }
        tokio::select! {
            biased;
            () = signal.wait_aborted() => Err(CallError::other("blockages read cancelled")),
            reply = self.answer(&req) => reply,
        }
    }

    async fn answer(&self, req: &Request) -> CallResult<Value> {
        let started = (self.clock)();
        let deadline = Instant::now() + self.budget;
        let foreign = |id: &String| *id != self.keys.instance;
        if req.instance.as_ref().is_some_and(foreign) || self.storage.journal_epoch()? != req.epoch
        {
            return Ok(state("stale"));
        }
        let cursor = match &req.cursor {
            Some(text) => Some(self.keys.open(&req.epoch, text).ok_or_else(invalid)?),
            None => None,
        };
        let expired = || cursor.as_ref().is_some_and(|c| c.expired((self.clock)()));
        if expired() {
            return Ok(state("stale"));
        }
        // Whoever waits keeps the delay of one read for the host.
        let admission = timeout_at(deadline - self.read, self.admission.acquire()).await;
        let Ok(permit) = admission else {
            return Ok(state("busy"));
        };
        let _permit = permit.map_err(|_| CallError::other("the blockage check failed"))?;
        let scope = Scope::load(&self.storage)?;
        if scope.epoch != req.epoch {
            return Ok(state("stale"));
        }
        let seats = self.seats(&scope);
        let observed = (self.clock)();
        let mut found = self.observe(&scope, &seats, deadline).await;
        // The host answered for the sessions and processes above. Another set
        // of sessions is stale; another process only withdraws its own row.
        if !scope.same(&Scope::load(&self.storage)?) || expired() {
            return Ok(state("stale"));
        }
        for ((before, after), found) in seats.iter().zip(self.seats(&scope)).zip(&mut found) {
            if before.is_ok() && *before != after {
                *found = Found::Gap(after.err().unwrap_or(Gap::Identity));
            }
        }
        let list = self.list(&scope, &found);
        let evaluated = cursor.as_ref().map_or(started, |c| c.at);
        Ok(self.page(&req.epoch, list, [evaluated, observed], cursor.as_ref()))
    }
}

#[cfg(test)]
#[path = "../../tests/common/desktop_blockages.rs"]
mod tests;
