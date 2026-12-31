//! Pane sessions, interactive agents run in herdr panes whose shell the daemon
//! identifies, tracks and reaps.

use super::call_guard::named_loop;
use super::desktop_blockages::{Gap, Seat};
use super::socket::{CallError, CallResult, LocalFuture};
use super::tasks::{Done, spawn_eager};
use crate::config::schema::{HarnessKind, HarnessProfile};
use crate::harness::kinds::{before_end, split_args};
use crate::harness::run::{
    KILL_GRACE_MS, ProcessScanner, Snapshot, Subscription, Tracker, is_directory, terminate,
};
use crate::ids::uuid_v4;
use crate::peer::native::ProcessTable;
use crate::runtime::{
    AgentStart, AgentStatus, PaneEntry, PaneObservation, PaneRuntime, PromptOptions, ReadOptions,
    ReadSource, RuntimeError, SHELLS, WorkspaceCreated, code as runtime_code,
};
use crate::storage::db::{
    PaneFields, SessionEnd, SessionLabel, SessionOutcome, SessionRecord, Storage, StorageError,
    ThreadRecord,
};
use crate::time::now_ms;
use regex::Regex;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

static AGENT_NAME: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^[a-z][a-z0-9_-]{0,31}$").expect("valid pattern")
});

/// A whole line of a stack, as Node, Bun and Rust print it.
static FRAME: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(
        r"(?x) ^\s{4,} (?:
            at\ (?: [^()]+ \( (?: [^()]*:\d+ | <anonymous> | index\ \d+ ) \) | (?:async\ )? \S*:\d+ ) (?: \ \{ | , )?
            | \.\.\.\ .*lines\ matching\ .*\.\.\.
        ) $",
    )
    .expect("valid pattern")
});

/// Who required a missing module.
static REQUIRED: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^\s*- /.*\.[cm]?[jt]s$").expect("valid pattern")
});

/// The start of an error that another one carries in braces.
static CARRIED: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^\s+(?:\[cause\]: |(?:[A-Z]\w*)?Error[ :])").expect("valid pattern")
});

const MAX_START_TIMEOUT_MS: i64 = 300_000;
pub const PANE_KILL_GRACE_MS: u64 = 30_000;
pub const RUNTIME_DOWN: &str = "herdr server is not running";
pub const MAX_PANE_PROMPT_BYTES: usize = 256 * 1024;
const MAX_PANE_PROMPT_TIMEOUT_MS: i64 = 3_600_000;
const MAX_READ_LINES: i64 = 10_000;
const FAILED_SCREEN_LINES: u64 = 5;
const FAILED_SCREEN_CHARS: usize = 500;
/// The most rows that one line of a stack takes.
const FRAME_ROWS: usize = 8;
/// Claude prints no status before its folder trust dialog is answered, so its
/// start times out. The dialog ends the screen: both choices, then its footer.
const TRUST_CHOICES: [&str; 2] = ["No, exit", "Yes, I trust this folder"];
const TRUST_FOOTER: &str = "Enter to confirm · Esc to ";
/// A pause this long in the failures of a start starts their count again.
pub(super) const START_GAP_MS: i64 = 2 * 60_000;
const SHELL_START_SLACK_MS: f64 = 1000.0;
const SHELL_READY_TIMEOUT_MS: i64 = 10_000;
const SHELL_READY_POLL_MS: u64 = 200;
pub const LABEL_PREFIX: &str = "fleet:";
pub const REAP_MS: u64 = 60_000;
const SHELL_OBSERVATION_INTERVAL: Duration = Duration::from_secs(1);
const OBSERVATION_MAX_AGE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneStatus {
    Agent(AgentStatus),
    Gone,
}

pub type PaneStateFn = Rc<dyn Fn(&str) -> LocalFuture<'static, CallResult<PaneStatus>>>;
pub type BeforePaneLaunch = Box<dyn FnOnce(&str, &HarnessProfile) -> Result<(), String>>;

#[derive(Debug, Clone)]
pub struct PaneRequest {
    pub name: String,
    pub harness: HarnessProfile,
    pub cwd: String,
    pub timeout_ms: Option<i64>,
    pub agent: Option<String>,
    pub thread: Option<String>,
    /// The profile and thread stage the session serves.
    pub label: SessionLabel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneStartResult {
    Started { session_id: String },
    Blocked { session_id: String },
    Paused,
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanePromptResult {
    Settled { status: AgentStatus },
    Paused,
    RuntimeError { code: String, message: String },
}

#[derive(Default)]
struct ReapPass {
    panes: HashMap<String, Vec<PaneEntry>>,
    parents: Option<HashSet<i32>>,
}

#[derive(PartialEq, Eq)]
enum Spare {
    Busy,
    IdleShell,
}

struct Pane {
    seq: u64,
    id: String,
    workspace_id: String,
    pane_id: String,
    root_pid: i32,
    root_started_at_ms: Option<f64>,
    tracker: Rc<Tracker>,
    untrack: RefCell<Option<Subscription>>,
    starting: Cell<bool>,
    /// Started behind a dialog that hides the agent's status until answered.
    dialog: Cell<bool>,
    closing: Cell<bool>,
    closed: Cell<bool>,
    finished: Done,
}

struct Closing<'a> {
    panes: &'a Panes,
    pane: &'a Pane,
    outcome: Option<SessionOutcome>,
}

impl Closing<'_> {
    fn close(&mut self) -> Result<(), StorageError> {
        let Some(outcome) = self.outcome.take() else {
            return Ok(());
        };
        self.pane.tracker.signal(libc::SIGKILL);
        self.pane.untrack.borrow_mut().take();
        self.panes.panes.borrow_mut().remove(&self.pane.id);
        self.pane.finished.finish();
        self.panes.deps.storage.end_session(
            &self.pane.id,
            &SessionEnd {
                outcome,
                exit_code: None,
                tokens: None,
            },
        )
    }
}

struct Reply {
    result: RefCell<Option<Result<(&'static str, bool), StorageError>>>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(Err(error)) = self.result.get_mut().take() {
            (self.on_fatal)(&error);
        }
    }
}

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.close() {
            (self.panes.deps.on_fatal)(&error);
        }
    }
}

type ObservationResult = Result<Option<Rc<Vec<PaneObservation>>>, RuntimeError>;

struct Observation {
    generation: u64,
    seq: u64,
    /// Age starts when the list is requested, not when a slow host replies.
    started: Instant,
    result: RefCell<Option<ObservationResult>>,
    done: Done,
}

struct ObservationDone(Done);
impl Drop for ObservationDone {
    fn drop(&mut self) {
        self.0.finish();
    }
}

pub struct PaneDeps {
    pub storage: Rc<Storage>,
    pub herdr: Rc<dyn PaneRuntime>,
    pub scanner: Rc<ProcessScanner>,
    pub table: Rc<dyn ProcessTable>,
    pub run_id: i64,
    pub socket_path: String,
    pub env: Vec<(String, String)>,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub paused: Rc<dyn Fn() -> bool>,
    pub stopping: Rc<dyn Fn() -> bool>,
    pub kill_grace_ms: u64,
}

fn agent_args(profile: &HarnessProfile) -> Vec<String> {
    let flag = if profile.kind == HarnessKind::Codex {
        "-m"
    } else {
        "--model"
    };
    let mut args = Vec::new();
    if let Some(model) = profile.model.as_ref().filter(|model| !model.is_empty()) {
        args.push(flag.to_string());
        args.push(model.clone());
    }
    args.extend(profile.args.clone().unwrap_or_default());
    if profile.kind == HarnessKind::Codex && !sets_config(&args, UPDATE_CHECK_KEY) {
        args = before_end(args, vec!["-c".into(), format!("{UPDATE_CHECK_KEY}=false")]);
    }
    args
}

const UPDATE_CHECK_KEY: &str = "check_for_update_on_startup";

/// How long a thread's agent start may take. A loaded host takes 15-37 s to
/// show a Claude Code status report, and a Codex first launch is slower still,
/// so every harness gets more than the runtime's 30 s default.
pub const THREAD_START_TIMEOUT_MS: i64 = 90_000;

/// The agent start timeout a thread pane asks for, whatever its harness.
pub fn start_timeout_ms(_harness: &HarnessProfile) -> Option<i64> {
    Some(THREAD_START_TIMEOUT_MS)
}

/// Whether an arg before any `--` sets the Codex config `key`: `-c key=v`,
/// `--config key=v`, `--config=key=v` or `-ckey=v`.
fn sets_config(args: &[String], key: &str) -> bool {
    let (head, _) = split_args(args);
    head.iter().enumerate().any(|(index, arg)| {
        let value = if arg == "-c" || arg == "--config" {
            head.get(index + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--config=")
                .or_else(|| arg.strip_prefix("-c=").or_else(|| arg.strip_prefix("-c")))
        };
        value
            .and_then(|value| value.split_once('='))
            .is_some_and(|(name, _)| name.trim() == key)
    })
}

/// `paneArgs`: the agent's args, with `--name <title>` for Claude Code so
/// Remote Control lists the pane under its fleet title, unless the profile
/// names it already.
pub fn pane_args(profile: &HarnessProfile, title: &str) -> Vec<String> {
    let mut args = agent_args(profile);
    let named = args
        .iter()
        .any(|arg| arg == "-n" || arg == "--name" || arg.starts_with("--name="));
    if profile.kind == HarnessKind::Claude && !named {
        args.extend(["--name".to_string(), title.to_string()]);
    }
    args
}

fn check_integer(value: i64, max: i64, what: &str) -> CallResult<()> {
    if value < 1 || value > max {
        return Err(CallError::range(format!(
            "{what} must be an integer from 1 to {max}"
        )));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Proof {
    Ok,
    Gone,
    Unknown,
}

struct Held {
    panes: Rc<Panes>,
    id: u64,
    done: Done,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.panes
            .pending
            .borrow_mut()
            .retain(|(id, _)| *id != self.id);
        self.done.finish();
    }
}

struct Unreap(Rc<Panes>);

impl Drop for Unreap {
    fn drop(&mut self) {
        if let Some(done) = self.0.reaped.borrow_mut().take() {
            done.finish();
        }
    }
}

struct ForeignSession {
    id: String,
    root_pid: i32,
    root_started_at_ms: f64,
    tracker: Rc<Tracker>,
    needs_runtime_proof: bool,
    _untrack: Subscription,
}

pub struct Panes {
    deps: PaneDeps,
    panes: RefCell<HashMap<String, Rc<Pane>>>,
    foreign: RefCell<HashMap<String, ForeignSession>>,
    surviving: RefCell<HashMap<String, Rc<Tracker>>>,
    pending: RefCell<Vec<(u64, Done)>>,
    next_hold: Cell<u64>,
    next_seq: Cell<u64>,
    version: RefCell<Option<String>>,
    reap_failure: RefCell<Option<String>>,
    tab_failure: RefCell<Option<String>>,
    /// Tabs the last pass saw idle, by workspace.
    idle_tabs: RefCell<HashMap<String, HashSet<String>>>,
    reaping: RefCell<Option<JoinHandle<()>>>,
    reaped: RefCell<Option<Done>>,
    scan_subscription: RefCell<Option<Subscription>>,
    topics: RefCell<HashMap<String, Rc<Mutex<()>>>>,
    observation: RefCell<Option<Rc<Observation>>>,
    observation_tasks: RefCell<Vec<JoinHandle<()>>>,
    observation_stopped: Cell<bool>,
    failed_starts: RefCell<FailedStarts>,
}

/// The last failed start of each thread or agent: its error without the
/// numbers, how many times in a row it came back, and when.
#[derive(Default)]
struct FailedStarts(HashMap<String, (String, u32, i64)>);

impl FailedStarts {
    /// What the log says of one more: its error, then how many times the same
    /// one came back, at each power of two. A number in it may differ, as a
    /// process id does at each start.
    fn told(&mut self, subject: &str, error: &str, now: i64) -> Option<String> {
        self.0.retain(|_, (_, _, at)| now - *at <= START_GAP_MS);
        let (last, times, at) = self.0.entry(subject.to_string()).or_default();
        let same = error.replace(|one: char| one.is_ascii_digit(), "");
        if *last != same {
            (*last, *times) = (same, 0);
        }
        (*times, *at) = (*times + 1, now);
        match *times {
            1 => Some(error.to_string()),
            times if times.is_power_of_two() => {
                Some(format!("the same error {times} times in a row"))
            }
            _ => None,
        }
    }
}

fn label(name: &str, thread: Option<&ThreadRecord>) -> String {
    format!(
        "{LABEL_PREFIX}{}",
        match thread {
            Some(thread) => format!("{}/{}", thread.project, thread.slug),
            None => name.to_string(),
        }
    )
}

enum Opened {
    Workspace(String, String),
    Tab(String),
}

pub fn create_panes(deps: PaneDeps) -> Rc<Panes> {
    let panes = Rc::new(Panes {
        deps,
        panes: RefCell::new(HashMap::new()),
        foreign: RefCell::new(HashMap::new()),
        surviving: RefCell::new(HashMap::new()),
        pending: RefCell::new(Vec::new()),
        next_hold: Cell::new(0),
        next_seq: Cell::new(0),
        version: RefCell::new(None),
        reap_failure: RefCell::new(None),
        tab_failure: RefCell::new(None),
        idle_tabs: RefCell::new(HashMap::new()),
        reaping: RefCell::new(None),
        reaped: RefCell::new(None),
        scan_subscription: RefCell::new(None),
        topics: RefCell::new(HashMap::new()),
        observation: RefCell::new(None),
        observation_tasks: RefCell::new(Vec::new()),
        observation_stopped: Cell::new(false),
        failed_starts: RefCell::default(),
    });
    let weak = Rc::downgrade(&panes);
    let subscription = panes.deps.scanner.on_scan_every(
        SHELL_OBSERVATION_INTERVAL,
        Rc::new(move |snapshot: &Snapshot| {
            if let Some(panes) = weak.upgrade() {
                panes.on_scan(snapshot);
            }
        }),
    );
    *panes.scan_subscription.borrow_mut() = Some(subscription);
    panes
}

impl Panes {
    fn log(&self, line: &str) {
        (self.deps.log)(line);
    }

    fn hold<T, F: Future<Output = T>>(
        self: &Rc<Self>,
        work: F,
    ) -> impl Future<Output = T> + use<T, F> {
        let id = self.next_hold.get() + 1;
        self.next_hold.set(id);
        let done = Done::new();
        self.pending.borrow_mut().push((id, done.clone()));
        let held = Held {
            panes: Rc::clone(self),
            id,
            done,
        };
        async move {
            let out = work.await;
            drop(held);
            out
        }
    }

    fn spawn_held<F: Future<Output = ()> + 'static>(self: &Rc<Self>, work: F) {
        let held = self.hold(work);
        spawn_eager(held);
    }

    fn pending_any(&self) -> bool {
        !self.pending.borrow().is_empty()
    }

    fn stopping(&self) -> bool {
        (self.deps.stopping)()
    }

    fn paused(&self) -> bool {
        (self.deps.paused)()
    }

    fn register(
        &self,
        id: &str,
        workspace_id: &str,
        pane_id: &str,
        tracker: Rc<Tracker>,
        root_started_at_ms: Option<f64>,
        starting: bool,
    ) -> Rc<Pane> {
        self.observation.borrow_mut().take();
        let seq = self.next_seq.get();
        self.next_seq.set(seq + 1);
        let pane = Rc::new(Pane {
            seq,
            id: id.to_string(),
            workspace_id: workspace_id.to_string(),
            pane_id: pane_id.to_string(),
            root_pid: tracker.root(),
            root_started_at_ms,
            untrack: RefCell::new(Some(self.deps.scanner.add(Rc::clone(&tracker)))),
            tracker,
            starting: Cell::new(starting),
            dialog: Cell::new(false),
            closing: Cell::new(false),
            closed: Cell::new(false),
            finished: Done::new(),
        });
        self.panes
            .borrow_mut()
            .insert(pane.id.clone(), Rc::clone(&pane));
        pane
    }

    async fn finish(
        &self,
        pane: &Pane,
        outcome: SessionOutcome,
        grace_ms: u64,
    ) -> Result<bool, StorageError> {
        self.observation.borrow_mut().take();
        if pane.closed.replace(true) {
            return Ok(false);
        }
        let mut closing = Closing {
            panes: self,
            pane,
            outcome: Some(outcome),
        };
        let stopping = Rc::clone(&self.deps.stopping);
        terminate(Rc::clone(&pane.tracker), grace_ms, move |tracker| {
            stopping() || tracker.survivors().is_empty()
        })
        .await;
        let deadline = Instant::now() + Duration::from_millis(KILL_GRACE_MS);
        let mut left = pane.tracker.survivors();
        while !left.is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
            // Shutdown skips discovery after SIGKILL, but still lets the
            // already-signalled processes finish exiting.
            if !(self.deps.stopping)() {
                pane.tracker.scan(None);
            }
            left = pane.tracker.survivors();
        }
        if !left.is_empty() {
            self.surviving
                .borrow_mut()
                .insert(pane.id.clone(), Rc::clone(&pane.tracker));
            self.log(&format!(
                "pane session {}: {left:?} outlive SIGKILL",
                pane.id
            ));
        }
        closing.close()?;
        Ok(left.is_empty())
    }

    pub fn has_survivors(&self, id: &str) -> bool {
        let mut surviving = self.surviving.borrow_mut();
        surviving.retain(|_, tracker| !tracker.survivors().is_empty());
        surviving.contains_key(id)
    }

    fn alive(&self, pane: &Pane) -> bool {
        self.shell_alive(pane.root_pid, pane.root_started_at_ms)
    }

    fn shell_alive(&self, pid: i32, started_at_ms: Option<f64>) -> bool {
        self.deps
            .table
            .process_info(pid)
            .map(|info| info.started_at_ms)
            == started_at_ms
    }

    async fn prove(&self, pane: &Pane) -> Result<Proof, RuntimeError> {
        self.prove_shell(&pane.pane_id, pane.root_pid, pane.root_started_at_ms)
            .await
    }

    async fn prove_shell(
        &self,
        pane_id: &str,
        root_pid: i32,
        started_at_ms: Option<f64>,
    ) -> Result<Proof, RuntimeError> {
        if !self.shell_alive(root_pid, started_at_ms) {
            return Ok(Proof::Gone);
        }
        match self.deps.herdr.pane_process_info(pane_id).await {
            Ok(info) => Ok(
                if info.shell_pid == Some(i64::from(root_pid))
                    && self.shell_alive(root_pid, started_at_ms)
                {
                    Proof::Ok
                } else {
                    Proof::Gone
                },
            ),
            Err(error) if error.code == runtime_code::PANE_NOT_FOUND => Ok(Proof::Gone),
            Err(error) => Err(error),
        }
    }

    pub fn runtime_name(&self) -> &'static str {
        self.deps.herdr.name()
    }

    fn owns_runtime(&self, session: &SessionRecord) -> bool {
        session.runtime.as_deref() == Some(self.runtime_name())
    }

    fn open(&self, id: &str) -> CallResult<Rc<Pane>> {
        match self.panes.borrow().get(id) {
            Some(pane) if !pane.closed.get() => Ok(Rc::clone(pane)),
            _ => Err(CallError::range(format!("no open pane session {id}"))),
        }
    }

    async fn proven(&self, id: &str) -> CallResult<Rc<Pane>> {
        let pane = self.open(id)?;
        if self.prove(&pane).await.map_err(CallError::from)? == Proof::Gone {
            return Err(CallError::other(format!("pane session {id} is gone")));
        }
        Ok(pane)
    }

    /// Closes the session's workspace, or only its pane while the workspace
    /// holds another pane than idle shells: one the owner opened there.
    async fn close_quietly(&self, workspace_id: &str, pane_id: Option<&str>, id: &str) {
        if let Some(pane_id) = pane_id {
            let shared = self
                .holds_others(workspace_id, Some(pane_id), &mut ReapPass::default())
                .await;
            if let Err(error) = &shared {
                self.log(&format!(
                    "pane session {id}: cannot list the panes of workspace {workspace_id}: {}",
                    error.message
                ));
            }
            if !matches!(shared, Ok(false)) {
                match self.deps.herdr.pane_close(pane_id).await {
                    Ok(()) => self.log(&format!(
                        "pane session {id}: closed its pane {pane_id}, leaving workspace {workspace_id} to its other panes"
                    )),
                    Err(error) => self.log(&format!(
                        "pane session {id}: cannot close pane {pane_id}: {}",
                        error.message
                    )),
                }
                return;
            }
        }
        if let Err(error) = self.deps.herdr.workspace_close(workspace_id).await {
            self.log(&format!(
                "pane session {id}: cannot close workspace {workspace_id}: {}",
                error.message
            ));
        }
    }

    async fn close_proven(&self, pane: &Pane) -> Proof {
        pane.closing.set(true);
        let proof = match self.prove(pane).await {
            Ok(proof) => proof,
            Err(error) => {
                self.log(&format!(
                    "pane session {}: identity proof failed: {}",
                    pane.id, error.message
                ));
                Proof::Unknown
            }
        };
        if proof == Proof::Ok {
            self.close_quietly(&pane.workspace_id, Some(&pane.pane_id), &pane.id)
                .await;
        } else if proof == Proof::Gone && !self.alive(pane) {
            self.close_after_shell_death(pane).await;
        }
        proof
    }

    pub async fn end(self: &Rc<Self>, id: &str) -> CallResult<&'static str> {
        self.end_with_proof(id).await.map(|(result, _)| result)
    }

    pub async fn end_with_proof(self: &Rc<Self>, id: &str) -> CallResult<(&'static str, bool)> {
        let finishing = self
            .panes
            .borrow()
            .get(id)
            .filter(|pane| pane.closed.get())
            .map(|pane| pane.finished.clone());
        if let Some(finished) = finishing {
            finished.wait().await;
            return Ok(("ended", false));
        }
        let pane = self.open(id)?;
        if pane.closing.get() {
            return Err(CallError::range(format!(
                "pane session {id} is already closing"
            )));
        }
        let reply = Rc::new(Reply {
            result: RefCell::new(None),
            on_fatal: Rc::clone(&self.deps.on_fatal),
        });
        let slot = Rc::clone(&reply);
        let panes = Rc::clone(self);
        spawn_eager(self.hold(async move {
            let proof = panes.close_proven(&pane).await;
            let outcome = if proof == Proof::Gone {
                SessionOutcome::Gone
            } else {
                SessionOutcome::Ended
            };
            let ended = panes.finish(&pane, outcome, panes.deps.kill_grace_ms).await;
            *slot.result.borrow_mut() = Some(ended.map(|gone| {
                let result = if proof == Proof::Gone {
                    "gone"
                } else {
                    "ended"
                };
                (result, gone && proof != Proof::Unknown)
            }));
        }))
        .wait()
        .await;
        let taken = reply.result.borrow_mut().take();
        taken.map_or_else(
            || {
                Err(CallError::other(format!(
                    "pane session {id}: its close stopped with the daemon"
                )))
            },
            |ended| ended.map_err(CallError::from),
        )
    }

    async fn close_after_shell_death(&self, pane: &Pane) {
        match self.deps.herdr.pane_process_info(&pane.pane_id).await {
            Ok(info) => {
                if info.shell_pid.is_none() {
                    self.log(&format!(
                        "pane session {}: its pane reports no shell, left open",
                        pane.id
                    ));
                    return;
                }
                if info.shell_pid != Some(pane.root_pid as i64) {
                    self.log(&format!(
                        "pane session {}: its pane runs another shell, left open",
                        pane.id
                    ));
                    return;
                }
            }
            Err(error) => {
                if error.code != runtime_code::PANE_NOT_FOUND {
                    self.log(&format!(
                        "pane session {}: cannot check its pane: {}",
                        pane.id, error.message
                    ));
                }
                return;
            }
        }
        self.close_quietly(&pane.workspace_id, Some(&pane.pane_id), &pane.id)
            .await;
    }

    fn on_scan(self: &Rc<Self>, snapshot: &Snapshot) {
        let open = self.in_order();
        for pane in open {
            let seen = snapshot.get(&pane.root_pid).map(|info| info.started_at_ms);
            if pane.starting.get()
                || pane.closing.get()
                || pane.closed.get()
                || seen == pane.root_started_at_ms
                || self.alive(&pane)
            {
                continue;
            }
            self.log(&format!(
                "pane session {}: its shell {} exited",
                pane.id, pane.root_pid
            ));
            let me = Rc::clone(self);
            self.spawn_held(async move {
                if let Err(error) = me
                    .finish(&pane, SessionOutcome::Ended, me.deps.kill_grace_ms)
                    .await
                {
                    (me.deps.on_fatal)(&error);
                    return;
                }
                me.close_after_shell_death(&pane).await;
            });
        }
        let finished_foreign: Vec<String> = self
            .foreign
            .borrow()
            .values()
            .filter(|session| {
                let seen = snapshot
                    .get(&session.root_pid)
                    .map(|info| info.started_at_ms);
                let live_now = self
                    .deps
                    .table
                    .process_info(session.root_pid)
                    .map(|info| info.started_at_ms);
                seen != Some(session.root_started_at_ms)
                    && live_now != Some(session.root_started_at_ms)
                    && session.tracker.survivors().is_empty()
            })
            .map(|session| session.id.clone())
            .collect();
        for id in finished_foreign {
            self.foreign.borrow_mut().remove(&id);
            self.log(&format!(
                "pane session {id}: foreign runtime process exited"
            ));
            if let Err(error) = self.deps.storage.end_session(
                &id,
                &SessionEnd {
                    outcome: SessionOutcome::Gone,
                    exit_code: None,
                    tokens: None,
                },
            ) {
                (self.deps.on_fatal)(&error);
            }
        }
    }

    fn thread_of(&self, thread: Option<&str>) -> Result<Option<ThreadRecord>, StorageError> {
        match thread.filter(|thread| !thread.is_empty()) {
            Some(thread) => self.deps.storage.thread(thread),
            None => Ok(None),
        }
    }

    fn label_of(&self, name: &str, thread: Option<&str>) -> Result<String, StorageError> {
        Ok(label(name, self.thread_of(thread)?.as_ref()))
    }

    fn topic_root(&self, thread: Option<&str>) -> Result<Option<ThreadRecord>, StorageError> {
        let Some(record) = self.thread_of(thread)? else {
            return Ok(None);
        };
        Ok(match &record.parent {
            Some(parent) if !self.deps.storage.is_orphan(&record)? => {
                self.deps.storage.thread(parent)?.or(Some(record))
            }
            _ => Some(record),
        })
    }

    fn topic_workspace(&self, root: &str) -> Result<Option<String>, StorageError> {
        let mut members = vec![root.to_string()];
        members.extend(
            self.deps
                .storage
                .thread_children(root)?
                .into_iter()
                .map(|child| child.id),
        );
        let open: Vec<SessionRecord> = self
            .deps
            .storage
            .open_sessions()?
            .into_iter()
            .filter(|session| self.owns_runtime(session))
            .collect();
        Ok(members.iter().find_map(|member| {
            open.iter()
                .filter(|session| session.thread.as_deref() == Some(member))
                .find_map(|session| session.workspace_id.clone())
        }))
    }

    fn topic_lock(&self, root: &str) -> Rc<Mutex<()>> {
        Rc::clone(
            self.topics
                .borrow_mut()
                .entry(root.to_string())
                .or_insert_with(|| Rc::new(Mutex::new(()))),
        )
    }

    fn release_topic(&self, root: &str) {
        let mut topics = self.topics.borrow_mut();
        if topics
            .get(root)
            .is_some_and(|lock| Rc::strong_count(lock) == 1)
        {
            topics.remove(root);
        }
    }

    async fn open_pane(
        &self,
        request: &PaneRequest,
        env: &[(String, String)],
        root: Option<&ThreadRecord>,
        opened: &mut Option<Opened>,
    ) -> CallResult<Result<WorkspaceCreated, String>> {
        let thread = self.thread_of(request.thread.as_deref())?;
        let borrowed = match root {
            Some(root) => self.topic_workspace(&root.id)?,
            None => None,
        };
        if let Some(workspace) = borrowed {
            let tab_label = thread
                .as_ref()
                .map_or_else(|| request.name.clone(), |thread| thread.slug.clone());
            match self
                .deps
                .herdr
                .tab_create(&workspace, &request.cwd, &tab_label, env)
                .await
            {
                Ok(created) => {
                    *opened = Some(Opened::Tab(created.tab_id.clone()));
                    return Ok(Ok(created));
                }
                Err(error) => self.log(&format!(
                    "pane {}: cannot open a tab in workspace {workspace}, opening a workspace: {}",
                    request.name, error.message
                )),
            }
        }
        let workspace_label = label(&request.name, root.or(thread.as_ref()));
        match self
            .deps
            .herdr
            .workspace_create(&request.cwd, &workspace_label, env)
            .await
        {
            Ok(created) => {
                *opened = Some(Opened::Workspace(
                    created.workspace_id.clone(),
                    created.pane_id.clone(),
                ));
                Ok(Ok(created))
            }
            Err(error) => Ok(Err(error.message)),
        }
    }

    async fn check_version(&self) -> Result<Option<String>, RuntimeError> {
        let cached = self.version.borrow().clone();
        let version = match cached {
            Some(version) => version,
            None => {
                let version = self.deps.herdr.version().await?;
                *self.version.borrow_mut() = Some(version.clone());
                version
            }
        };
        Ok(self.deps.herdr.untested_version(&version))
    }

    async fn end_paused(&self, started: &Pane) -> Result<PaneStartResult, StorageError> {
        let proof = self.close_proven(started).await;
        self.finish(
            started,
            if proof == Proof::Gone {
                SessionOutcome::Gone
            } else {
                SessionOutcome::Interrupted
            },
            self.deps.kill_grace_ms,
        )
        .await?;
        Ok(PaneStartResult::Paused)
    }

    fn ready(&self, started: &Pane, id: &str, blocked: bool) -> Result<PaneStartResult, String> {
        if started.closed.get() {
            return Err("the session ended while starting".into());
        }
        if !self.alive(started) {
            return Err("the pane shell exited".into());
        }
        started.starting.set(false);
        let session_id = id.to_string();
        Ok(if blocked {
            PaneStartResult::Blocked { session_id }
        } else {
            PaneStartResult::Started { session_id }
        })
    }

    async fn start_agent(
        &self,
        request: &PaneRequest,
        args: &[String],
        pane_id: &str,
        started: &Pane,
        shell_deadline: i64,
    ) -> Result<(), RuntimeError> {
        loop {
            let error = match self
                .deps
                .herdr
                .agent_start(AgentStart {
                    name: &request.name,
                    kind: request.harness.kind.as_str(),
                    pane_id,
                    timeout_ms: request.timeout_ms.map(|ms| ms as u64),
                    args,
                })
                .await
            {
                Ok(_) => return Ok(()),
                Err(error) => error,
            };
            if error.code != runtime_code::PANE_BUSY
                || now_ms() >= shell_deadline
                || started.closed.get()
                || !self.alive(started)
            {
                return Err(error);
            }
            tokio::time::sleep(Duration::from_millis(SHELL_READY_POLL_MS)).await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn drive(
        &self,
        id: &str,
        request: &PaneRequest,
        args: &[String],
        opened: &mut Option<Opened>,
        pane_slot: &mut Option<Rc<Pane>>,
    ) -> CallResult<Result<PaneStartResult, String>> {
        let created_at = self.deps.table.now_ms();
        let mut env = self.deps.env.clone();
        env.push(("FLEET_SESSION_ID".to_string(), id.to_string()));
        env.push(("FLEET_SOCKET".to_string(), self.deps.socket_path.clone()));
        if let Some(thread) = &request.thread {
            env.push(("FLEET_THREAD".to_string(), thread.clone()));
        }
        let root = self.topic_root(request.thread.as_deref())?;
        let lock = root.as_ref().map(|root| self.topic_lock(&root.id));
        let guard = match &lock {
            Some(lock) => Some(lock.lock().await),
            None => None,
        };
        let created = self.open_pane(request, &env, root.as_ref(), opened).await;
        let recorded = match created {
            Ok(Ok(created)) => self
                .deps
                .storage
                .set_session_pane(
                    id,
                    &created.workspace_id,
                    &created.pane_id,
                    self.deps.herdr.name(),
                )
                .map(|()| Ok(created))
                .map_err(CallError::from),
            other => other,
        };
        drop(guard);
        drop(lock);
        if let Some(root) = &root {
            self.release_topic(&root.id);
        }
        let created = match recorded? {
            Ok(created) => created,
            Err(error) => return Ok(Err(error)),
        };
        let shell_pid = match self.deps.herdr.pane_process_info(&created.pane_id).await {
            Ok(info) => match info.shell_pid {
                Some(pid) => pid as i32,
                None => return Ok(Err("the pane reports no shell pid".into())),
            },
            Err(error) => return Ok(Err(error.message)),
        };
        let Some(info) = self.deps.table.process_info(shell_pid) else {
            return Ok(Err(format!("cannot read the pane shell {shell_pid}")));
        };
        if info.pgid != shell_pid || info.sid != shell_pid {
            return Ok(Err(format!(
                "the pane shell {shell_pid} does not lead its own process group and session"
            )));
        }
        if info.started_at_ms < created_at - SHELL_START_SLACK_MS {
            return Ok(Err(format!(
                "the pane shell {shell_pid} predates the workspace"
            )));
        }
        let tracker = Rc::new(Tracker::new(Rc::clone(&self.deps.table), shell_pid));
        if tracker.root_started_at_ms() != Some(info.started_at_ms) {
            return Ok(Err(format!(
                "the pane shell {shell_pid} changed while registering"
            )));
        }
        self.deps
            .storage
            .set_session_process(id, shell_pid as i64, Some(info.started_at_ms))?;
        let pane = self.register(
            id,
            &created.workspace_id,
            &created.pane_id,
            Rc::clone(&tracker),
            Some(info.started_at_ms),
            true,
        );
        *pane_slot = Some(Rc::clone(&pane));
        if let Some(id) = &request.thread
            && self.deps.storage.mission_holds_thread(id)?
        {
            return Ok(Ok(self.end_paused(&pane).await?));
        }
        let shell_deadline = now_ms() + SHELL_READY_TIMEOUT_MS;
        match self
            .start_agent(request, args, &created.pane_id, &pane, shell_deadline)
            .await
        {
            Ok(()) => {}
            Err(error)
                if error.code == runtime_code::AGENT_NOT_READY
                    || (error.code == runtime_code::TIMEOUT
                        && self.shows_trust_dialog(&created.pane_id).await) =>
            {
                pane.dialog.set(error.code == runtime_code::TIMEOUT);
                self.log(&format!("pane session {id}: the agent shows a dialog"));
                if self.paused() {
                    return Ok(Ok(self.end_paused(&pane).await?));
                }
                return Ok(self.ready(&pane, id, true));
            }
            Err(error) => return Ok(Err(error.message)),
        }
        if !self.alive(&pane) {
            return Ok(Err("the pane shell exited".into()));
        }
        if self.paused() {
            return Ok(Ok(self.end_paused(&pane).await?));
        }
        let after = match self.deps.herdr.pane_process_info(&created.pane_id).await {
            Ok(after) => after,
            Err(error) => return Ok(Err(error.message)),
        };
        tracker.scan(None);
        let leader = after.foreground_process_group_id.map(|pid| pid as i32);
        let leader_info = leader.and_then(|pid| self.deps.table.process_info(pid));
        let inside = match (leader, &leader_info) {
            (Some(leader), Some(leader_info)) => {
                leader != shell_pid && tracker.matches(leader, leader_info.started_at_ms)
            }
            _ => false,
        };
        if !inside {
            return Ok(Err("the agent does not run inside the pane shell".into()));
        }
        if self.paused() {
            return Ok(Ok(self.end_paused(&pane).await?));
        }
        Ok(self.ready(&pane, id, false))
    }

    async fn launch(
        self: &Rc<Self>,
        request: &PaneRequest,
        before_launch: Option<BeforePaneLaunch>,
    ) -> CallResult<PaneStartResult> {
        let failed = |error: String| Ok(PaneStartResult::Failed { error });
        if let Some(id) = &request.thread
            && self.deps.storage.mission_holds_thread(id)?
        {
            return Ok(PaneStartResult::Paused);
        }
        if !request.cwd.starts_with('/') || !is_directory(&request.cwd) {
            return failed(format!("cwd is not an absolute directory: {}", request.cwd));
        }
        if self.stopping() {
            return failed("daemon stopped".into());
        }
        if self.paused() {
            return Ok(PaneStartResult::Paused);
        }
        let checked = async {
            if let Some(refused) = self.check_version().await? {
                return Ok::<Option<String>, RuntimeError>(Some(refused));
            }
            if !self.deps.herdr.server_running().await? {
                return Ok(Some(RUNTIME_DOWN.to_string()));
            }
            if self.deps.herdr.agent_get(&request.name).await?.is_some() {
                return Ok(Some(format!("agent name in use: {}", request.name)));
            }
            Ok(None)
        }
        .await;
        match checked {
            Ok(Some(error)) => return failed(error),
            Ok(None) => {}
            Err(error) => return failed(error.message),
        }

        let id = uuid_v4();
        if let Some(prepare) = before_launch
            && let Err(error) = prepare(&id, &request.harness)
        {
            return failed(error);
        }
        self.deps.storage.begin_labeled_session(
            &id,
            self.deps.run_id,
            request.harness.kind.as_str(),
            Some(&PaneFields {
                agent_name: request.name.clone(),
                cwd: request.cwd.clone(),
                thread: request.thread.clone(),
            }),
            request.agent.as_deref(),
            None,
            None,
            &request.label,
        )?;
        let label = self.label_of(&request.name, request.thread.as_deref())?;
        let args = pane_args(&request.harness, &label);
        self.deps.storage.set_session_args(&id, &args)?;
        let mut opened: Option<Opened> = None;
        let mut pane: Option<Rc<Pane>> = None;
        let root = self.topic_root(request.thread.as_deref())?;
        let subject = match request.thread.as_deref() {
            Some(thread) => format!("thread {thread}"),
            None => format!(
                "agent {}",
                request.agent.as_deref().unwrap_or(&request.name)
            ),
        };
        match self
            .drive(&id, request, &args, &mut opened, &mut pane)
            .await?
        {
            Ok(result) => {
                self.failed_starts.borrow_mut().0.remove(&subject);
                Ok(result)
            }
            Err(error) => {
                let error = match &pane {
                    Some(pane) => self.with_screen(&pane.pane_id, error).await,
                    None => error,
                };
                let told = self
                    .failed_starts
                    .borrow_mut()
                    .told(&subject, &error, now_ms());
                if let Some(told) = told {
                    self.log(&format!(
                        "pane session {id} for {subject} failed to start: {told}"
                    ));
                }
                if let Some(pane) = pane {
                    self.close_proven(&pane).await;
                    self.finish(&pane, SessionOutcome::SpawnFailed, self.deps.kill_grace_ms)
                        .await?;
                } else {
                    match &opened {
                        Some(Opened::Workspace(workspace, pane_id)) => {
                            let lock = root.as_ref().map(|root| self.topic_lock(&root.id));
                            let guard = match &lock {
                                Some(lock) => Some(lock.lock().await),
                                None => None,
                            };
                            self.close_quietly(workspace, Some(pane_id), &id).await;
                            drop(guard);
                            drop(lock);
                            if let Some(root) = &root {
                                self.release_topic(&root.id);
                            }
                        }
                        Some(Opened::Tab(tab)) => {
                            if let Err(error) = self.deps.herdr.tab_close(tab).await {
                                self.log(&format!(
                                    "pane session {id}: cannot close tab {tab}: {}",
                                    error.message
                                ));
                            }
                        }
                        None => {}
                    }
                    self.deps.storage.end_session(
                        &id,
                        &SessionEnd {
                            outcome: SessionOutcome::SpawnFailed,
                            exit_code: None,
                            tokens: None,
                        },
                    )?;
                }
                failed(error)
            }
        }
    }

    async fn shows_trust_dialog(&self, pane_id: &str) -> bool {
        let options = ReadOptions {
            source: ReadSource::Recent,
            lines: FAILED_SCREEN_LINES,
            ansi: false,
        };
        self.deps
            .herdr
            .agent_read(pane_id, options)
            .await
            .is_ok_and(|screen| is_trust_dialog(&screen))
    }

    async fn with_screen(&self, pane_id: &str, error: String) -> String {
        let options = ReadOptions {
            source: ReadSource::Recent,
            lines: MAX_READ_LINES as u64,
            ansi: false,
        };
        let screen = self
            .deps
            .herdr
            .agent_read(pane_id, options)
            .await
            .unwrap_or_default();
        let shown = screen_end(&screen);
        if shown.is_empty() {
            return error;
        }
        format!("{error}; the pane shows: {shown}")
    }

    /// What a pane of a fleet workspace runs, for the panes fleet may close.
    async fn spare(&self, pane: &PaneEntry, parents: &HashSet<i32>) -> Result<Spare, RuntimeError> {
        if pane.agent.is_some() {
            return Ok(Spare::Busy);
        }
        let info = self.deps.herdr.pane_process_info(&pane.pane_id).await?;
        // A shell that ran `exec vim` keeps its pid: its name tells.
        let shell_runs = |shell: i64| {
            info.processes.iter().any(|process| {
                process.pid == shell && SHELLS.contains(&process.name.trim_start_matches('-'))
            })
        };
        Ok(match info.shell_pid {
            Some(shell)
                if info.foreground_process_group_id == Some(shell)
                    && !parents.contains(&(shell as i32))
                    && shell_runs(shell) =>
            {
                Spare::IdleShell
            }
            _ => Spare::Busy,
        })
    }

    fn parents(&self) -> Result<HashSet<i32>, RuntimeError> {
        Ok(self
            .deps
            .table
            .list_pids()
            .map_err(|error| RuntimeError {
                code: String::new(),
                message: error.0,
            })?
            .into_iter()
            .filter_map(|pid| self.deps.table.process_info(pid).map(|info| info.ppid))
            .collect())
    }

    async fn read_parents(&self) -> Result<HashSet<i32>, RuntimeError> {
        let parents = self.deps.table.parent_pids();
        let snapshot = self.deps.table.snapshot_reader();
        if parents.is_some() || snapshot.is_some() {
            return tokio::task::spawn_blocking(move || {
                if let Some(read) = parents {
                    return read();
                }
                let table = snapshot.expect("snapshot reader")()?;
                Ok(table.values().map(|info| info.ppid).collect())
            })
            .await
            .map_err(|error| RuntimeError {
                code: String::new(),
                message: format!("process snapshot worker: {error}"),
            })?
            .map_err(|error| RuntimeError {
                code: String::new(),
                message: error.0,
            });
        }
        self.parents()
    }

    async fn first_panes(
        &self,
        id: &str,
        pass: &mut ReapPass,
    ) -> Result<Vec<PaneEntry>, RuntimeError> {
        if let Some(panes) = pass.panes.remove(id) {
            return Ok(panes);
        }
        self.deps.herdr.pane_list(id).await
    }

    async fn pass_parents<'a>(
        &self,
        pass: &'a mut ReapPass,
    ) -> Result<&'a HashSet<i32>, RuntimeError> {
        if pass.parents.is_none() {
            pass.parents = Some(self.read_parents().await?);
        }
        Ok(pass.parents.as_ref().expect("loaded"))
    }

    /// Whether the workspace holds a pane other than `own` and idle shells.
    async fn holds_others(
        &self,
        workspace_id: &str,
        own: Option<&str>,
        pass: &mut ReapPass,
    ) -> Result<bool, RuntimeError> {
        let sessions = self
            .deps
            .storage
            .open_sessions()
            .map_err(|error| RuntimeError {
                code: String::new(),
                message: error.to_string(),
            })?;
        if sessions.iter().any(|session| {
            session.runtime.is_none() && session.workspace_id.as_deref() == Some(workspace_id)
        }) {
            return Ok(true);
        }
        let fleet: HashSet<String> = sessions
            .into_iter()
            .filter(|session| self.owns_runtime(session))
            .filter_map(|session| session.pane_id)
            .collect();
        let cached = pass.panes.contains_key(workspace_id);
        let has_candidate = self
            .first_panes(workspace_id, pass)
            .await?
            .into_iter()
            .filter(|pane| Some(pane.pane_id.as_str()) != own)
            .try_fold(false, |_, pane| {
                if fleet.contains(&pane.pane_id) || pane.agent.is_some() {
                    return Err(());
                }
                Ok(true)
            });
        match has_candidate {
            Err(()) => return Ok(true),
            Ok(false) if !cached => return Ok(false),
            Ok(_) => {}
        }
        let reused = pass.parents.is_some();
        let parents = self.pass_parents(pass).await?;
        let sessions = self
            .deps
            .storage
            .open_sessions()
            .map_err(|error| RuntimeError {
                code: String::new(),
                message: error.to_string(),
            })?;
        if sessions.iter().any(|session| {
            session.runtime.is_none() && session.workspace_id.as_deref() == Some(workspace_id)
        }) {
            return Ok(true);
        }
        let fleet: HashSet<String> = sessions
            .into_iter()
            .filter(|session| self.owns_runtime(session))
            .filter_map(|session| session.pane_id)
            .collect();
        let mut idle = false;
        for pane in self.deps.herdr.pane_list(workspace_id).await? {
            if Some(pane.pane_id.as_str()) == own {
                continue;
            }
            if fleet.contains(&pane.pane_id) || self.spare(&pane, parents).await? == Spare::Busy {
                return Ok(true);
            }
            idle = true;
        }
        // A foreground shell can have started a background job since the
        // earlier workspace. Only a fresh parent set can authorize closing.
        if reused && idle {
            return Box::pin(self.holds_others(workspace_id, own, &mut ReapPass::default())).await;
        }
        Ok(false)
    }

    async fn close_idle_tabs_inner(
        &self,
        workspace_id: &str,
        kept: &HashSet<String>,
        pass: &mut ReapPass,
    ) -> Result<(), RuntimeError> {
        let idle_before = self
            .idle_tabs
            .borrow_mut()
            .remove(workspace_id)
            .unwrap_or_default();
        let first_panes = self.first_panes(workspace_id, pass).await?;
        let initial_panes: HashSet<String> = first_panes
            .iter()
            .map(|pane| pane.pane_id.clone())
            .collect();
        let mut tabs: Vec<(String, Vec<PaneEntry>)> = Vec::new();
        for pane in first_panes {
            match tabs.iter_mut().find(|(tab, _)| *tab == pane.tab_id) {
                Some((_, panes)) => panes.push(pane),
                None => tabs.push((pane.tab_id.clone(), vec![pane])),
            }
        }
        let has_candidate = tabs.iter().any(|(_, panes)| {
            !panes
                .iter()
                .any(|pane| kept.contains(&pane.pane_id) || pane.agent.is_some())
        });
        if !has_candidate {
            return Ok(());
        }
        let reused = pass.parents.is_some();
        let parents = self.pass_parents(pass).await?;
        if reused {
            let mut candidate = false;
            for (_, panes) in &tabs {
                let mut idle = true;
                for pane in panes {
                    if kept.contains(&pane.pane_id)
                        || self.spare(pane, parents).await? == Spare::Busy
                    {
                        idle = false;
                        break;
                    }
                }
                if idle {
                    candidate = true;
                    break;
                }
            }
            if !candidate {
                return Ok(());
            }
            pass.parents = Some(self.read_parents().await?);
        }
        let parents = pass.parents.as_ref().expect("loaded");
        if self.stopping() || self.pending_any() {
            return Ok(());
        }
        let sessions = self
            .deps
            .storage
            .open_sessions()
            .map_err(|error| RuntimeError {
                code: String::new(),
                message: error.to_string(),
            })?;
        if sessions.iter().any(|session| {
            session.runtime.is_none() && session.workspace_id.as_deref() == Some(workspace_id)
        }) {
            return Ok(());
        }
        let mut fresh_kept = kept.clone();
        for session in sessions {
            if self.owns_runtime(&session)
                && session.workspace_id.as_deref() == Some(workspace_id)
                && let Some(pane_id) = session.pane_id
            {
                fresh_kept.insert(pane_id);
            }
        }
        let mut fresh_tabs: Vec<(String, Vec<PaneEntry>)> = Vec::new();
        for pane in self.deps.herdr.pane_list(workspace_id).await? {
            match fresh_tabs.iter_mut().find(|(tab, _)| *tab == pane.tab_id) {
                Some((_, panes)) => panes.push(pane),
                None => fresh_tabs.push((pane.tab_id.clone(), vec![pane])),
            }
        }
        for (tab_id, panes) in fresh_tabs {
            let mut idle = true;
            for pane in &panes {
                if !initial_panes.contains(&pane.pane_id)
                    || fresh_kept.contains(&pane.pane_id)
                    || self.spare(pane, parents).await? != Spare::IdleShell
                {
                    idle = false;
                    break;
                }
            }
            if !idle || self.stopping() || self.pending_any() {
                continue;
            }
            // A tab just opened is idle until its command starts.
            if !idle_before.contains(&tab_id) {
                self.idle_tabs
                    .borrow_mut()
                    .entry(workspace_id.to_string())
                    .or_default()
                    .insert(tab_id);
                continue;
            }
            self.deps.herdr.tab_close(&tab_id).await?;
            self.log(&format!(
                "pane sessions: closed idle shell tab {tab_id} in {workspace_id}"
            ));
        }
        Ok(())
    }

    async fn close_idle_tabs(
        &self,
        workspace_id: &str,
        kept: &HashSet<String>,
        pass: &mut ReapPass,
    ) {
        match self.close_idle_tabs_inner(workspace_id, kept, pass).await {
            Ok(()) => *self.tab_failure.borrow_mut() = None,
            Err(error) => {
                let text = error.message;
                if self.tab_failure.borrow().as_deref() != Some(text.as_str()) {
                    self.log(&format!(
                        "pane sessions: cannot clean the tabs of {workspace_id}: {text}"
                    ));
                }
                *self.tab_failure.borrow_mut() = Some(text);
            }
        }
    }

    async fn reap(&self) -> Result<(), StorageError> {
        if self.pending_any() {
            return Ok(());
        }
        let crate::runtime::ReapInventory {
            mut workspaces,
            panes,
        } = match self.deps.herdr.reap_inventory().await {
            Ok(workspaces) => {
                *self.reap_failure.borrow_mut() = None;
                workspaces
            }
            Err(error) => {
                let text = error.message;
                if self.reap_failure.borrow().as_deref() != Some(text.as_str()) {
                    self.log(&format!(
                        "pane sessions: cannot list herdr workspaces: {text}"
                    ));
                }
                *self.reap_failure.borrow_mut() = Some(text);
                return Ok(());
            }
        };
        if self.stopping() {
            return Ok(());
        }
        let mut pass = ReapPass {
            panes,
            parents: None,
        };
        self.retry_legacy_sessions().await?;
        if self.stopping() || self.pending_any() {
            return Ok(());
        }
        let sessions = self.deps.storage.open_sessions()?;
        let unverified_workspaces: HashSet<_> = sessions
            .iter()
            .filter(|session| session.runtime.is_none())
            .filter_map(|session| session.workspace_id.as_deref())
            .collect();
        workspaces
            .retain(|workspace| !unverified_workspaces.contains(workspace.workspace_id.as_str()));
        self.idle_tabs.borrow_mut().retain(|id, _| {
            workspaces
                .iter()
                .any(|workspace| workspace.workspace_id == *id)
        });
        let open: Vec<SessionRecord> = sessions
            .into_iter()
            .filter(|session| self.owns_runtime(session))
            .collect();
        let owned: HashSet<Option<String>> = open
            .iter()
            .map(|session| session.workspace_id.clone())
            .collect();
        for workspace in &workspaces {
            if self.stopping() || self.pending_any() {
                return Ok(());
            }
            if !workspace.label.starts_with(LABEL_PREFIX) {
                continue;
            }
            let kept: HashSet<String> = open
                .iter()
                .filter(|session| {
                    session.workspace_id.as_deref() == Some(workspace.workspace_id.as_str())
                })
                .filter_map(|session| session.pane_id.clone())
                .collect();
            if !kept.is_empty() {
                self.close_idle_tabs(&workspace.workspace_id, &kept, &mut pass)
                    .await;
            }
        }
        for workspace in &workspaces {
            if self.stopping()
                || self.pending_any()
                || !workspace.label.starts_with(LABEL_PREFIX)
                || owned.contains(&Some(workspace.workspace_id.clone()))
            {
                continue;
            }
            let Some(session) = self
                .deps
                .storage
                .last_session_in_workspace(&workspace.workspace_id, self.deps.herdr.name())?
            else {
                continue;
            };
            let Some(agent_name) = session.agent_name.as_deref() else {
                continue;
            };
            if session.ended_at.is_none() {
                continue;
            }
            let labels = [
                self.label_of(agent_name, session.thread.as_deref())?,
                label(
                    agent_name,
                    self.topic_root(session.thread.as_deref())?.as_ref(),
                ),
                format!("{LABEL_PREFIX}{agent_name}"),
            ];
            if !labels.contains(&workspace.label)
                || self
                    .holds_others(
                        &workspace.workspace_id,
                        session.pane_id.as_deref(),
                        &mut pass,
                    )
                    .await
                    .unwrap_or(true)
            {
                continue;
            }
            match self
                .deps
                .herdr
                .workspace_close(&workspace.workspace_id)
                .await
            {
                Ok(()) => self.log(&format!(
                    "pane session {}: closed workspace {}, which herdr kept or restored after the session ended",
                    session.id, workspace.workspace_id
                )),
                Err(error) => self.log(&format!(
                    "pane session {}: cannot close workspace {}: {}",
                    session.id, workspace.workspace_id, error.message
                )),
            }
        }
        Ok(())
    }

    pub async fn reap_once(self: &Rc<Self>) -> Result<(), StorageError> {
        let running = self.reaped.borrow().clone();
        if let Some(done) = running {
            done.wait().await;
            return Ok(());
        }
        *self.reaped.borrow_mut() = Some(Done::new());
        let _clear = Unreap(Rc::clone(self));
        self.reap().await
    }

    /// Open panes in registration order, like iterating the TS `Map`.
    fn in_order(&self) -> Vec<Rc<Pane>> {
        let mut open: Vec<Rc<Pane>> = self.panes.borrow().values().cloned().collect();
        open.sort_by_key(|pane| pane.seq);
        open
    }

    /// Escapes the working panes while the fleet stays paused: a resume that
    /// lands during the walk stops it, so work started after the resume is
    /// never interrupted by the earlier pause.
    async fn interrupt_inner(&self) -> Vec<String> {
        let mut sent = Vec::new();
        let open = self.in_order();
        for pane in open {
            if !self.paused() {
                break;
            }
            if pane.starting.get() || pane.closing.get() {
                continue;
            }
            let attempt = async {
                if self.prove(&pane).await? == Proof::Gone {
                    return Ok::<bool, RuntimeError>(false);
                }
                let agent = self.deps.herdr.agent_get(&pane.pane_id).await?;
                if agent.map(|agent| agent.status) != Some(AgentStatus::Working)
                    || !self.paused()
                {
                    return Ok(false);
                }
                self.deps
                    .herdr
                    .agent_send_keys(&pane.pane_id, &["esc".to_string()])
                    .await?;
                let after = self.deps.herdr.agent_get(&pane.pane_id).await?;
                sent.push(pane.id.clone());
                if after.map(|agent| agent.status) == Some(AgentStatus::Blocked) {
                    self.log(&format!(
                        "pane session {}: blocked right after esc; a dialog may have been dismissed",
                        pane.id
                    ));
                }
                Ok(true)
            }
            .await;
            if let Err(error) = attempt {
                self.log(&format!(
                    "pane session {}: cannot interrupt: {}",
                    pane.id, error.message
                ));
            }
        }
        sent
    }

    pub async fn interrupt(self: &Rc<Self>) -> Vec<String> {
        self.hold(self.interrupt_inner()).await
    }

    pub async fn start(self: &Rc<Self>, request: PaneRequest) -> CallResult<PaneStartResult> {
        self.start_prepared(request, None).await
    }

    pub(super) async fn start_prepared(
        self: &Rc<Self>,
        request: PaneRequest,
        before_launch: Option<BeforePaneLaunch>,
    ) -> CallResult<PaneStartResult> {
        if !AGENT_NAME.is_match(&request.name) {
            return Err(CallError::range("name must match [a-z][a-z0-9_-]{0,31}"));
        }
        if let Some(timeout) = request.timeout_ms {
            check_integer(timeout, MAX_START_TIMEOUT_MS, "timeoutMs")?;
        }
        self.hold(self.launch(&request, before_launch)).await
    }

    pub async fn prompt(
        &self,
        id: &str,
        text: &str,
        timeout_ms: i64,
        wait: bool,
    ) -> CallResult<PanePromptResult> {
        if text.starts_with('-') {
            return Err(CallError::range("prompt must not start with a dash"));
        }
        if text.len() > MAX_PANE_PROMPT_BYTES {
            return Err(CallError::range(format!(
                "prompt is larger than {MAX_PANE_PROMPT_BYTES} bytes"
            )));
        }
        check_integer(timeout_ms, MAX_PANE_PROMPT_TIMEOUT_MS, "timeoutMs")?;
        self.open(id)?;
        if self.paused() {
            return Ok(PanePromptResult::Paused);
        }
        let pane = self.proven(id).await?;
        self.open(id)?;
        let current = self
            .deps
            .storage
            .session(id)?
            .ok_or_else(|| CallError::range("pane session disappeared"))?;
        if let Some(thread) = &current.thread
            && self.deps.storage.mission_holds_thread(thread)?
        {
            return Ok(PanePromptResult::Paused);
        }
        if self.paused() {
            return Ok(PanePromptResult::Paused);
        }
        if let Some(thread) = &current.thread
            && self
                .deps
                .storage
                .thread(thread)?
                .is_none_or(|thread| thread.session_id.as_deref() != Some(id))
        {
            return Err(CallError::refused(
                "pane prompt refused: the thread session changed while verifying the pane",
            ));
        }
        match self
            .deps
            .herdr
            .agent_prompt(
                &pane.pane_id,
                text,
                PromptOptions {
                    timeout_ms: timeout_ms as u64,
                    wait,
                },
            )
            .await
        {
            Ok(status) => Ok(PanePromptResult::Settled { status }),
            Err(error) => Ok(PanePromptResult::RuntimeError {
                code: error.code,
                message: error.message,
            }),
        }
    }

    pub async fn read(&self, id: &str, source: &str, lines: i64, ansi: bool) -> CallResult<String> {
        let source = match source {
            "visible" => ReadSource::Visible,
            "recent" => ReadSource::Recent,
            "recent-unwrapped" => ReadSource::RecentUnwrapped,
            _ => {
                return Err(CallError::range(
                    "source must be visible, recent or recent-unwrapped",
                ));
            }
        };
        check_integer(lines, MAX_READ_LINES, "lines")?;
        let pane = self.proven(id).await?;
        Ok(self
            .deps
            .herdr
            .agent_read(
                &pane.pane_id,
                ReadOptions {
                    source,
                    lines: lines as u64,
                    ansi,
                },
            )
            .await?)
    }

    /// Shared pane observation for read-only displays (`board`, `context`).
    /// Panes awaiting a trust dialog, decision reads, and action proofs use `state`.
    pub async fn observe(self: &Rc<Self>, id: &str) -> CallResult<PaneStatus> {
        let pane = self.open(id)?;
        if self.observation_stopped.get() {
            return Err(CallError::other("pane observations stopped"));
        }
        if pane.dialog.get() {
            return self.state(id).await;
        }
        let alive_before = self.alive(&pane);
        let generation = self.deps.herdr.observation_generation();
        let cached = self.observation.borrow().clone().filter(|read| {
            read.generation == generation
                && read.seq > pane.seq
                && (!read.done.is_done()
                    || (read.started.elapsed() <= OBSERVATION_MAX_AGE
                        && read.result.borrow().as_ref().is_some_and(Result::is_ok)))
        });
        let read = match cached {
            Some(read) => read,
            None => {
                let read = Rc::new(Observation {
                    generation,
                    seq: self.next_seq.get(),
                    started: Instant::now(),
                    result: RefCell::new(None),
                    done: Done::new(),
                });
                let herdr = self.deps.herdr.clone();
                let slot = Rc::clone(&read);
                let finished = ObservationDone(read.done.clone());
                let task = tokio::task::spawn_local(async move {
                    *slot.result.borrow_mut() =
                        Some(herdr.observe_panes().await.map(|panes| panes.map(Rc::new)));
                    drop(finished);
                });
                let mut tasks = self.observation_tasks.borrow_mut();
                tasks.retain(|task| !task.is_finished());
                tasks.push(task);
                *self.observation.borrow_mut() = Some(Rc::clone(&read));
                read
            }
        };
        read.done.wait().await;
        if self.observation_stopped.get()
            || read.generation != self.deps.herdr.observation_generation()
        {
            return Err(CallError::other("pane observation invalidated"));
        }
        let result = read
            .result
            .borrow()
            .clone()
            .ok_or_else(|| CallError::other("pane observation cancelled"))??;
        let Some(terminals) = result else {
            return self.state(id).await;
        };
        if !alive_before || !self.alive(&pane) || pane.closed.get() {
            return Ok(PaneStatus::Gone);
        }
        Ok(terminals
            .iter()
            .find(|terminal| terminal.pane_id == pane.pane_id)
            .filter(|terminal| terminal.shell_pid == Some(i64::from(pane.root_pid)))
            .and_then(|terminal| terminal.status)
            .map_or(PaneStatus::Gone, PaneStatus::Agent))
    }

    pub(super) fn runtime(&self) -> Rc<dyn PaneRuntime> {
        Rc::clone(&self.deps.herdr)
    }

    /// The live pane of one open session, or why it has none. It reads the
    /// process table and changes nothing: neither the pane, its dialog nor its
    /// session. Two unknown start times never make an identity.
    pub(super) fn seat(&self, session: &SessionRecord) -> Result<Seat, Gap> {
        if session.runtime.is_none() && session.pane_id.is_none() {
            return Err(Gap::Transition);
        }
        if !self.owns_runtime(session) {
            return Err(Gap::Foreign);
        }
        let panes = self.panes.borrow();
        let pane = panes.get(&session.id).ok_or(Gap::Identity)?;
        if pane.starting.get() || pane.closing.get() || pane.closed.get() {
            return Err(Gap::Transition);
        }
        if pane.dialog.get() {
            return Err(Gap::Dialog);
        }
        let recorded = session
            .pid_started_at_ms
            .filter(|at| at.is_finite() && *at > 0.)
            .ok_or(Gap::Identity)?;
        let live = self.deps.table.process_info(pane.root_pid);
        let proven = pane.root_started_at_ms == Some(recorded)
            && live.is_some_and(|info| info.started_at_ms == recorded)
            && session.pid == Some(i64::from(pane.root_pid))
            && session.pane_id.as_ref() == Some(&pane.pane_id)
            && session.workspace_id.as_ref() == Some(&pane.workspace_id);
        if !proven {
            return Err(Gap::Identity);
        }
        Ok(Seat {
            workspace: pane.workspace_id.clone(),
            pane: pane.pane_id.clone(),
            root_pid: pane.root_pid,
            started: recorded,
        })
    }

    pub async fn state(&self, id: &str) -> CallResult<PaneStatus> {
        let pane = self.open(id)?;
        if self.prove(&pane).await? == Proof::Gone {
            return Ok(PaneStatus::Gone);
        }
        Ok(match self.deps.herdr.agent_get(&pane.pane_id).await? {
            Some(agent) if !(pane.dialog.get() && agent.status == AgentStatus::Unknown) => {
                pane.dialog.set(false);
                PaneStatus::Agent(agent.status)
            }
            _ if pane.dialog.get() && !self.shell_in_front(&pane).await => {
                PaneStatus::Agent(AgentStatus::Blocked)
            }
            found => {
                pane.dialog.set(false);
                found.map_or(PaneStatus::Gone, |agent| PaneStatus::Agent(agent.status))
            }
        })
    }

    /// Whether the agent of `id` stopped working within `timeout_ms`.
    pub async fn rest(&self, id: &str, timeout_ms: u64) -> CallResult<bool> {
        let pane = self.open(id)?;
        Ok(self
            .deps
            .herdr
            .agent_rest(&pane.pane_id, timeout_ms)
            .await?)
    }

    /// Only a read showing the pane shell in front ends the dialog; a failed read keeps it.
    async fn shell_in_front(&self, pane: &Pane) -> bool {
        self.deps
            .herdr
            .pane_process_info(&pane.pane_id)
            .await
            .is_ok_and(|info| info.foreground_process_group_id == Some(i64::from(pane.root_pid)))
    }

    pub fn matches(&self, pid: i32, started_at_ms: f64) -> Option<String> {
        self.in_order()
            .into_iter()
            .find(|pane| pane.tracker.matches(pid, started_at_ms))
            .map(|pane| pane.id.clone())
            .or_else(|| {
                self.foreign
                    .borrow()
                    .values()
                    .find(|session| session.tracker.matches(pid, started_at_ms))
                    .map(|session| session.id.clone())
            })
    }

    pub(crate) fn runtime_verification_pending(&self, id: &str) -> bool {
        self.foreign
            .borrow()
            .get(id)
            .is_some_and(|session| session.needs_runtime_proof)
    }

    fn track_unowned_session(
        &self,
        session: &SessionRecord,
        tracker: Rc<Tracker>,
        started: f64,
        needs_runtime_proof: bool,
    ) {
        let untrack = self.deps.scanner.add(Rc::clone(&tracker));
        self.foreign.borrow_mut().insert(
            session.id.clone(),
            ForeignSession {
                id: session.id.clone(),
                root_pid: tracker.root(),
                root_started_at_ms: started,
                tracker,
                needs_runtime_proof,
                _untrack: untrack,
            },
        );
        let owner = session.runtime.as_deref().unwrap_or("unverified");
        self.log(&format!(
            "pane session {}: runtime {owner}, kept open without pane control",
            session.id
        ));
    }

    async fn claim_legacy_session(
        &self,
        id: &str,
        workspace_id: &str,
        pane_id: &str,
        tracker: &Rc<Tracker>,
        started: f64,
    ) -> Result<Proof, StorageError> {
        let proof = self
            .prove_shell(pane_id, tracker.root(), Some(started))
            .await
            .unwrap_or(Proof::Unknown);
        if proof != Proof::Ok {
            return Ok(proof);
        }
        if self.stopping() {
            return Ok(Proof::Unknown);
        }
        if !self.deps.storage.claim_session_runtime(
            id,
            workspace_id,
            pane_id,
            self.runtime_name(),
        )? {
            return Ok(Proof::Unknown);
        }
        self.foreign.borrow_mut().remove(id);
        self.register(
            id,
            workspace_id,
            pane_id,
            Rc::clone(tracker),
            Some(started),
            false,
        );
        self.log(&format!("pane session {id} still runs in {pane_id}"));
        Ok(Proof::Ok)
    }

    async fn retry_legacy_sessions(&self) -> Result<(), StorageError> {
        let candidates: Vec<_> = self
            .foreign
            .borrow()
            .values()
            .filter(|session| session.needs_runtime_proof)
            .map(|session| {
                (
                    session.id.clone(),
                    Rc::clone(&session.tracker),
                    session.root_started_at_ms,
                )
            })
            .collect();
        for (id, tracker, started) in candidates {
            if self.stopping() || self.pending_any() {
                break;
            }
            let Some(session) = self.deps.storage.session(&id)? else {
                continue;
            };
            let (None, None, Some(workspace_id), Some(pane_id)) = (
                session.runtime,
                session.ended_at,
                session.workspace_id.as_deref(),
                session.pane_id.as_deref(),
            ) else {
                continue;
            };
            let proof = self
                .claim_legacy_session(&id, workspace_id, pane_id, &tracker, started)
                .await?;
            if proof == Proof::Gone
                && let Some(session) = self.foreign.borrow_mut().get_mut(&id)
            {
                session.needs_runtime_proof = false;
            }
        }
        Ok(())
    }

    pub async fn sweep(&self, session: &SessionRecord) -> Result<(), StorageError> {
        let (Some(pid), Some(started), Some(workspace_id), Some(pane_id)) = (
            session.pid,
            session.pid_started_at_ms,
            session.workspace_id.as_deref(),
            session.pane_id.as_deref(),
        ) else {
            return self.sweep_crashed(session);
        };
        let tracker = Rc::new(Tracker::new(Rc::clone(&self.deps.table), pid as i32));
        if tracker.root_started_at_ms() != Some(started) {
            return self.sweep_crashed(session);
        }
        tracker.scan(None);
        if session.runtime.is_none() {
            let proof = self
                .claim_legacy_session(&session.id, workspace_id, pane_id, &tracker, started)
                .await?;
            if proof != Proof::Ok {
                self.track_unowned_session(session, tracker, started, proof == Proof::Unknown);
            }
            return Ok(());
        }
        if !self.owns_runtime(session) {
            self.track_unowned_session(session, tracker, started, false);
            return Ok(());
        }
        let pane = self.register(
            &session.id,
            workspace_id,
            pane_id,
            tracker,
            Some(started),
            false,
        );
        match self.prove(&pane).await {
            Ok(Proof::Gone) => {
                self.log(&format!(
                    "pane session {}: its pane belongs to another shell",
                    session.id
                ));
                self.finish(&pane, SessionOutcome::Gone, 0).await?;
            }
            Ok(Proof::Ok | Proof::Unknown) => self.log(&format!(
                "pane session {} still runs in {pane_id}",
                session.id
            )),
            Err(error) => self.log(&format!(
                "pane session {}: herdr cannot prove it, kept open: {}",
                session.id, error.message
            )),
        }
        Ok(())
    }

    fn sweep_crashed(&self, session: &SessionRecord) -> Result<(), StorageError> {
        self.deps.storage.end_session(
            &session.id,
            &SessionEnd {
                outcome: SessionOutcome::Crashed,
                exit_code: None,
                tokens: None,
            },
        )?;
        self.log(&format!(
            "pane session {} ended while no daemon ran",
            session.id
        ));
        Ok(())
    }

    pub fn start_reaping(self: &Rc<Self>, every_ms: u64) {
        let me = Rc::clone(self);
        let handle = tokio::task::spawn_local(named_loop("pane_reaping", async move {
            loop {
                tokio::time::sleep(Duration::from_millis(every_ms)).await;
                if me.stopping() {
                    return;
                }
                if let Err(error) = me.reap_once().await {
                    (me.deps.on_fatal)(&error);
                    return;
                }
                if me.stopping() {
                    return;
                }
            }
        }));
        *self.reaping.borrow_mut() = Some(handle);
    }

    pub async fn stop(&self) {
        self.observation_stopped.set(true);
        self.observation.borrow_mut().take();
        let tasks = std::mem::take(&mut *self.observation_tasks.borrow_mut());
        for task in &tasks {
            task.abort();
        }
        for task in tasks {
            let _ = task.await;
        }
        let reaping = self.reaping.borrow_mut().take();
        if let Some(handle) = reaping {
            handle.abort();
            let _ = handle.await;
        }
        loop {
            let waits: Vec<Done> = self
                .pending
                .borrow()
                .iter()
                .map(|(_, done)| done.clone())
                .collect();
            if waits.is_empty() {
                break;
            }
            for done in waits {
                done.wait().await;
            }
        }
        for pane in self.panes.borrow().values() {
            pane.untrack.borrow_mut().take();
        }
        self.panes.borrow_mut().clear();
        self.foreign.borrow_mut().clear();
    }
}

/// A screen that ends on the trust dialog block: its two adjacent choice
/// rows, in either order, then its footer, with only blank rows between them
/// and the footer. The phrase alone, or inside other lines printed by a
/// wrapper, is not the dialog.
fn is_trust_dialog(screen: &str) -> bool {
    let mut rows = screen
        .lines()
        .map(str::trim)
        .rev()
        .skip_while(|line| line.is_empty());
    let Some(footer) = rows.next() else {
        return false;
    };
    let mut rows = rows.skip_while(|line| line.is_empty());
    let (Some(second), Some(first)) = (rows.next(), rows.next()) else {
        return false;
    };
    let choices = [choice(first), choice(second)];
    footer.starts_with(TRUST_FOOTER) && TRUST_CHOICES.iter().all(|wanted| choices.contains(wanted))
}

/// The end of a screen on one line: the reason a command printed as it failed
/// comes after its own long command line, and before its stack.
fn screen_end(screen: &str) -> String {
    let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let mut told = without_stacks(&rows);
    if told.len() == rows.len() {
        told.drain(..rows.len().saturating_sub(FAILED_SCREEN_LINES as usize));
    }
    let shown = told
        .into_iter()
        .map(str::trim)
        .filter(|row| !row.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    let skip = shown.chars().count().saturating_sub(FAILED_SCREEN_CHARS);
    shown.chars().skip(skip).collect()
}

/// The rows of a screen without the stacks of its errors: the frames, who
/// required a missing module, and what an error carries in braces but the
/// errors in there.
fn without_stacks<'a>(rows: &[&'a str]) -> Vec<&'a str> {
    let width = rows
        .iter()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0);
    // The space a row was cut at is no longer there.
    let fills = |row: &&str| row.chars().count() + 1 >= width;
    // How many rows a line of that shape takes from this one, if there is one:
    // a row that fills the width may go on in the next.
    let taken = |from: usize, shape: &Regex| {
        let rows = &rows[from..rows.len().min(from + FRAME_ROWS)];
        let full = rows.iter().take_while(|row| fills(row)).count();
        let mut line = String::new();
        (1..=rows.len().min(full + 1))
            .filter(|taken| {
                line += rows[taken - 1];
                shape.is_match(&line)
            })
            .last()
    };
    let mut told = Vec::new();
    // Node puts what an error carries in braces after its last frame. They
    // close under the error, four columns left of its frames.
    let mut closes = None;
    let mut carried = false;
    let mut at = 0;
    while let Some(row) = rows.get(at).copied() {
        let text = row.trim_start();
        let left = row.len() - text.len();
        if let Some(taken) = taken(at, &FRAME) {
            at += taken;
            carried = false;
            if rows[at - 1].ends_with(" {") {
                closes = closes.or(Some(left.saturating_sub(4)));
            }
            continue;
        }
        at += 1;
        if text == "Require stack:" {
            while rows
                .get(at)
                .is_some_and(|row| row.trim_start().starts_with("- /"))
            {
                at += taken(at, &REQUIRED).unwrap_or(1);
            }
            continue;
        }
        if text.eq_ignore_ascii_case("stack backtrace:") {
            let listed = rows[at..].iter().take_while(|row| !row.is_empty());
            let numbered = listed.enumerate().filter(|(_, row)| {
                let number = row.trim_start().split(": ").next();
                number.is_some_and(|number| number.parse::<u16>().is_ok())
            });
            at += numbered.last().map_or(0, |(last, _)| last + 1);
            continue;
        }
        let closing = text.starts_with('}');
        let rest = at > 1 && fills(&rows[at - 2]);
        if closes.is_some_and(|end| left > end || rest) {
            carried |= CARRIED.is_match(row);
            if carried {
                told.push(row);
            }
        } else {
            if closes.take().is_none() || !closing {
                told.push(row);
            }
            carried = false;
        }
    }
    told
}

/// A dialog row without its cursor and number: `❯ 1. No, exit` reads `No, exit`.
fn choice(line: &str) -> &str {
    let line = line.trim_start_matches('❯').trim_start();
    line.split_once(". ")
        .filter(|(number, _)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .map_or(line, |(_, rest)| rest)
        .trim()
}

/// How a test seeds a pane, as `start` or `sweep` would leave it.
#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub(super) struct Seed {
    pub started: Option<f64>,
    pub starting: bool,
    pub closing: bool,
    pub dialog: bool,
}

#[cfg(test)]
impl Panes {
    pub(super) fn seed(&self, session: &SessionRecord, seed: Seed) {
        let pid = session.pid.expect("seeded pid") as i32;
        let tracker = Rc::new(Tracker::new(Rc::clone(&self.deps.table), pid));
        let pane = self.register(
            &session.id,
            session.workspace_id.as_deref().expect("seeded workspace"),
            session.pane_id.as_deref().expect("seeded pane"),
            tracker,
            seed.started,
            seed.starting,
        );
        pane.dialog.set(seed.dialog);
        pane.closing.set(seed.closing);
    }

    pub(super) fn shows_dialog(&self, id: &str) -> bool {
        self.panes.borrow()[id].dialog.get()
    }
}

#[cfg(test)]
mod trust_dialog_tests {
    use super::is_trust_dialog;

    #[test]
    fn reads_the_trust_dialog_only_as_one_block_at_the_screen_end() {
        let footer = "Enter to confirm · Esc to cancel";
        for screen in [
            format!(
                "Do you trust the files in this folder?\n❯ No, exit\n  Yes, I trust this folder\n{footer}\n"
            ),
            format!(" ❯ 1. Yes, I trust this folder\n   2. No, exit\n\n {footer}\n\n"),
        ] {
            assert!(is_trust_dialog(&screen), "{screen:?}");
        }
        for screen in [
            "Yes, I trust this folder\n".to_string(),
            format!("❯ No, exit\n\n  Yes, I trust this folder\n{footer}\n"),
            format!("❯ No, exit\nnote\n  Yes, I trust this folder\n{footer}\n"),
            format!("❯ No, exit\n  Yes, I trust this folder\n{footer}\nstill loading\n"),
            "Default: No, exit\nConfigured: Yes, I trust this folder\nEnter to confirm setup\n"
                .to_string(),
        ] {
            assert!(!is_trust_dialog(&screen), "{screen:?}");
        }
    }
}

#[cfg(test)]
mod failed_start_tests {
    use super::{FailedStarts, START_GAP_MS, screen_end};

    /// What a terminal of 80 columns showed after each command died.
    #[test]
    fn a_stack_leaves_the_error_above_it() {
        for (screen, shown) in [
            (
                include_str!("../../tests/fixtures/failed-starts/node-throws.txt"),
                r#"$ node throws.cjs / /opt/tool/throws.cjs:1 / throw new Error("no config at ~/.tool"); / ^ / Error: no config at ~/.tool / Node.js v24.19.0 / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-syntax.txt"),
                r#"$ node syntax.cjs / /opt/tool/syntax.cjs:1 / if (process.env.CI) then { / ^ / SyntaxError: Unexpected token '{' / Node.js v24.19.0 / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-missing.txt"),
                r#"$ node deep/a.cjs / node:internal/modules/cjs/loader:1520 / throw err; / ^ / Error: Cannot find module 'commander' / Node.js v24.19.0 / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-required.txt"),
                r#"$ node required.cjs / Cannot find module 'commander' / --retry with --safe / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-required-last.txt"),
                r#"$ node start-the-tool.cjs / Cannot find module 'commander' / ABORTED / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-settings.txt"),
                r#"$ node settings.cjs / SyntaxError: Unexpected end of JSON input / ABORTED / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-array.txt"),
                r#"$ node node_modules/.pnpm/@acme+agent@1.24.0/node_modules/@acme/agent/dist/start / .mjs / { / tried: [ / Error: no home / Error: ENOENT: no such file or directory, open '/opt/tool/node_modules/.pnpm / /@acme+agent@1.24.0/node_modules/@acme/agent/settings.json' / ], / hint: 'set HOME' / } / fatal: no settings / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-cause.txt"),
                r#"$ node cause-both.cjs / /opt/tool/cause-both.cjs:2 / throw Object.assign(new Error("cannot start the session", { cause }), { isToolEr / ror: true, code: "E_START" }); / ^ / Error: cannot start the session / [cause]: Error: cannot open the configuration file of this project, since the / folder that holds it is gone: / - /opt/tool/settings.json / Node.js v24.19.0 / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/node-refused.txt"),
                r#"$ node refused.mjs / node:events:487 / throw er; // Unhandled 'error' event / ^ / AggregateError [ECONNREFUSED]: / Emitted 'error' event on Socket instance at: / Error: connect ECONNREFUSED ::1:9 / Error: connect ECONNREFUSED 127.0.0.1:9 / Node.js v24.19.0 / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/rust-panic.txt"),
                r#"$ RUST_BACKTRACE=1 rust/p / thread 'main' (2118406) panicked at p.rs:1:14: / no usable profile / note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose bac / ktrace. / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/rust-two-panics.txt"),
                r#"$ RUST_BACKTRACE=1 rust2/twice / thread 'main' (2655611) panicked at twice.rs:2:28: / no usable profile / note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose bac / ktrace. / thread 'main' (2655611) panicked at twice.rs:3:67: / cannot go on without one / note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose bac / ktrace. / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/rust-caused-by.txt"),
                r#"$ RUST_BACKTRACE=1 rust3/tool / Error: cannot read the settings / Caused by: / No such file or directory (os error 2) / $"#,
            ),
            (
                include_str!("../../tests/fixtures/failed-starts/bun-throws.txt"),
                r#"$ bun bun-throws.mjs / 1 | import { readFileSync } from "node:fs"; / 2 | function load() { return readFileSync("/opt/tool/none/settings.json", "utf8" / ) } / 3 | load(); / ^ / ENOENT: no such file or directory, open '/opt/tool/none/settings.json' / path: "/opt/tool/none/settings.json", / syscall: "open", / errno: -2, / code: "ENOENT" / Bun v1.4.5 (Linux x64) / $"#,
            ),
        ] {
            assert_eq!(screen_end(screen), shown);
        }
    }

    #[test]
    fn a_failure_that_comes_back_is_said_once_then_counted() {
        let mut failed = FailedStarts::default();
        let mut told = |error: &str, at: i64| failed.told("thread t1", error, at);
        let lines: Vec<_> = (1..=8)
            .filter_map(|at| told(&format!("process {at} panicked"), at))
            .collect();
        assert_eq!(
            lines,
            [
                "process 1 panicked",
                "the same error 2 times in a row",
                "the same error 4 times in a row",
                "the same error 8 times in a row"
            ]
        );
        let other = told("no module", 9);
        assert_eq!(other.as_deref(), Some("no module"));
        let again = told("no module", 9 + START_GAP_MS);
        assert_eq!(again.as_deref(), Some("the same error 2 times in a row"));
        let later = told("no module", 10 + 2 * START_GAP_MS);
        assert_eq!(later.as_deref(), Some("no module"));
        failed.told("thread t2", "no module", 11 + 3 * START_GAP_MS);
        assert_eq!(failed.0.len(), 1);
    }

    #[test]
    fn a_plain_error_keeps_the_last_rows() {
        for (screen, shown) in [
            (
                r#"$ nope-cmd --model x
bash: nope-cmd: command not found
$"#,
                r#"$ nope-cmd --model x / bash: nope-cmd: command not found / $"#,
            ),
            (
                r#"$ ./pi --model zai/glm-5.4 --append-system-prompt "You work in a folder of your
own. Keep it on its branch, say what you did in one line, and end your turn when
 at last a check (or a review) waits for somebody else. Ask before you widen wha
t was asked, and never merge." --name fleet:web/round-each-line
pi: this project asks for Node 24, found 20
$"#,
                r#"own. Keep it on its branch, say what you did in one line, and end your turn when / at last a check (or a review) waits for somebody else. Ask before you widen wha / t was asked, and never merge." --name fleet:web/round-each-line / pi: this project asks for Node 24, found 20 / $"#,
            ),
            (
                r#"$ node prose.cjs
error: a number is needed
  at /opt/tool/settings.yml:3:7
  at least one of --file/--stdin
    at most 2 of them (see help.txt)
$"#,
                r#"error: a number is needed / at /opt/tool/settings.yml:3:7 / at least one of --file/--stdin / at most 2 of them (see help.txt) / $"#,
            ),
            (
                r#"$ python3 throws.py
Traceback (most recent call last):
  File "/opt/tool/throws.py", line 3, in <module>
    f()
    ~^^
  File "/opt/tool/throws.py", line 2, in f
    raise ValueError("no config")
ValueError: no config
$"#,
                r#"~^^ / File "/opt/tool/throws.py", line 2, in f / raise ValueError("no config") / ValueError: no config / $"#,
            ),
        ] {
            assert_eq!(screen_end(screen), shown);
        }
    }
}

#[cfg(test)]
mod health_shutdown_tests {
    use super::*;
    use crate::config::schema::{Binaries, Runtime};
    use crate::database::open_storage;
    use crate::health::Recorder;
    use crate::runtime::{RuntimeOptions, create_for};
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test(flavor = "current_thread")]
    async fn stop_joins_a_reaper_outside_the_pending_operations() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("health.sqlite");
                let storage = Rc::new(open_storage(&path).unwrap());
                let since = now_ms();
                let recorder = Recorder::default();
                storage.set_health_recorder(recorder.clone()).unwrap();
                let marker = dir.path().join("started");
                let binary = dir.path().join("hc-reap");
                std::fs::write(
                    &binary,
                    "#!/bin/sh\nread -r request\nprintf ready > \"$REAP_READY\"\nexec sleep 30\n",
                )
                .unwrap();
                std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
                let table: Rc<dyn ProcessTable> = Rc::new(crate::peer::native::LibcNative);
                let herdr = create_for(
                    Runtime::Hc,
                    &Binaries {
                        hc: Some(binary.to_string_lossy().into_owned()),
                        ..Default::default()
                    },
                    &RuntimeOptions {
                        hc_env: vec![("REAP_READY".into(), marker.to_string_lossy().into_owned())],
                        ..Default::default()
                    },
                    None,
                    Some(recorder),
                );
                let panes = create_panes(PaneDeps {
                    storage: storage.clone(),
                    herdr: herdr.clone(),
                    scanner: ProcessScanner::new(table.clone()),
                    table,
                    run_id: 0,
                    socket_path: String::new(),
                    env: Vec::new(),
                    log: Rc::new(|_| {}),
                    on_fatal: Rc::new(|error| panic!("{error}")),
                    paused: Rc::new(|| false),
                    stopping: Rc::new(|| false),
                    kill_grace_ms: 1,
                });
                panes.start_reaping(1);
                tokio::time::timeout(Duration::from_secs(5), async {
                    while !marker.exists() {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
                assert!(panes.pending.borrow().is_empty());
                assert!(panes.reaped.borrow().is_some());
                panes.stop().await;
                assert!(panes.reaped.borrow().is_none());
                herdr.shutdown().await;
                storage.close().unwrap();
                let reopened = Storage::open(path).unwrap();
                let m = reopened
                    .metrics(
                        &crate::time::iso_string(since),
                        &crate::time::iso_string(now_ms() + 1),
                    )
                    .unwrap()
                    .0;
                assert_eq!(m["health"]["host"]["terminal.list"]["cancelled"], 1);
                assert_eq!(m["health"]["command"]["hc-reap.spawn"]["calls"], 1);
                assert_eq!(m["health"]["command"]["hc-reap.spawn"]["ok"], 1);
                assert!(m["health"]["command"]["hc-reap"].is_null());
            })
            .await;
    }
}
