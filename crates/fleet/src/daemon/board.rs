//! The snapshot the board shows and the one item it opens.
//!
//! Keep local pane observations on the daemon and render durable state on a worker.

use super::asks::{
    ActivityTarget, activity_json, record, target_for, text, thread_fields, to_json,
};
use super::panes::{PaneStateFn, PaneStatus};
use super::pr_overview::{PrFeed, PrRead, overview_json};
use super::progress::{Phase, Sample, progress};
use super::shows::question_seen;
use super::socket::{CallError, CallResult};
use crate::board::json::object;
use crate::board::render::clean;
use crate::config::schema::{FleetSpec, HarnessKind};
use crate::exec::join_all;
use crate::harness::transcripts::{Homes, TurnCache};
use crate::harness::trust::{TrustReader, create_trust_reader};
use crate::health::{Outcome, Recorder, Span};
use crate::peer::caller::Caller;
use crate::runtime::AgentStatus;
use crate::sources::review_watch::ReviewWatch;
use crate::sources::routines::Routines;
use crate::storage::db::board_rows::BoardRows;
use crate::storage::db::{
    DispatchRecord, DispatchState, OneShotRow, Page, PrState, ProposalRecord, ProposalStatus,
    QuestionRecord, ReviewRecord, STEP_SAMPLE, SampleKey, SessionKind, SessionRecord,
    SlackReviewStatus, Storage, StorageError, ThreadRecord, ThreadState, TicketRecord, TicketState,
    wake_label,
};
use crate::time::{iso_string, now_ms};
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, hash_map::Entry};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

const LIMIT: i64 = 100;
pub(super) const PANE_READ_MS: u64 = 500;
const DECIDED_MS: i64 = 24 * 60 * 60 * 1000;
/// How long an ended one-shot stays a row.
const ONE_SHOT_MS: i64 = 30 * 60 * 1000;
/// A request as the board shows it: one line, this many characters.
const EXCERPT_CHARS: usize = 120;
const OPEN_TICKETS: [TicketState; 9] = [
    TicketState::Waiting,
    TicketState::Triaging,
    TicketState::Shadowed,
    TicketState::Asking,
    TicketState::Trust,
    TicketState::Queued,
    TicketState::Starting,
    TicketState::Started,
    TicketState::Stopping,
];
const CLOSED_TICKETS: [TicketState; 4] = [
    TicketState::Stopped,
    TicketState::Done,
    TicketState::Skipped,
    TicketState::Failed,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardPaneState {
    Agent(AgentStatus),
    Gone,
    Unreadable,
}

impl BoardPaneState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent(status) => status.as_str(),
            Self::Gone => "gone",
            Self::Unreadable => "unreadable",
        }
    }
}

/// `readPaneState`: a missing session is `gone`, any other failure
/// `unreadable`, and `bound_ms` caps the wait.
pub async fn read_pane_state(
    pane_state: &PaneStateFn,
    id: &str,
    bound_ms: Option<u64>,
) -> CallResult<BoardPaneState> {
    let read = async {
        match pane_state(id).await {
            Ok(PaneStatus::Agent(status)) => Ok(BoardPaneState::Agent(status)),
            Ok(PaneStatus::Gone) => Ok(BoardPaneState::Gone),
            Err(error @ CallError::Storage(_)) => Err(error),
            Err(CallError::Range(_)) => Ok(BoardPaneState::Gone),
            Err(_) => Ok(BoardPaneState::Unreadable),
        }
    };
    match bound_ms {
        None => read.await,
        Some(bound) => tokio::time::timeout(Duration::from_millis(bound), read)
            .await
            .unwrap_or(Ok(BoardPaneState::Unreadable)),
    }
}

pub struct BoardDeps {
    pub github_orgs: Vec<String>,
    pub storage: Rc<Storage>,
    pub worker: Option<BoardWorker>,
    pub fleet: FleetSpec,
    pub pane_state: PaneStateFn,
    pub blocked_since: Rc<dyn Fn(&str) -> Option<i64>>,
    pub pending: Option<Rc<dyn Fn(&str) -> Option<String>>>,
    pub untrusted: Option<Rc<dyn Fn(&[String]) -> Vec<String>>>,
    pub reviews: Option<Rc<dyn Fn() -> Option<ReviewWatch>>>,
    pub pr_reviews: Option<Rc<dyn Fn() -> Option<Vec<ReviewRecord>>>>,
    /// The routines' run records; none or `None` read: `routines` is absent.
    pub routines: Option<Arc<dyn Fn() -> Option<Routines> + Send + Sync>>,
    pub recap_at: Vec<u16>,
    /// The owner's open PRs by next action; none: `prs` is null.
    pub prs: Option<PrFeed>,
    /// Where the harness transcripts live; none: rows carry no activity.
    pub homes: Option<Homes>,
    /// Transcripts already read, so an unchanged one is not read again.
    pub turns: RefCell<TurnCache>,
    pub pid: u32,
    pub started_at: String,
    pub rss_bytes: Rc<dyn Fn() -> u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    /// The `mode` reply the snapshot carries as `mode`; none: no `mode`.
    pub mode: Option<Rc<dyn Fn() -> CallResult<Value>>>,
}

type Trust<'a> = dyn Fn(&[String]) -> Vec<String> + 'a;
type WorkerJob = Box<dyn FnOnce(&mut WorkerState) + Send + 'static>;
type FileId = (u64, u64);

fn file_id(path: &Path) -> Option<FileId> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

struct WorkerState {
    database: PathBuf,
    read_conn: Option<(FileId, Storage)>,
    maint_conn: Option<(FileId, Storage)>,
    turns: TurnCache,
    reader: TrustReader,
}

impl WorkerState {
    fn read_storage(&mut self) -> Result<&Storage, StorageError> {
        let current = file_id(&self.database);
        let valid = self
            .read_conn
            .as_ref()
            .is_some_and(|(id, _)| Some(*id) == current);
        if valid {
            if let Err(error) = self
                .read_conn
                .as_ref()
                .expect("cached read storage")
                .1
                .verify_schema_version()
            {
                self.read_conn = None;
                return Err(error);
            }
        } else {
            self.read_conn = None;
            let opened = Storage::open_read_only(&self.database)?;
            if let Some(id) = current.or_else(|| file_id(&self.database)) {
                self.read_conn = Some((id, opened));
            } else {
                // Unlikely race: store with sentinel (0, 0) and invalidate on next check.
                self.read_conn = Some(((0, 0), opened));
            }
        }
        Ok(&self.read_conn.as_ref().expect("opened read storage").1)
    }

    fn maint_storage(&mut self) -> Result<&Storage, StorageError> {
        let current = file_id(&self.database);
        let valid = self
            .maint_conn
            .as_ref()
            .is_some_and(|(id, _)| Some(*id) == current);
        if valid {
            if let Err(error) = self
                .maint_conn
                .as_ref()
                .expect("cached maint storage")
                .1
                .verify_schema_version()
            {
                self.maint_conn = None;
                return Err(error);
            }
        } else {
            self.maint_conn = None;
            let opened = Storage::open_board_maintenance(&self.database)?;
            if let Some(id) = current.or_else(|| file_id(&self.database)) {
                self.maint_conn = Some((id, opened));
            } else {
                self.maint_conn = Some(((0, 0), opened));
            }
        }
        Ok(&self.maint_conn.as_ref().expect("opened maint storage").1)
    }
}

pub struct BoardWorker {
    database: PathBuf,
    trust_file: PathBuf,
    gate: Arc<Semaphore>,
    tx: RefCell<Option<mpsc::Sender<WorkerJob>>>,
    has_reviewer: bool,
}

impl BoardWorker {
    pub fn new(database: PathBuf, trust_file: PathBuf, has_reviewer: bool) -> Self {
        Self {
            database,
            trust_file,
            gate: Arc::new(Semaphore::new(1)),
            tx: RefCell::new(None),
            has_reviewer,
        }
    }

    fn sender(&self) -> Result<mpsc::Sender<WorkerJob>, CallError> {
        if let Some(tx) = self.tx.borrow().as_ref() {
            return Ok(tx.clone());
        }
        let (tx, rx) = mpsc::channel::<WorkerJob>();
        let database = self.database.clone();
        let trust_file = self.trust_file.clone();
        std::thread::Builder::new()
            .name("fleet-board".into())
            .spawn(move || {
                let mut state = WorkerState {
                    database,
                    read_conn: None,
                    maint_conn: None,
                    turns: TurnCache::default(),
                    reader: create_trust_reader(trust_file),
                };
                while let Ok(job) = rx.recv() {
                    job(&mut state);
                }
            })
            .map_err(|error| CallError::other(format!("board worker: {error}")))?;
        *self.tx.borrow_mut() = Some(tx.clone());
        Ok(tx)
    }

    /// Another read runs, or waits for its turn.
    pub(super) fn busy(&self) -> bool {
        self.gate.available_permits() == 0
    }

    async fn acquire(&self) -> CallResult<OwnedSemaphorePermit> {
        tokio::time::timeout(
            Duration::from_secs(2),
            Arc::clone(&self.gate).acquire_owned(),
        )
        .await
        .map_err(|_| CallError::other("board snapshot is busy"))?
        .map_err(|_| CallError::other("board worker is closed"))
    }
    async fn run<T: Send + 'static>(
        &self,
        permit: OwnedSemaphorePermit,
        work: impl FnOnce(&mut WorkerState) -> CallResult<T> + Send + 'static,
    ) -> CallResult<(OwnedSemaphorePermit, T)> {
        let tx = self.sender()?;
        let (reply_tx, reply_rx) = oneshot::channel();
        let job: WorkerJob = Box::new(move |state| {
            let result = work(state);
            let _ = reply_tx.send((permit, result));
        });
        if tx.send(job).is_err() {
            self.tx.borrow_mut().take();
            return Err(CallError::other("board worker: stopped"));
        }
        match reply_rx.await {
            Ok((permit, Ok(value))) => Ok((permit, value)),
            Ok((_permit, Err(error))) => Err(CallError::other(format!("board snapshot: {error}"))),
            Err(_) => {
                self.tx.borrow_mut().take();
                Err(CallError::other("board worker: stopped"))
            }
        }
    }
}

fn open_panes(storage: &Storage) -> CallResult<Vec<SessionRecord>> {
    let mut sessions: Vec<_> = storage
        .open_sessions()?
        .into_iter()
        .filter(|session| {
            session.kind == SessionKind::Pane
                && session.agent_name.is_some()
                && session.cwd.is_some()
        })
        .collect();
    sessions.sort_by(|a, b| a.started_at.cmp(&b.started_at));
    Ok(sessions)
}

pub(super) fn expire(storage: &Storage, at: &str) -> CallResult<()> {
    storage.expire_asks(at)?;
    storage.expire_proposals(at)?;
    Ok(())
}

#[derive(Clone)]
struct BoardInput {
    github_orgs: Vec<String>,
    desktop: bool,
    now: i64,
    at: String,
    pid: u32,
    started_at: String,
    rss_bytes: u64,
    panes: Vec<Value>,
    blocked: Vec<Value>,
    watch: Option<ReviewWatch>,
    pr_reviews: Option<Vec<ReviewRecord>>,
    routines: Option<Routines>,
    recap_at: Vec<u16>,
    prs: Option<(PrRead, Option<String>)>,
    sources: Vec<Value>,
    elsewhere_views: Option<BTreeMap<String, Value>>,
}

/// A source is stale once its last read is older than twice its poll
/// interval (a missed poll is not yet stale, two are).
fn source_limit_ms(name: &str) -> Option<i64> {
    let poll = match name {
        "github" => super::prs::POLL_MS,
        "linear" => super::linear::POLL_MS,
        "watcher" => super::reviews::POLL_MS,
        _ => return None,
    };
    i64::try_from(poll.saturating_mul(2)).ok()
}

fn sources_json(storage: &Storage, now: i64) -> Vec<Value> {
    storage
        .source_reads()
        .into_iter()
        .filter_map(|(name, since, read)| {
            let limit = source_limit_ms(&name)?;
            Some(json!({
                "name": name,
                "readAt": read.map(iso_string),
                "limitMs": limit,
                "stale": now - read.unwrap_or(since) > limit,
            }))
        })
        .collect()
}

fn listed(items: Vec<Value>, total: i64) -> Value {
    let more = total - i64::try_from(items.len()).unwrap_or(0);
    object([("items", Value::Array(items)), ("more", more.into())])
}

/// The first one-shot to leave the window that `OLDEST_SHOT` opens.
const OLDEST_SHOT: &str =
    "SELECT min(ended_at) FROM sessions WHERE kind = 'one-shot' AND ended_at > ?";

fn ticket_json(ticket: &TicketRecord) -> Value {
    json!({
        "id": ticket.id,
        "identifier": ticket.identifier,
        "title": ticket.title,
        "url": crate::board::model::linear_issue_url(&ticket.url),
        "project": ticket.project,
        "state": to_json(&ticket.state),
        "thread": ticket.thread,
        "question": ticket.question,
    })
}

fn board_thread_view(rows: &BoardRows, thread: &ThreadRecord) -> Value {
    let mut view = thread_fields(
        thread,
        rows.session(thread).is_some(),
        rows.links.parent(thread),
        rows.links.ticket(thread),
    );
    if let Some(incidents) = rows.incidents.get(&thread.id) {
        view["ciHistory"] = to_json(incidents);
    }
    if let (Some(pr), Some(title)) = (view["pr"].as_object_mut(), rows.titles.get(&thread.id)) {
        pr.insert("title".into(), json!(title));
    }
    view
}

/// The additive `progress` of each thread row that has recorded steps. The
/// sample of comparable resolved threads is read once per group key.
fn add_progress(
    storage: &Storage,
    rows: &BoardRows,
    records: &[ThreadRecord],
    views: &mut [Value],
    samples: &mut HashMap<SampleKey, Sample>,
    now: i64,
) -> CallResult<()> {
    for (thread, view) in records.iter().zip(views.iter_mut()) {
        let steps = rows.steps.get(&thread.id).map_or(&[][..], Vec::as_slice);
        let resolved = thread.state == ThreadState::Resolved;
        let none = Sample::default();
        let sample = if resolved || steps.is_empty() {
            &none
        } else {
            let key = SampleKey {
                project: thread.project.clone(),
                kind: thread.kind.as_str().to_string(),
                repo: thread.repo.is_some(),
                pr: thread.pr.is_some(),
            };
            match samples.entry(key) {
                Entry::Occupied(sample) => sample.into_mut(),
                Entry::Vacant(slot) => {
                    let key = slot.key();
                    let rows = storage.reuse("step sample", format!("{key:?}"), || {
                        storage.step_sample(key, STEP_SAMPLE)
                    })?;
                    slot.insert(Sample::of(&rows, now))
                }
            }
        };
        let phase = if resolved {
            Phase::Resolved
        } else if thread
            .pr
            .as_ref()
            .is_some_and(|pr| matches!(pr.state, PrState::Merged | PrState::Closed))
        {
            Phase::Finishing
        } else {
            Phase::Open
        };
        if let Some(progress) = progress(steps, sample, now, phase) {
            view["progress"] = to_json(&progress);
        }
    }
    Ok(())
}

fn one_shot_json(shot: &OneShotRow) -> Value {
    // The request is the asker's text and may quote private content: only a
    // short single-line excerpt leaves the database.
    let request = shot
        .request
        .as_deref()
        .map(|request| {
            clean(request)
                .chars()
                .take(EXCERPT_CHARS)
                .collect::<String>()
        })
        .filter(|request| !request.is_empty());
    json!({
        "id": shot.id,
        "agent": shot.agent,
        "kind": shot.kind,
        "request": request,
        "startedAt": shot.started_at,
        "endedAt": shot.ended_at,
        "outcome": shot.outcome,
    })
}

/// Longest proposal args the snapshot carries, in characters.
const ARGS_CHARS: usize = 4000;

fn queued(page: &Page<ProposalRecord>, desktop: bool) -> Value {
    listed(
        page.items
            .iter()
            .map(|proposal| proposal_row(proposal, desktop))
            .collect(),
        page.total,
    )
}

pub(super) fn proposal_row(proposal: &ProposalRecord, desktop: bool) -> Value {
    let mut row = json!({
        "project": proposal.project,
        "id": proposal.id,
        "agent": proposal.agent,
        "tool": proposal.tool,
        "summary": proposal.summary,
        "expiresAt": proposal.expires_at,
    });
    if !desktop {
        let args = format!("{:#}", proposal.args);
        row["args"] = json!((args.chars().count() <= ARGS_CHARS).then_some(args));
    }
    row
}

fn review_request_json(status: &SlackReviewStatus) -> Value {
    let review = &status.review;
    let posted = status.posted_to_slack || review.reaction != "pending";
    let result = review
        .result
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let verdict = result
        .as_ref()
        .and_then(|result| result["verdict"].as_str())
        .filter(|verdict| {
            posted
                && matches!(
                    *verdict,
                    "approved" | "changes-requested" | "commented" | "clean" | "inconclusive"
                )
        });
    let intake = match review.receipt.as_deref() {
        Some(receipt) if receipt == format!("accepted\t{}", review.head) => "accepted",
        Some(receipt) if receipt.starts_with("rejected\t") => "rejected",
        _ => "pending",
    };
    json!({
        "id": review.thread, "repo": review.repo, "number": review.number, "head": review.head,
        "executor": to_json(&review.executor), "threadState": status.thread_state.as_ref().map(to_json),
        "intake": intake, "verifying": (review.result.is_some() || review.verify_started_at.is_some()) && !posted,
        "verdict": verdict, "delivery": review.reaction,
        "createdAt": review.created_at, "completedAt": review.reacted_at,
    })
}

fn next_phase(current: &mut Option<Span>, health: Option<&Recorder>, name: &str) {
    if let Some(previous) = current.take() {
        previous.finish(Outcome::Ok);
    }
    *current = health.map(|health| health.board(name));
}

pub async fn board_snapshot(deps: &BoardDeps) -> CallResult<Value> {
    snapshot_with_window(deps, None, None).await
}

/// The snapshot as `caller` may read it.
pub async fn board_for(deps: &BoardDeps, caller: &Caller) -> CallResult<Value> {
    let mut snapshot = board_snapshot(deps).await?;
    withhold_arguments(&deps.storage, caller, &mut snapshot)?;
    Ok(snapshot)
}

/// What a proposal holds goes only to who may see it (`sees_arguments`).
pub fn withhold_arguments(
    storage: &Storage,
    caller: &Caller,
    snapshot: &mut Value,
) -> CallResult<()> {
    if matches!(caller, Caller::Owner) {
        return Ok(());
    }
    for list in ["unknown", "proposals"] {
        let Some(rows) = snapshot["needsYou"][list]["items"].as_array_mut() else {
            continue;
        };
        for row in rows {
            let id = row["id"].as_str().unwrap_or_default();
            // The snapshot may be older than the record: once it is pruned, nobody is known to see it.
            let proposal = storage.proposal(id)?;
            if let Some(proposal) = &proposal
                && super::routing::sees_arguments(storage, caller, proposal)?
            {
                continue;
            }
            if row.get("args").is_some() {
                row["args"] = Value::Null;
            }
            row["summary"] = json!(
                proposal
                    .as_ref()
                    .map_or(String::new(), super::proposals::bare_summary)
            );
        }
    }
    Ok(())
}

pub(super) async fn snapshot_with_window(
    deps: &BoardDeps,
    window: Option<super::desktop::Window>,
    elsewhere_views: Option<BTreeMap<String, Value>>,
) -> CallResult<Value> {
    let health = deps.storage.health_recorder();
    let mut phase = health.as_ref().map(|health| health.board("sessions"));
    let desktop = window.is_some();
    let mut result =
        snapshot_phases(deps, &mut phase, health.as_ref(), window, elsewhere_views).await;
    if !desktop && let (Ok(snapshot), Some(mode)) = (&mut result, &deps.mode) {
        snapshot["mode"] = mode()?;
    }
    if let Some(phase) = phase {
        phase.finish(if result.is_ok() {
            Outcome::Ok
        } else {
            Outcome::Failed
        });
    }
    result
}

async fn snapshot_phases(
    deps: &BoardDeps,
    phase: &mut Option<Span>,
    health: Option<&Recorder>,
    window: Option<super::desktop::Window>,
    elsewhere_views: Option<BTreeMap<String, Value>>,
) -> CallResult<Value> {
    let now = deps.now.as_ref().map_or_else(now_ms, |now| now());
    let at = iso_string(now);
    let sessions = match &deps.worker {
        Some(worker) => {
            let permit = worker.acquire().await?;
            let at = at.clone();
            let (permit, sessions) = worker
                .run(permit, move |state| {
                    let expired = if state.read_storage()?.board_expiry_due(&at)? {
                        let maint = state.maint_storage()?;
                        expire(maint, &at)
                    } else {
                        Ok(())
                    };
                    if let Err(error) = expired {
                        state.maint_conn = None;
                        return Err(error);
                    }
                    let panes = {
                        let read = state.read_storage()?;
                        open_panes(read)
                    };
                    if panes.is_err() {
                        state.read_conn = None;
                    }
                    panes
                })
                .await?;
            drop(permit);
            sessions
        }
        None => {
            expire(&deps.storage, &at)?;
            open_panes(&deps.storage)?
        }
    };
    let pendings: Vec<Option<String>> = sessions
        .iter()
        .map(|session| {
            deps.pending
                .as_ref()
                .and_then(|pending| pending(&session.id))
        })
        .collect();
    next_phase(phase, health, "pane_states");
    let states = join_all(
        sessions
            .iter()
            .map(|session| read_pane_state(&deps.pane_state, &session.id, Some(PANE_READ_MS)))
            .collect(),
    )
    .await;
    let mut panes = Vec::new();
    let mut blocked = Vec::new();
    for ((session, pending), state) in sessions.iter().zip(pendings).zip(states) {
        let state = state?;
        let name = session.agent_name.clone().unwrap_or_default();
        let mut pane = Map::new();
        pane.insert("session".into(), json!(session.id));
        pane.insert("name".into(), json!(name));
        pane.insert("agent".into(), json!(session.agent));
        pane.insert("harness".into(), json!(session.harness));
        pane.insert("cwd".into(), json!(session.cwd));
        pane.insert("state".into(), json!(state.as_str()));
        if let Some(pending) = pending {
            pane.insert("pending".into(), json!(pending));
        }
        panes.push(Value::Object(pane));
        if state == BoardPaneState::Agent(AgentStatus::Blocked) {
            let since = (deps.blocked_since)(&session.id);
            blocked.push(json!({
                "session": session.id,
                "name": name,
                "agent": session.agent,
                "since": since.map(iso_string),
            }));
        }
    }
    let watch = deps.reviews.as_ref().and_then(|reviews| reviews());
    if deps.worker.is_none() && watch.as_ref().is_some_and(ReviewWatch::is_readable) {
        deps.storage.note_read("watcher", now);
    }
    let mut input = BoardInput {
        github_orgs: deps.github_orgs.clone(),
        desktop: window.is_some(),
        now,
        at,
        panes,
        blocked,
        watch,
        pid: deps.pid,
        started_at: deps.started_at.clone(),
        rss_bytes: (deps.rss_bytes)(),
        pr_reviews: if deps.worker.is_none() {
            deps.pr_reviews.as_ref().and_then(|reviews| reviews())
        } else {
            None
        },
        routines: None,
        recap_at: deps.recap_at.clone(),
        prs: deps
            .prs
            .as_ref()
            .and_then(|feed| Some((feed.slot.borrow().clone()?, feed.channel.clone()))),
        sources: sources_json(&deps.storage, now),
        elsewhere_views,
    };
    let include_elsewhere = input.elsewhere_views.is_some();
    if let Some(worker) = &deps.worker {
        let permit = worker.acquire().await?;
        if let Some(prior) = phase.take() {
            prior.finish(Outcome::Ok);
        }
        let fleet = deps.fleet.clone();
        let homes = deps.homes.clone();
        let routines = deps.routines.clone();
        let has_reviewer = worker.has_reviewer;
        let (_, (result, elapsed)) = worker
            .run(permit, move |state| {
                input.routines = routines.and_then(|read| read());
                let mut elapsed = Vec::new();
                let mut started = Instant::now();
                let mut current = "threads";
                let mut next = |name| {
                    elapsed.push((current, started.elapsed(), Outcome::Ok));
                    started = Instant::now();
                    current = name;
                };
                let result: CallResult<_> = match state.read_storage() {
                    Err(error) => Err(error.into()),
                    Ok(_) => {
                        let storage = &state.read_conn.as_ref().expect("opened read storage").1;
                        let turns = &mut state.turns;
                        let reader = &mut state.reader;
                        let untrusted = |repos: &[String]| reader.untrusted(repos);
                        (|| -> CallResult<_> {
                            let mut collect = |mut input: BoardInput| {
                                if has_reviewer {
                                    let orgs = &input.github_orgs;
                                    let states = crate::storage::db::REVIEW_STATES;
                                    input.pr_reviews = Some(
                                        storage
                                            .reuse("pr reviews", format!("{orgs:?}"), || {
                                                storage.reviews_in_orgs(states, 20, orgs)
                                            })?
                                            .to_vec(),
                                    );
                                }
                                render_snapshot(storage, &fleet, input, &mut next)
                            };
                            let Some(w) = window.as_ref() else {
                                return Ok(storage
                                    .read_snapshot(|| collect(input))?
                                    .finish(homes.as_ref(), Some(&untrusted), turns)
                                    .0);
                            };
                            // Keep one logical SQLite generation without pinning the WAL
                            // during disk reads or topic projection. If a writer intervenes,
                            // use the original single snapshot path once, without spinning.
                            let version = storage.board_version()?;
                            let pending = storage.read_snapshot(|| collect(input.clone()))?;
                            let (raw, data) =
                                pending.finish(homes.as_ref(), Some(&untrusted), turns);
                            let projection = super::desktop::project(&raw, include_elsewhere)?;
                            let attached = storage.read_snapshot(|| {
                                super::desktop::attach_projection(storage, raw, w, projection, data)
                            });
                            if storage.board_version()? == version {
                                return attached;
                            }
                            storage.read_snapshot(|| {
                                let (raw, data) =
                                    collect(input)?.finish(homes.as_ref(), Some(&untrusted), turns);
                                super::desktop::attach(
                                    storage,
                                    raw,
                                    Some(w),
                                    include_elsewhere,
                                    data,
                                )
                            })
                        })()
                    }
                };
                if result.is_err() {
                    state.read_conn = None;
                }
                elapsed.push((
                    current,
                    started.elapsed(),
                    if result.is_ok() {
                        Outcome::Ok
                    } else {
                        Outcome::Failed
                    },
                ));
                Ok((
                    result.map_err(|error| CallError::other(format!("board snapshot: {error}"))),
                    elapsed,
                ))
            })
            .await?;
        if let Some(health) = health {
            for (name, duration, outcome) in elapsed {
                health.board_elapsed(name, duration, outcome);
            }
        }
        return result;
    }
    next_phase(phase, health, "threads");
    input.routines = deps.routines.as_ref().and_then(|read| read());
    let desktop = input.desktop;
    let read = || {
        render_snapshot(&deps.storage, &deps.fleet, input, &mut |name| {
            next_phase(phase, health, name)
        })
        .map(|pending| {
            pending.finish(
                deps.homes.as_ref(),
                deps.untrusted.as_deref(),
                &mut deps.turns.borrow_mut(),
            )
        })
        .and_then(|(raw, data)| {
            super::desktop::attach(&deps.storage, raw, window.as_ref(), include_elsewhere, data)
        })
    };
    if desktop {
        deps.storage.read_snapshot(read)
    } else {
        read()
    }
}

struct PendingBoard {
    data: super::desktop::BoardData,
    raw: Value,
    now: i64,
    claude_repos: Vec<(String, String)>,
    targets: Vec<(usize, Option<ActivityTarget>)>,
}
impl PendingBoard {
    fn finish(
        self,
        homes: Option<&Homes>,
        untrusted: Option<&Trust<'_>>,
        turns: &mut TurnCache,
    ) -> (Value, super::desktop::BoardData) {
        let Self {
            data,
            mut raw,
            now,
            claude_repos,
            targets,
        } = self;
        let untrusted: HashSet<String> = match untrusted {
            Some(untrusted) if !claude_repos.is_empty() => {
                let repos: Vec<String> =
                    claude_repos.iter().map(|(_, repo)| repo.clone()).collect();
                untrusted(&repos).into_iter().collect()
            }
            _ => HashSet::new(),
        };
        let trust: Vec<Value> = claude_repos
            .iter()
            .filter(|(_, repo)| untrusted.contains(repo))
            .map(|(project, repo)| json!({ "project": project, "repo": repo }))
            .collect();

        let total = trust.len() as i64;
        raw["needsYou"]["trust"] = listed(trust.into_iter().take(LIMIT as usize).collect(), total);
        turns.begin();
        if let Some(homes) = homes {
            for (index, target) in targets {
                let mut activity = target.map_or(Value::Null, |target| {
                    activity_json(homes, target, true, now, Some(turns))
                });
                // Tool input can contain secrets. Only publish the tool name.
                if let Some(tool) = activity["tool"].as_str() {
                    activity["tool"] = json!(tool.split(':').next().unwrap_or_default().trim());
                }
                raw["threads"]["items"][index]["activity"] = activity;
            }
        }
        turns.finish();
        (raw, data)
    }
}

fn render_snapshot(
    storage: &Storage,
    fleet: &FleetSpec,
    input: BoardInput,
    phase: &mut impl FnMut(&'static str),
) -> CallResult<PendingBoard> {
    let BoardInput {
        github_orgs,
        desktop,
        now,
        at,
        panes,
        blocked,
        watch,
        pid,
        started_at,
        rss_bytes,
        pr_reviews,
        routines,
        recap_at,
        prs,
        sources,
        elsewhere_views,
    } = input;
    let threads = storage.reuse("live threads", "", || storage.live_threads(None, LIMIT))?;
    let pr_reviews = pr_reviews.map(|mut records| {
        records.retain(|pr| super::gh::in_orgs(&github_orgs, &pr.repo));
        records
    });
    let mut claude_repos: Vec<(String, String)> = Vec::new();
    for project in fleet.projects.snapshot().iter() {
        let claude = project.thread_harness.kind == HarnessKind::Claude
            || threads.items.iter().any(|thread| {
                thread.project == project.slug && thread.harness == Some(HarnessKind::Claude)
            });
        if !claude {
            continue;
        }
        for repo in &project.repos {
            if !claude_repos.iter().any(|(_, other)| other == repo) {
                claude_repos.push((project.slug.clone(), repo.clone()));
            }
        }
    }
    let kept = storage.reuse("kept threads", "", || storage.kept_threads(LIMIT))?;
    let asks = storage.reuse("open asks", "", || storage.open_ask_counts())?;
    let brief = if desktop {
        None
    } else {
        storage.latest_brief()?
    };
    let since = iso_string(now - DECIDED_MS);
    let recent = storage.reuse_since(
        "recent families",
        "",
        &since,
        "SELECT min(resolved_at) FROM threads WHERE resolved_at >= ?",
        || storage.recent_families(&since, LIMIT),
    )?;
    let records = threads
        .items
        .iter()
        .chain(&recent.items)
        .chain(&kept.items)
        .collect::<Vec<_>>();
    let ids: Vec<_> = records.iter().map(|thread| thread.id.as_str()).collect();
    let rows = storage.reuse("board rows", format!("{ids:?}"), || {
        storage.board_rows(&records)
    })?;
    let blocked_total = i64::try_from(blocked.len()).unwrap_or(0);

    let take = LIMIT as usize;
    let relays = storage.reuse("live relays", "", || storage.live_relays())?;
    let relay_of = |id: &str| {
        relays
            .iter()
            .find(|relay| relay.thread == id)
            .map_or(Value::Null, |relay| {
                json!({"phase": relay.phase.as_str(), "runs": relay.runs, "runCap": super::threads::RUN_CAP})
            })
    };
    let mut kept_items = Vec::new();
    for thread in &kept.items {
        let mut view = board_thread_view(&rows, thread);
        view["relay"] = relay_of(&thread.id);
        kept_items.push(view);
    }
    phase("activity_signals");
    let mut thread_items = Vec::new();
    let mut targets = Vec::new();
    for thread in &threads.items {
        let mut view = board_thread_view(&rows, thread);
        if let Some(session) = view["session"].as_str()
            && panes
                .iter()
                .find(|pane| pane["session"] == session)
                .is_some_and(|p| p["state"] == "working")
        {
            targets.push((
                thread_items.len(),
                rows.session(thread)
                    .map(|session| target_for(thread, session)),
            ));
        }
        add_signals(&rows, thread, &mut view);
        view["relay"] = relay_of(&thread.id);
        if matches!(
            thread.state,
            ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
        ) {
            view["nextActor"] = thread_actor(
                &rows,
                fleet,
                thread,
                prs.as_ref().map(|(read, _)| read),
                now,
            )?;
        }
        thread_items.push(view);
    }
    phase("progress");
    let mut recent_items = Vec::new();
    for thread in &recent.items {
        let mut view = board_thread_view(&rows, thread);
        view["relay"] = relay_of(&thread.id);
        recent_items.push(view);
    }
    let mut samples = HashMap::new();
    add_progress(
        storage,
        &rows,
        &threads.items,
        &mut thread_items,
        &mut samples,
        now,
    )?;
    add_progress(
        storage,
        &rows,
        &recent.items,
        &mut recent_items,
        &mut samples,
        now,
    )?;
    add_progress(
        storage,
        &rows,
        &kept.items,
        &mut kept_items,
        &mut samples,
        now,
    )?;
    phase("rest");
    let mut agents = Vec::new();
    for agent in &fleet.agents {
        let runs = storage.reuse("agent runs", &agent.name, || {
            Ok::<_, StorageError>((
                storage.last_tick(&agent.name)?,
                storage.last_failed_tick(&agent.name)?,
                storage.last_one_shot(&agent.name)?,
            ))
        })?;
        let (tick, failed, shot) = &*runs;
        let shot = shot.as_ref().filter(|shot| {
            tick.as_ref()
                .is_none_or(|tick| shot.started_at > tick.tick.admitted_at)
        });
        let last_run = match (shot, tick) {
            (Some(shot), _) => {
                json!({ "kind": "one-shot", "at": shot.started_at, "outcome": shot.outcome })
            }
            (None, Some(tick)) => json!({
                "kind": "tick",
                "at": tick.tick.admitted_at,
                "outcome": to_json(&tick.outcome),
            }),
            (None, None) => Value::Null,
        };
        agents.push(json!({
            "name": agent.name,
            "project": agent.project,
            "lastRun": last_run,
            "lastTick": tick.as_ref().map(|tick| json!({
                "id": tick.tick.id,
                "trigger": tick.tick.trigger,
                "slot": tick.tick.slot,
                "admittedAt": tick.tick.admitted_at,
                "outcome": to_json(&tick.outcome),
                "endedAt": tick.ended_at,
            })),
            "lastError": failed.as_ref().map(|failed| json!({
                "id": failed.tick.tick.id,
                "trigger": failed.tick.tick.trigger,
                "admittedAt": failed.tick.tick.admitted_at,
                "outcome": to_json(&failed.tick.outcome),
                "exitCode": failed.exit_code,
                "endedAt": failed.tick.ended_at,
            })),
            "openAsks": asks.get(&agent.name).copied().unwrap_or(0),
        }));
    }
    let (questions, decisions) =
        super::decisions::question_views(storage, desktop.then_some(now), take)?;
    let review_requests = storage.reuse_since(
        "review requests",
        format!("{github_orgs:?}"),
        &since,
        "SELECT min(reacted_at) FROM slack_reviews WHERE reacted_at >= ?",
        || storage.recent_slack_reviews_in_orgs(&since, LIMIT, &github_orgs),
    )?;
    let decided = if desktop {
        vec![]
    } else {
        storage.decided_since(&since)?
    };
    let tickets = storage.reuse_since(
        "board tickets",
        "",
        &since,
        "SELECT min(updated_at) FROM tickets WHERE updated_at >= ?",
        || storage.board_tickets(&OPEN_TICKETS, &CLOSED_TICKETS, &since, LIMIT),
    )?;
    let shot_since = iso_string(now - ONE_SHOT_MS);
    let one_shots = if desktop {
        let count = storage.reuse_since("shot count", "", &shot_since, OLDEST_SHOT, || {
            storage.recent_shot_count(&shot_since)
        })?;
        listed(vec![], (*count - LIMIT).max(0))
    } else {
        let shots = storage.reuse_since("one shots", "", &shot_since, OLDEST_SHOT, || {
            storage.recent_one_shots(&shot_since, LIMIT)
        })?;
        listed(shots.items.iter().map(one_shot_json).collect(), shots.total)
    };
    let prs = match prs {
        Some((read, channel)) => {
            let projects = super::prs::project_repos(&fleet.projects.snapshot());
            overview_json(storage, &read, &projects, channel.as_deref(), now)?
        }
        None => Value::Null,
    };
    let paused = storage.paused()?;
    let tasks = if desktop {
        Value::Null
    } else {
        to_json(&super::schedules::list(
            storage,
            fleet,
            &recap_at,
            routines.as_ref(),
            now,
            paused,
        )?)
    };
    let waiting = |status: ProposalStatus| {
        storage
            .reuse("owner queue", status.as_str(), || {
                storage.owner_queue(status, LIMIT)
            })
            .map(|page| queued(&page, desktop))
    };
    let needs_you = object([
        ("unknown", waiting(ProposalStatus::Unknown)?),
        ("proposals", waiting(ProposalStatus::Pending)?),
        ("questions", questions),
        (
            "blocked",
            listed(blocked.into_iter().take(take).collect(), blocked_total),
        ),
        ("kept", listed(kept_items, kept.total)),
    ]);
    let ticket_items = tickets.items.iter().map(ticket_json).collect();
    let request_items = review_requests.items.iter().map(review_request_json);
    let mut snapshot = object([
        ("at", at.into()),
        ("scheduledTasks", tasks),
        ("timezone", json!(fleet.timezone)),
        ("paused", paused.into()),
        (
            "daemon",
            json!({"pid": pid, "startedAt": started_at, "rssBytes": rss_bytes}),
        ),
        ("needsYou", needs_you),
        ("decided", to_json(&decided)),
        ("tickets", listed(ticket_items, tickets.total)),
        ("recent", listed(recent_items, recent.total)),
        ("panes", Value::Array(panes)),
        ("threads", listed(thread_items, threads.total)),
        ("agents", Value::Array(agents)),
        ("oneShots", one_shots),
        ("sources", Value::Array(sources)),
        ("reviews", to_json(&watch)),
        ("prReviews", to_json(&pr_reviews)),
        ("prs", prs),
        (
            "reviewRequests",
            listed(request_items.collect(), review_requests.total),
        ),
        (
            "brief",
            brief.map_or(Value::Null, |brief| {
                json!({
                    "id": brief.id,
                    "since": brief.since,
                    "until": brief.until,
                    "createdAt": brief.created_at,
                    "synthesis": brief.synthesis,
                    "note": brief.note,
                    "changes": brief.changes,
                })
            }),
        ),
    ]);
    if storage.desktop_quiet()? {
        snapshot["desktopQuiet"] = json!(true);
    }
    let sent = storage.open_dispatches()?;
    let mut elsewhere = elsewhere(&sent, elsewhere_views.as_ref(), now);
    if elsewhere_views.is_some() {
        // A local thread keeps its id, even over and out of the lists above.
        let mut alone = Vec::new();
        for row in elsewhere {
            if storage
                .thread(row["thread"].as_str().unwrap_or_default())?
                .is_none()
            {
                alone.push(row);
            }
        }
        elsewhere = alone;
    }
    if !elsewhere.is_empty() {
        snapshot["elsewhere"] = Value::Array(elsewhere);
    }
    let dispatches = if desktop && elsewhere_views.is_some() {
        sent.iter()
            .filter(|one| one.state == DispatchState::Started)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let lost = lost_starts(storage, sent, now)?;
    if !lost.is_empty() {
        snapshot["lostStarts"] = Value::Array(lost);
    }
    if let Some(routines) = routines {
        snapshot["routines"] = to_json(&routines);
    }
    Ok(PendingBoard {
        data: super::desktop::BoardData {
            github_orgs,
            decisions,
            records: if desktop {
                threads
                    .items
                    .iter()
                    .chain(&recent.items)
                    .chain(&kept.items)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            },
            dispatches,
            relations: Rc::clone(&rows.links),
        },
        raw: snapshot,
        now,
        claude_repos,
        targets,
    })
}

/// How long a start that no machine ran stays on the board.
const LOST_START_MS: i64 = 86_400_000;
/// A start still unconfirmed after this long is shown: before its caller is told
/// to look at the board.
const UNCONFIRMED_MS: i64 = 45_000;

/// A thread on another machine is read every 30 s; past this, that failed.
pub(super) const STALE_MS: i64 = 90_000;

/// The threads on another machine, as last read there.
fn elsewhere(
    sent: &[DispatchRecord],
    views: Option<&BTreeMap<String, Value>>,
    now: i64,
) -> Vec<Value> {
    let late = iso_string(now - STALE_MS);
    sent.iter()
        .filter_map(|one| {
            let (thread, read_at) = (one.thread.as_ref()?, one.read_at.as_ref()?);
            let mut row = json!({
                "thread": thread,
                "project": one.project,
                "slug": one.slug,
                "machine": one.machine,
                "state": one.thread_state,
                "error": one.error,
                "readAt": read_at,
                "stale": *read_at <= late,
            });
            if let Some(views) = views {
                row["dispatch"] = json!(one.id);
                row["kind"] = json!(one.kind);
                row["branch"] = json!(one.branch);
                row["view"] = views
                    .get(&one.id)
                    .cloned()
                    .unwrap_or_else(|| json!({ "is": "unread" }));
            }
            Some(row)
        })
        .collect()
}

/// The starts sent to another machine that have no confirmed thread.
fn lost_starts(
    storage: &Storage,
    sent: Vec<DispatchRecord>,
    now: i64,
) -> Result<Vec<Value>, StorageError> {
    let mut lost = storage.failed_dispatches(&iso_string(now - LOST_START_MS))?;
    let late = iso_string(now - UNCONFIRMED_MS);
    lost.extend(
        sent.into_iter()
            .filter(|one| one.state == DispatchState::Sent && one.created_at <= late),
    );
    Ok(lost
        .into_iter()
        .map(|one| {
            json!({
                "project": one.project,
                "slug": one.slug,
                "machine": one.machine,
                "at": one.created_at,
                "error": one.error,
            })
        })
        .collect())
}

pub(super) fn add_signals(rows: &BoardRows, thread: &ThreadRecord, view: &mut Value) {
    // A finished thread's last phase says nothing about what it does now.
    let live = matches!(
        thread.state,
        ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
    );
    view["note"] = json!(thread.note.as_ref().filter(|_| live));
    view["noteAt"] = json!(
        thread
            .note_at
            .as_ref()
            .filter(|_| live && thread.note.is_some())
    );
    view["wake"] = match rows.wakes.get(&thread.id) {
        Some(wake) => json!(wake_label(wake.rule, wake.cause.as_deref())),
        None => Value::Null,
    };
    // One word for the PR: it gives the checks or the review, never both. Desktop reads the end of a fact by it.
    let waiting = thread.pr.as_ref().and_then(|pr| pr.waiting.as_deref());
    // Only a state GitHub reported: a PR without checks has none to pass.
    view["checks"] = match waiting {
        Some("checks running") => json!("running"),
        Some("checks failed") => json!("failed"),
        _ => Value::Null,
    };
    view["review"] = match waiting {
        Some("awaiting review") => json!("awaiting"),
        Some("changes requested") => json!("changes-requested"),
        Some("approved, waiting for a merge") => json!("approved"),
        _ => Value::Null,
    };
}

/// Report the current recipient without publishing the text of an internal question.
fn thread_actor(
    rows: &BoardRows,
    fleet: &FleetSpec,
    thread: &ThreadRecord,
    read: Option<&PrRead>,
    now: i64,
) -> CallResult<Value> {
    if let Some(q) = rows.questions.get(&thread.id) {
        let id = &q.id;
        if let Some(at) = &q.escalated_at {
            return Ok(
                json!({"actor":"owner","label":"You","reason":format!("Open question {id} escalated to you"),"at":at}),
            );
        }
        if q.coordinator {
            let controller = match &thread.parent {
                Some(parent) if rows.links.parent(thread).is_some() => {
                    Some(format!("Coordinator {parent}"))
                }
                None => rows
                    .sessions
                    .get(&thread.created_by)
                    .and_then(|s| s.agent.clone())
                    .filter(|name| {
                        fleet
                            .agents
                            .iter()
                            .any(|a| a.name == *name && a.specialist.is_some())
                    })
                    .map(|name| format!("Specialist {name}")),
                _ => None,
            };
            if let Some(label) = controller {
                return Ok(
                    json!({"actor":"coordinator","label":label,"reason":format!("Worker question {id} awaits an answer"),"at":q.created_at}),
                );
            }
        }
        return Ok(Value::Null);
    }
    if let (Some(pr), Some(read)) = (&thread.pr, read)
        && (0..=source_limit_ms("github").unwrap_or_default())
            .contains(&now.saturating_sub(read.read_at))
        && let Some(current) = read.prs.iter().find(|current| {
            !current.fork
                && current.number == pr.number
                && current.url.eq_ignore_ascii_case(&pr.url)
                && thread.branch.as_deref() == Some(current.branch.as_str())
        })
        && matches!(current.rollup.as_deref(), Some("PENDING" | "EXPECTED"))
        && rows.allows_pending(
            &thread.id,
            &format!("{}#{}", current.repo, current.number),
            &current.head,
            &iso_string(read.read_at),
        )
    {
        return Ok(
            json!({"actor":"ci","label":"CI","reason":format!("Checks running on {}#{}",current.repo,current.number),"at":iso_string(read.read_at)}),
        );
    }
    Ok(Value::Null)
}

pub(super) fn question_json(
    storage: &Storage,
    question: &QuestionRecord,
) -> Result<Value, StorageError> {
    Ok(question_fields(
        question,
        storage.asker_label(&question.from)?,
        storage.membership(&question.id)?.is_some_and(|g| g.active),
    ))
}

pub(super) fn question_fields(question: &QuestionRecord, asker: String, grouped: bool) -> Value {
    let mut value = to_json(question);
    if let Some(escalation) = &question.escalation {
        value["text"] = Value::String(escalation.clone());
    }
    value["asker"] = Value::String(asker);
    if grouped {
        value["grouped"] = Value::Bool(true);
    }
    value["seen"] = Value::String(question_seen(question));
    value
}

/// `boardItem`: one proposal or question by id.
pub fn board_item(
    storage: &Storage,
    params: Option<&Value>,
    now: Option<&dyn Fn() -> i64>,
) -> CallResult<Value> {
    let input = record(params)?;
    if input.keys().any(|key| key != "id") {
        return Err(CallError::other("item takes only an id"));
    }
    let id = text(&input, "id")?;
    let at = iso_string(now.map_or_else(now_ms, |now| now()));
    storage.expire_asks(&at)?;
    storage.expire_proposals(&at)?;
    if let Some(proposal) = storage.proposal(&id)? {
        return Ok(json!({ "kind": "proposal", "proposal": to_json(&proposal) }));
    }
    if let Some(question) = storage.question(&id)? {
        return Ok(json!({ "kind": "question", "question": question_json(storage, &question)? }));
    }
    Err(CallError::range(format!("unknown item {id}")))
}
