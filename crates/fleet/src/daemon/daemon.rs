//! Wiring of every loop, the `hello` manifest and the daemon handle; the methods are in `methods.rs`.
//!
//! Differences from the TS, all forced by the runtime:
//! - the daemon runs on a `current_thread` runtime inside a `LocalSet`;
//! - `onFatal` receives the [`StorageError`] (the only fatal error);
//! - the `peerPid` self-check reads the peer of its own client end, which is
//!   the same lookup the accepted end would give;
//! - the `fleet` wrapper execs the sibling `fleet` binary (`cli` seam).
//!
//! Steps 5 to 7 (exchange, threads, reviews) are marked `// step N: ...`.

use super::adversary_tab::{self, AdversaryLog};
use super::asks::{AsksOptions, create_asks, optional_text, record, to_json};
use super::board::{BoardDeps, BoardWorker, board_snapshot, read_pane_state};
use super::brief::{BriefDeps, HidIdle, create_briefs};
use super::call_guard::{named_loop, stall_line, take_slowest_poll};
use super::callees::{CalleesOptions, create_callees};
use super::config_files::{ConfigFilesOptions, create_config_files};
use super::dispatch::{Dispatcher, DispatcherDeps, Pace};
use super::effects::{EffectsOptions, create_effects};
use super::exchange::{ContextSizeFn, ExchangeDeps, INTERLOCUTOR, TurnFn, actor, create_exchange};
use super::interruptions::{InterruptionsOptions, SpendOptions, create_interruptions};
use super::jobs::{Jobs, JobsOptions, create_jobs};
use super::jump::{JumpDeps, create_jump};
use super::panes::{
    PANE_KILL_GRACE_MS, PaneDeps, PanePromptResult, PaneRequest, PaneStartResult, PaneStateFn,
    PaneStatus, Panes, REAP_MS, create_panes,
};
use super::projects::{ProjectsOptions, create_projects};
use super::proposals::{
    CONFIG_TOOL, PROJECT_TOOL, ProposalsOptions, applied_config, create_proposals,
};
use super::shows::{hook_settings, pi_guard, with_settings_fingerprint};
use super::socket::{
    Access, CallContext, CallError, CallResult, Connection, LocalFuture, Method, SocketServer,
    SocketServerOptions, create_socket_server, scan_preparer,
};
use super::tasks::{Done, Slot};
use super::ticks::{TicksOptions, create_ticks, session_cwd};
use super::tokens::{TokensOptions, create_tokens};
use crate::board::model::Snapshot;
use crate::config::checks::check_start_in;
use crate::config::schema::{
    FleetConfig, FleetSpec, HARNESS_KINDS, HarnessKind, HarnessProfile, ProjectSpec,
};
use crate::errno;
use crate::exec::shell_quote;
use crate::harness::kinds::{review_observer, with_pi_guard};
use crate::harness::run::{
    AbortSignal, OneShotOptions, OneShotOutcome, OneShotResult, ProcessScanner, Tracker,
    run_one_shot as run_harness,
};
use crate::harness::skills::skill_dirs;
use crate::harness::transcripts::{
    Budget, ContextSize, Homes, homedir, read_context_size, read_turn,
};
use crate::harness::trust::create_trust_reader;
use crate::host::alive::alive;
use crate::host::idle::{IDLE_TIMEOUT_MS, create_idle_reader, local_idle};
use crate::ids::uuid_v4;
use crate::peer::caller::{Caller, classify_caller};
use crate::peer::marks::{Live, refuse_marked};
use crate::peer::native::{Native, ProcessTable, load_native};
use crate::runtime::{PaneRuntime, RuntimeOptions};
use crate::sources::review_watch::{ReviewWatch, read_watchers_in_orgs};
use crate::sources::routines::Routines;
use crate::storage::db::{
    ADVERSARY_CHAIN, EventKind, JournalFilter, OwnerEvent, ProposalRecord, REVIEW_STATES,
    ReviewRecord, RunEnd, RunRecord, SessionEnd, SessionKind, SessionLabel, SessionOutcome,
    SessionStage, SessionTokens, Storage, StorageError,
};
use crate::time::{iso_string, now_ms, parse_ms};
use crate::tools::registry::{ToolRegistry, builtin_tools};
use regex::Regex;
use serde_json::{Value, json};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs;
use std::future::Future;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;

const MAX_SOCKET_PATH_BYTES: usize = 103;
const PROBE_TIMEOUT_MS: u64 = 1000;
/// Longest wait for pending process discovery before classification. It sits
/// below the CLI's 8 s soft retry and 10 s deadline, so its retry never fires on a late scan;
/// the cockpit's 5 s deadline fires first and keeps its snapshot.
const CALLER_SCAN_TOTAL: Duration = Duration::from_secs(7);
const CONTEXT_PANE_MS: u64 = 2000;
const MAX_PROMPT_BYTES: usize = 1024 * 1024;
const MAX_TIMEOUT_MS: i64 = 2_147_483_647;
const PRUNE_MS: u64 = 24 * 60 * 60 * 1000;
pub(super) const PRUNE_AGE_MS: i64 = 30 * 24 * 60 * 60 * 1000;
pub const HANDOVER_STEP: &str = "The owner relaunched you from Slack after the pane sat idle. Read your handoff note, check where the work stands and go on.";
const ACTIVITY_LINES: usize = 2000;
const ACTIVITY_SHOWN: usize = 15;
pub const RELAUNCH_STEP: &str = "The owner relaunched this thread from Slack after it failed. Read the failure in your handoff note and the git state, fix its cause, then go on with your current step.";

const LOG_CHARS: usize = 2000;

pub fn one_line(line: &str) -> String {
    let flat = line.replace("\r\n", "\n").replace(['\n', '\r'], " ⏎ ");
    let total = flat.chars().count();
    if total <= LOG_CHARS {
        return flat;
    }
    let kept: String = flat.chars().take(LOG_CHARS).collect();
    format!("{kept}… ({} more chars)", total - LOG_CHARS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventStep {
    StartThread,
    MarkReady,
    Relaunch,
    RetryTicket,
    Resolve,
    Handover,
    Extend,
    Dismiss,
}

pub fn event_step(kind: EventKind, action: &str) -> Option<EventStep> {
    match (kind, action) {
        (EventKind::Feedback | EventKind::Red | EventKind::Conflict, "start") => {
            Some(EventStep::StartThread)
        }
        (EventKind::Ready, "ready") => Some(EventStep::MarkReady),
        (EventKind::Thread, "retry") => Some(EventStep::Relaunch),
        (EventKind::Ticket, "retry") => Some(EventStep::RetryTicket),
        (EventKind::Spend, "dismiss") => Some(EventStep::Dismiss),
        (EventKind::Spend, _) => None,
        (_, "resolve") => Some(EventStep::Resolve),
        (EventKind::Pane, "handover") => Some(EventStep::Handover),
        (EventKind::Budget, "extend") => Some(EventStep::Extend),
        _ => None,
    }
}

/// The label of the interlocutor's exchange tab.
const EXCHANGE_TAB: &str = "coordinator";

type NameTabFn = Rc<dyn Fn(&str) -> LocalFuture<'static, CallResult<()>>>;

/// The chief exchange's tab-naming step: it renames the tab holding the
/// session's pane `coordinator`.
fn exchange_name_tab(storage: Rc<Storage>, runtime: Rc<dyn PaneRuntime>) -> NameTabFn {
    Rc::new(move |session_id: &str| {
        let storage = Rc::clone(&storage);
        let runtime = Rc::clone(&runtime);
        let session_id = session_id.to_string();
        Box::pin(async move {
            let Some(session) = storage.session(&session_id)? else {
                return Ok(());
            };
            let Some(workspace) = session.workspace_id.filter(|id| !id.is_empty()) else {
                return Ok(());
            };
            let exchange = match session.pane_id {
                Some(pane) => runtime
                    .pane_list(&workspace)
                    .await?
                    .into_iter()
                    .find(|entry| entry.pane_id == pane)
                    .map(|entry| entry.tab_id),
                None => None,
            };
            if let Some(tab) = exchange {
                runtime.tab_rename(&tab, EXCHANGE_TAB).await?;
            }
            Ok(())
        })
    })
}

static WRAPPER_TEMP: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^\.(?:fleet|fleet-guard\.ts)\.(\d+)\.tmp$").expect("valid pattern")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupError(pub String);

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StartupError {}

impl From<StorageError> for StartupError {
    fn from(error: StorageError) -> Self {
        Self(error.message().to_string())
    }
}

pub type NativeFactory = Rc<dyn Fn() -> Result<Rc<dyn Native>, String>>;
pub type NativeNotifier = fn(&Path) -> std::io::Result<Option<crate::platform::notify::Sender>>;

pub struct DaemonOptions {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub registry: Option<Rc<ToolRegistry>>,
    pub log: Option<Rc<dyn Fn(&str)>>,
    pub native: Option<NativeFactory>,
    pub runtime: RuntimeOptions,
    /// Prepare the native sender after startup validation; absent in fixtures.
    pub native_notifier: Option<NativeNotifier>,
    pub ask_deadline_ms: Option<i64>,
    pub ask_wait_ms: Option<i64>,
    pub proposal_ttl_ms: Option<i64>,
    pub tick_timeout_ms: Option<i64>,
    pub interrupt_sweep_ms: Option<u64>,
    pub token_sweep_ms: Option<u64>,
    pub reap_ms: Option<u64>,
    pub pane_kill_grace_ms: Option<u64>,
    pub prune_ms: Option<u64>,
    pub review_poll_ms: Option<u64>,
    pub review_settle_ms: Option<u64>,
    pub exchange_sweep_ms: Option<u64>,
    pub exchange_cold_ms: Option<u64>,
    pub hid_idle: Option<HidIdle>,
    pub brief_sweep_ms: Option<u64>,
    pub thread_sweep_ms: Option<u64>,
    pub thread_pr_sweep_ms: Option<u64>,
    pub thread_sleep_after_ms: Option<u64>,
    pub thread_size_ms: Option<u64>,
    /// What reaches the machines of `[balancer]`; the system's `ssh` when `None`.
    pub ssh: Option<PathBuf>,
    /// Also keep connections when an alternate SSH executable is injected.
    pub keep_injected_ssh: bool,
    /// Where the balancer reads this machine's memory; `/proc` when `None`.
    pub proc: Option<PathBuf>,
    pub brief_away_ms: Option<i64>,
    pub restart: Option<Rc<dyn Fn()>>,
    pub cli: Option<PathBuf>,
    /// The environment sessions inherit (and whose `PATH` gets the wrapper
    /// directory first); the process environment when `None`.
    pub environment: Option<Vec<(String, String)>>,
    /// Total time `Daemon::stop` may take before abandoning stuck steps.
    pub stop_deadline_ms: Option<u64>,
}

impl DaemonOptions {
    pub fn new(
        config_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        on_fatal: Rc<dyn Fn(&StorageError)>,
    ) -> Self {
        Self {
            config_dir: config_dir.into(),
            data_dir: data_dir.into(),
            on_fatal,
            registry: None,
            log: None,
            native: None,
            runtime: RuntimeOptions::default(),
            native_notifier: None,
            ask_deadline_ms: None,
            ask_wait_ms: None,
            proposal_ttl_ms: None,
            tick_timeout_ms: None,
            interrupt_sweep_ms: None,
            token_sweep_ms: None,
            reap_ms: None,
            pane_kill_grace_ms: None,
            prune_ms: None,
            review_poll_ms: None,
            review_settle_ms: None,
            exchange_sweep_ms: None,
            exchange_cold_ms: None,
            hid_idle: None,
            brief_sweep_ms: None,
            thread_sweep_ms: None,
            thread_pr_sweep_ms: None,
            thread_sleep_after_ms: None,
            thread_size_ms: None,
            ssh: None,
            keep_injected_ssh: false,
            proc: None,
            brief_away_ms: None,
            restart: None,
            cli: None,
            environment: None,
            stop_deadline_ms: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OneShotRequest {
    pub harness: HarnessProfile,
    pub prompt: String,
    pub cwd: String,
    pub timeout_ms: i64,
    pub agent: Option<String>,
    pub chain: Option<String>,
    pub stack: Option<Vec<String>>,
    /// The ask this run answers, kept on its session for the board.
    pub ask: Option<String>,
    /// The profile and thread stage the run serves.
    pub label: SessionLabel,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DaemonOneShotResult {
    Paused,
    Done {
        result: OneShotResult,
        session_id: Option<String>,
    },
}

/// The kebab-case name of a one-shot outcome (the TS string).
pub fn outcome_name(outcome: OneShotOutcome) -> &'static str {
    match outcome {
        OneShotOutcome::Ok => "ok",
        OneShotOutcome::Error => "error",
        OneShotOutcome::Timeout => "timeout",
        OneShotOutcome::SpawnFailed => "spawn-failed",
        OneShotOutcome::OutputTooLarge => "output-too-large",
        OneShotOutcome::Interrupted => "interrupted",
    }
}

fn session_outcome(outcome: OneShotOutcome) -> SessionOutcome {
    match outcome {
        OneShotOutcome::Ok => SessionOutcome::Ok,
        OneShotOutcome::Error => SessionOutcome::Error,
        OneShotOutcome::Timeout => SessionOutcome::Timeout,
        OneShotOutcome::SpawnFailed => SessionOutcome::SpawnFailed,
        OneShotOutcome::OutputTooLarge => SessionOutcome::OutputTooLarge,
        OneShotOutcome::Interrupted => SessionOutcome::Interrupted,
    }
}

fn failed(outcome: OneShotOutcome, error: String) -> OneShotResult {
    OneShotResult {
        outcome,
        exit_code: None,
        text: None,
        usage: None,
        error: Some(error),
    }
}

#[derive(Clone, Copy)]
enum OneShotAccess {
    Configured,
    /// A run whose harness is a fixed inspection profile: taken as it is,
    /// with no guard extension added.
    Inspection,
    ReviewObserver {
        checkout: bool,
    },
}

/// The reason of a run that the owner stopped from the window.
const OWNER_STOPPED: &str = "owner-stopped";

pub(super) struct Running {
    access: OneShotAccess,
    tracker: RefCell<Option<Rc<Tracker>>>,
    signal: Rc<AbortSignal>,
    reason: Cell<Option<&'static str>>,
    done: Done,
}

// Keep the configured agent name for reporting without granting the
// observer its socket authority (it could even be chief-of-staff).
fn socket_authority(caller: Caller, running: &[(String, Rc<Running>)]) -> Caller {
    if let Caller::Session { session_id } = &caller
        && running.iter().any(|(id, entry)| {
            id == session_id && matches!(entry.access, OneShotAccess::ReviewObserver { .. })
        })
    {
        return Caller::Unknown {
            reason: "native review observer".into(),
        };
    }
    caller
}

pub(super) struct Core {
    storage: Rc<Storage>,
    config: FleetConfig,
    run_id: i64,
    /// In start order, like the TS `Map`: the caller classifier takes the first match.
    pub(super) running: RefCell<Vec<(String, Rc<Running>)>>,
    scanner: Rc<ProcessScanner>,
    pub(super) stopping: Cell<bool>,
    homes_env: Vec<(String, String)>,
    pub(super) homes: Homes,
    pub(super) claude_trust: PathBuf,
    bin_dir: PathBuf,
    pub(super) socket_path: PathBuf,
    base_env: Vec<(String, String)>,
    pub(super) live_turns: Rc<RefCell<HashMap<String, super::conversation::LiveProgress>>>,
}

impl Core {
    /// Whether `session` is currently running as an untrusted inspection one-shot.
    pub(super) fn is_inspection(&self, session: &str) -> bool {
        self.running
            .borrow()
            .iter()
            .any(|(id, entry)| id == session && matches!(entry.access, OneShotAccess::Inspection))
    }

    /// Ends the run of this session, if it still runs.
    pub(super) fn stop_run(&self, session: &str) {
        for (id, entry) in self.running.borrow().iter() {
            if id == session {
                if entry.reason.get().is_none() {
                    entry.reason.set(Some(OWNER_STOPPED));
                }
                entry.signal.abort();
            }
        }
    }

    /// Waits for the runs that the owner stopped to be over: one that ignores the signal still acts
    /// until it is killed.
    pub(super) async fn stopped_runs_over(&self) {
        let stopped: Vec<Done> = self
            .running
            .borrow()
            .iter()
            .filter(|(_, entry)| entry.reason.get() == Some(OWNER_STOPPED))
            .map(|(_, entry)| entry.done.clone())
            .collect();
        for done in stopped {
            done.wait().await;
        }
    }

    fn path_env(&self) -> String {
        let path = self
            .base_env
            .iter()
            .find(|(key, _)| key == "PATH")
            .map(|(_, value)| value.as_str())
            .filter(|path| !path.is_empty());
        match path {
            Some(path) => format!("{}:{path}", self.bin_dir.display()),
            None => self.bin_dir.to_string_lossy().into_owned(),
        }
    }

    fn check_agent(&self, agent: Option<&str>) -> CallResult<()> {
        if let Some(agent) = agent
            && !self.config.agents.iter().any(|spec| spec.name == agent)
        {
            return Err(CallError::range(format!("unknown agent {agent}")));
        }
        Ok(())
    }
}

struct Unregister {
    core: Rc<Core>,
    id: String,
    done: Done,
}

impl Drop for Unregister {
    fn drop(&mut self) {
        self.core
            .running
            .borrow_mut()
            .retain(|(id, _)| *id != self.id);
        self.done.finish();
    }
}

// Pi versions differ in extension, MCP and project-trust support. Probe the
// configured binary outside the PR checkout, before giving it the diff.
async fn check_pi_observer(
    binary: &str,
    profile: &HarnessProfile,
    core: &Core,
) -> Result<(), String> {
    use crate::harness::run::{ReadCommandOptions, read_command};
    let args = ["--no-extensions", "--no-approve", "--help"].map(String::from);
    let mut env: Vec<_> = core
        .base_env
        .iter()
        .filter(|(key, _)| key == "PATH")
        .cloned()
        .collect();
    let dir = core.bin_dir.to_string_lossy().into_owned();
    env.extend([
        ("PI_CODING_AGENT_DIR".into(), dir.clone()),
        ("HOME".into(), dir),
    ]);
    let help = read_command(
        binary,
        &args,
        5_000,
        Some(&ReadCommandOptions {
            cwd: Some(core.bin_dir.clone()),
            env: Some(env),
            ..Default::default()
        }),
    )
    .await
    .map_err(|_| {
        "Pi native review observer unavailable: could not read Pi CLI capabilities".to_string()
    })?;
    let flags: Vec<_> = help
        .split_whitespace()
        .map(|word| word.trim_end_matches(','))
        .collect();
    for flag in profile
        .args
        .iter()
        .flatten()
        .filter(|arg| arg.starts_with("--no-"))
    {
        if !flags.contains(&flag.as_str()) {
            return Err(format!(
                "Pi native review observer unavailable: installed Pi must support {flag}"
            ));
        }
    }
    Ok(())
}

/// The harness of a configured or inspection one-shot: fleet's guard is added
/// to a Pi profile only for a configured one.
fn one_shot_profile(
    profile: HarnessProfile,
    access: &OneShotAccess,
    guard: &str,
) -> HarnessProfile {
    match access {
        OneShotAccess::Configured => with_pi_guard(profile, guard),
        _ => profile,
    }
}

pub(super) async fn inspect(
    core: Rc<Core>,
    request: OneShotRequest,
) -> CallResult<DaemonOneShotResult> {
    run_one_shot(core, request, OneShotAccess::Inspection).await
}

pub(super) async fn run_configured_streaming(
    core: Rc<Core>,
    request: OneShotRequest,
    on_stdout_line: Box<dyn Fn(&str)>,
) -> CallResult<DaemonOneShotResult> {
    run_one_shot_stream(
        core,
        request,
        OneShotAccess::Configured,
        Some(on_stdout_line),
    )
    .await
}

/// Runs a relay's plan adversary with its output in a tab of its thread's
/// workspace. The tab waits for the first line, so a refused run opens none.
async fn run_adversary(
    core: Rc<Core>,
    herdr: Rc<dyn PaneRuntime>,
    log_line: Rc<dyn Fn(&str)>,
    request: OneShotRequest,
) -> CallResult<DaemonOneShotResult> {
    let dir = request.cwd.clone();
    let path = adversary_tab::log_path(&dir);
    let name = request.label.profile.clone().unwrap_or_default();
    let title = format!("plan adversary {name} on {dir}");
    let log = match AdversaryLog::create(&path, request.harness.kind, &title) {
        Ok(log) => Rc::new(RefCell::new(log)),
        Err(error) => {
            log_line(&format!("relay: cannot write {path}: {error}"));
            return run_one_shot(core, request, OneShotAccess::Configured).await;
        }
    };
    let thread = request
        .chain
        .as_deref()
        .and_then(|chain| chain.strip_prefix(ADVERSARY_CHAIN))
        .map(str::to_string);
    let first_line = Rc::new(tokio::sync::Notify::new());
    let on_line: Box<dyn Fn(&str)> = {
        let log = Rc::clone(&log);
        let first_line = Rc::clone(&first_line);
        Box::new(move |line| {
            let _ = log.borrow_mut().line(line);
            first_line.notify_one();
        })
    };
    let run = run_configured_streaming(Rc::clone(&core), request, on_line);
    let tab = async {
        first_line.notified().await;
        let label = format!("relay:{name}");
        if let Err(why) = show_adversary(
            &core.storage,
            herdr.as_ref(),
            thread.as_deref(),
            &dir,
            &label,
            &path,
        )
        .await
        {
            log_line(&format!("relay: no tab for {title}: {why}; read {path}"));
        }
    };
    tokio::pin!(run, tab);
    let result = tokio::select! {
        result = &mut run => result,
        () = &mut tab => run.await,
    };
    let outcome = match &result {
        Ok(DaemonOneShotResult::Paused) => "paused".to_string(),
        Ok(DaemonOneShotResult::Done { result, .. }) => match &result.error {
            Some(error) => format!("{}: {error}", outcome_name(result.outcome)),
            None => outcome_name(result.outcome).to_string(),
        },
        Err(error) => error.message().to_string(),
    };
    let _ = log.borrow_mut().end(&outcome);
    result
}

async fn show_adversary(
    storage: &Storage,
    herdr: &dyn PaneRuntime,
    thread: Option<&str>,
    dir: &str,
    label: &str,
    path: &str,
) -> Result<(), String> {
    let workspace = storage
        .open_sessions()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|session| {
            session.thread.as_deref() == thread && session.runtime.as_deref() == Some(herdr.name())
        })
        .find_map(|session| session.workspace_id)
        .ok_or("its thread has no open pane")?;
    adversary_tab::open_tab(herdr, &workspace, dir, label, path, std::process::id())
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn run_one_shot(
    core: Rc<Core>,
    request: OneShotRequest,
    access: OneShotAccess,
) -> CallResult<DaemonOneShotResult> {
    run_one_shot_stream(core, request, access, None).await
}

async fn run_one_shot_stream(
    core: Rc<Core>,
    request: OneShotRequest,
    access: OneShotAccess,
    on_stdout_line: Option<Box<dyn Fn(&str)>>,
) -> CallResult<DaemonOneShotResult> {
    if request.prompt.len() > MAX_PROMPT_BYTES {
        return Err(CallError::range(format!(
            "prompt is larger than {MAX_PROMPT_BYTES} bytes"
        )));
    }
    if request.timeout_ms <= 0 || request.timeout_ms > MAX_TIMEOUT_MS {
        return Err(CallError::range(format!(
            "timeoutMs must be an integer from 1 to {MAX_TIMEOUT_MS}"
        )));
    }
    core.check_agent(request.agent.as_deref())?;
    let kind = request.harness.kind;
    let done = |result: OneShotResult| {
        Ok(DaemonOneShotResult::Done {
            result,
            session_id: None,
        })
    };
    if core.stopping.get() {
        return done(failed(OneShotOutcome::Interrupted, "daemon stopped".into()));
    }
    if core.storage.paused()? {
        return Ok(DaemonOneShotResult::Paused);
    }
    let binaries = &core.config.binaries;
    let binary = match kind.as_str() {
        "pi" => binaries.pi.clone(),
        "claude" => binaries.claude.clone(),
        _ => binaries.codex.clone(),
    }
    .filter(|binary| !binary.is_empty());
    let Some(binary) = binary else {
        return done(failed(
            OneShotOutcome::SpawnFailed,
            format!(
                "no binary configured for {} in fleet.toml [binaries]",
                kind.as_str()
            ),
        ));
    };
    let profile = match access {
        OneShotAccess::Configured | OneShotAccess::Inspection => one_shot_profile(
            request.harness,
            &access,
            &core.bin_dir.join(PI_GUARD).to_string_lossy(),
        ),
        OneShotAccess::ReviewObserver { checkout } => {
            let profile = match review_observer(&request.harness, checkout) {
                Ok(profile) => profile,
                Err(reason) => return done(failed(OneShotOutcome::SpawnFailed, reason)),
            };
            if kind == HarnessKind::Pi {
                let checked = check_pi_observer(&binary, &profile, &core).await;
                // The daemon may have paused or begun draining while checking Pi.
                if core.stopping.get() {
                    return done(failed(OneShotOutcome::Interrupted, "daemon stopped".into()));
                }
                if core.storage.paused()? {
                    return Ok(DaemonOneShotResult::Paused);
                }
                if let Err(reason) = checked {
                    return done(failed(OneShotOutcome::SpawnFailed, reason));
                }
            }
            profile
        }
    };
    let id = uuid_v4();
    core.storage.begin_labeled_session(
        &id,
        core.run_id,
        kind.as_str(),
        None,
        request.agent.as_deref(),
        request.chain.as_deref(),
        request.stack.as_deref(),
        &request.label,
    )?;
    if let Some(ask) = &request.ask {
        core.storage.set_session_ask(&id, ask)?;
    }
    if let Some(op) = request
        .chain
        .as_deref()
        .and_then(|chain| chain.strip_prefix(super::exchange::DESKTOP_CHAIN))
    {
        core.storage.bind_turn_session(op, &id)?;
    }
    let entry = Rc::new(Running {
        access,
        tracker: RefCell::new(None),
        signal: Rc::new(AbortSignal::default()),
        reason: Cell::new(None),
        done: Done::new(),
    });
    core.running
        .borrow_mut()
        .push((id.clone(), Rc::clone(&entry)));
    let _unregister = Unregister {
        core: Rc::clone(&core),
        id: id.clone(),
        done: entry.done.clone(),
    };
    let mut env: HashMap<String, String> = core.base_env.iter().cloned().collect();
    env.extend(core.homes_env.iter().cloned());
    match access {
        OneShotAccess::Configured | OneShotAccess::Inspection => {
            env.insert("PATH".into(), core.path_env());
            env.insert("FLEET_SESSION_ID".into(), id.clone());
            env.insert(
                "FLEET_SOCKET".into(),
                core.socket_path.to_string_lossy().into_owned(),
            );
        }
        OneShotAccess::ReviewObserver { .. } => {
            env.retain(|key, _| {
                !key.starts_with("FLEET_") && !key.starts_with("GH_") && !key.starts_with("GITHUB_")
            });
        }
    }
    let spawned = Rc::clone(&entry);
    let recorder = Rc::clone(&core.storage);
    let session = id.clone();
    let options = OneShotOptions {
        binary,
        profile,
        prompt: request.prompt.clone(),
        cwd: request.cwd.clone(),
        timeout_ms: request.timeout_ms as u64,
        env: env.into_iter().collect(),
        scanner: Rc::clone(&core.scanner),
        signal: Some(Rc::clone(&entry.signal)),
        on_spawn: Some(Box::new(move |tracker| {
            *spawned.tracker.borrow_mut() = Some(Rc::clone(tracker));
            recorder
                .set_session_process(
                    &session,
                    i64::from(tracker.root()),
                    tracker.root_started_at_ms(),
                )
                .map_err(|error| error.message().to_string())
        })),
        on_stdout_line,
    };
    let result = match access {
        OneShotAccess::Configured | OneShotAccess::Inspection => run_harness(options).await,
        OneShotAccess::ReviewObserver { .. } => {
            crate::harness::run::run_review_observer(options).await
        }
    };
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => failed(OneShotOutcome::SpawnFailed, error),
    };
    core.storage.end_session(
        &id,
        &SessionEnd {
            outcome: if outcome.outcome == OneShotOutcome::Interrupted
                && entry.reason.get() == Some("daemon-stopped")
            {
                SessionOutcome::DaemonStopped
            } else {
                session_outcome(outcome.outcome)
            },
            exit_code: outcome.exit_code.map(i64::from),
            tokens: outcome.usage.map(|usage| SessionTokens {
                input_tokens: usage.input_tokens as i64,
                cached_input_tokens: usage.cached_input_tokens as i64,
                output_tokens: usage.output_tokens as i64,
            }),
        },
    )?;
    Ok(DaemonOneShotResult::Done {
        result: outcome,
        session_id: Some(id),
    })
}

enum Probe {
    Absent,
    Stale,
    Running,
    Error(String),
}

fn code_or_text(error: &std::io::Error) -> String {
    errno::code_name(error).map_or_else(|| error.to_string(), str::to_string)
}

async fn probe_socket(path: &Path) -> Probe {
    if let Err(error) = fs::symlink_metadata(path) {
        return if error.kind() == std::io::ErrorKind::NotFound {
            Probe::Absent
        } else {
            Probe::Error(code_or_text(&error))
        };
    }
    let connecting = tokio::net::UnixStream::connect(path);
    match tokio::time::timeout(Duration::from_millis(PROBE_TIMEOUT_MS), connecting).await {
        Err(_) => Probe::Error(format!("no answer within {PROBE_TIMEOUT_MS} ms")),
        Ok(Ok(_)) => Probe::Running,
        Ok(Err(error)) => match errno::code_name(&error) {
            Some("ECONNREFUSED" | "ENOENT" | "ENOTSOCK") => Probe::Stale,
            _ => Probe::Error(code_or_text(&error)),
        },
    }
}

fn self_check(path: &Path, native: &dyn Native) -> Option<String> {
    let observed = match std::os::unix::net::UnixStream::connect(path) {
        Err(error) => error.to_string(),
        Ok(client) => match native.peer_pid(client.as_raw_fd()) {
            Ok(pid) if pid as u32 == std::process::id() => {
                match native.peer_alive(client.as_raw_fd()) {
                    Ok(alive) if alive.as_ref().is_none_or(|alive| alive()) => return None,
                    Ok(_) => "the peer reads as gone".to_string(),
                    Err(error) => error.to_string(),
                }
            }
            Ok(pid) => format!("peer pid {pid}, expected {}", std::process::id()),
            Err(error) => error.to_string(),
        },
    };
    Some(format!("peerPid self-check failed: {observed}"))
}

fn remove_stray_temps(bin_dir: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(bin_dir)? {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        let Some(digits) = WRAPPER_TEMP.captures(&name).and_then(|found| found.get(1)) else {
            continue;
        };
        if digits.as_str().parse::<i64>().is_ok_and(alive) {
            continue;
        }
        let _ = fs::remove_file(bin_dir.join(&*name));
    }
    Ok(())
}

fn fs_text(error: &std::io::Error, syscall: &str, path: &Path) -> String {
    errno::fs_message(error, syscall, &path.to_string_lossy())
}

fn make_private_dir(path: &Path) -> Result<(), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| fs_text(&error, "mkdir", path))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|error| fs_text(&error, "chmod", path))
}

pub(super) fn cli_path(option: &Option<PathBuf>) -> PathBuf {
    if let Some(cli) = option {
        return cli.clone();
    }
    let here = std::env::current_exe().unwrap_or_default();
    cli_near(here.parent().unwrap_or(Path::new("")))
}

/// The CLI installed with the daemon of this folder. When it is nowhere, it can still
/// be put back beside the daemon.
fn cli_near(dir: &Path) -> PathBuf {
    let beside = dir.join("fleet");
    let above = dir.parent().map(|dir| dir.join("fleet"));
    above
        .filter(|above| !beside.exists() && above.exists())
        .unwrap_or(beside)
}

fn write_wrapper(bin_dir: &Path, cli: &Path) -> Result<(), String> {
    make_private_dir(bin_dir)?;
    remove_stray_temps(bin_dir).map_err(|error| fs_text(&error, "scandir", bin_dir))?;
    let script = format!(
        "#!/bin/sh\nexec {} \"$@\"\n",
        shell_quote(&cli.to_string_lossy())
    );
    write_bin(bin_dir, "fleet", &script)?;
    write_bin(
        bin_dir,
        PI_GUARD,
        &pi_guard(&bin_dir.join("fleet").to_string_lossy()),
    )
}

/// The fleet-guard extension's file name in the daemon's `bin` folder.
pub const PI_GUARD: &str = "fleet-guard.ts";

/// Writes `bin_dir/name` through a temp file and a rename, mode 0755.
fn write_bin(bin_dir: &Path, name: &str, script: &str) -> Result<(), String> {
    let target = bin_dir.join(name);
    let temp = bin_dir.join(format!(".{name}.{}.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o755)
            .open(&temp)
            .map_err(|error| fs_text(&error, "open", &temp))?;
        file.write_all(script.as_bytes())
            .map_err(|error| fs_text(&error, "write", &temp))?;
    }
    fs::set_permissions(&temp, fs::Permissions::from_mode(0o755))
        .map_err(|error| fs_text(&error, "chmod", &temp))?;
    fs::rename(&temp, &target).map_err(|error| fs_text(&error, "rename", &target))
}

pub(super) fn sync_method(
    access: Access,
    handler: impl Fn(Option<Value>, CallContext) -> CallResult<Value> + 'static,
) -> Method {
    async_method(access, move |params, ctx| {
        std::future::ready(handler(params, ctx))
    })
}

pub(super) fn async_method<F, Fut>(access: Access, handler: F) -> Method
where
    F: Fn(Option<Value>, CallContext) -> Fut + 'static,
    Fut: Future<Output = CallResult<Value>> + 'static,
{
    Method {
        access,
        handler: Rc::new(
            move |params, ctx| -> LocalFuture<'static, CallResult<Value>> {
                Box::pin(handler(params, ctx))
            },
        ),
    }
}

pub(super) async fn context_pane_states(
    listed: &[Value],
    pane_state: &PaneStateFn,
) -> CallResult<Vec<Value>> {
    let reads = listed
        .iter()
        .map(|thread| async move {
            match thread.get("session").and_then(Value::as_str) {
                None => Ok(Value::Null),
                Some(session) => read_pane_state(pane_state, session, Some(CONTEXT_PANE_MS))
                    .await
                    .map(|state| json!(state.as_str())),
            }
        })
        .collect();
    crate::exec::join_all(reads).await.into_iter().collect()
}

/// `timeline {epoch, after, limit, thread, project, since}`: the journal page
/// above a cursor, kept to one thread, one project or a recent window. A
/// cursor of another database, or above its newest `seq`, reads as none.
pub(super) fn timeline(storage: &Storage, params: Option<&Value>) -> CallResult<Value> {
    let input = record(params)?;
    if input.keys().any(|key| {
        !matches!(
            key.as_str(),
            "epoch" | "after" | "limit" | "thread" | "project" | "since"
        )
    }) {
        return Err(CallError::range(
            "timeline takes only epoch, after, limit, thread, project and since",
        ));
    }
    let named = |name: &str| -> CallResult<Option<String>> {
        match optional_text(&input, name)? {
            Some(value) if value.is_empty() => Err(CallError::range(format!(
                "timeline {name} must not be empty"
            ))),
            value => Ok(value),
        }
    };
    let since = match optional_text(&input, "since")? {
        None => None,
        Some(window) => {
            let age = super::threads::prune_age_ms(&window)
                .filter(|ms| *ms > 0)
                .ok_or_else(|| {
                    CallError::range(
                        "timeline since needs a positive integer s, m, h or d (at most 36500d)",
                    )
                })?;
            Some(iso_string(now_ms() - age))
        }
    };
    let filter = JournalFilter {
        thread: named("thread")?,
        project: named("project")?,
        since,
    };
    let sent = optional_text(&input, "epoch")?;
    let after =
        match input.get("after") {
            None => None,
            Some(value) => Some(value.as_i64().filter(|after| *after >= 0).ok_or_else(|| {
                CallError::range("timeline after must be an integer of at least 0")
            })?),
        };
    if after.is_some() && sent.is_none() {
        return Err(CallError::range("timeline after needs epoch"));
    }
    let limit = match input.get("limit") {
        None => 500,
        Some(value) => value
            .as_u64()
            .filter(|limit| (1..=500).contains(limit))
            .ok_or_else(|| CallError::range("timeline limit must be an integer from 1 to 500"))?,
    };
    let epoch = storage.journal_epoch()?;
    let foreign = sent.is_some_and(|sent| sent != epoch);
    let page = storage.journal_after(after.filter(|_| !foreign), limit as usize, &filter)?;
    Ok(json!({
        "epoch": epoch,
        "events": page.events.iter().map(|event| json!({
            "seq": event.seq, "at": event.at, "kind": event.kind,
            "thread": event.thread, "subject": event.subject, "text": event.text,
            "slug": event.slug, "project": event.project,
        })).collect::<Vec<_>>(),
        "next": page.next,
        "skipped": page.skipped,
        "reset": page.reset || foreign,
    }))
}

pub(super) fn no_params(params: &Option<Value>, what: &str) -> CallResult<()> {
    if params.is_some() && !record(params.as_ref())?.is_empty() {
        return Err(CallError::other(format!("{what} takes no params")));
    }
    Ok(())
}

fn pane_state_of(panes: &Rc<Panes>) -> PaneStateFn {
    let panes = Rc::clone(panes);
    Rc::new(move |id: &str| {
        let panes = Rc::clone(&panes);
        let id = id.to_string();
        Box::pin(async move { panes.state(&id).await })
    })
}

fn pane_observe_of(panes: &Rc<Panes>) -> PaneStateFn {
    let panes = Rc::clone(panes);
    Rc::new(move |id: &str| {
        let panes = Rc::clone(&panes);
        let id = id.to_string();
        Box::pin(async move { panes.observe(&id).await })
    })
}

pub struct Daemon {
    pub socket_path: PathBuf,
    pub run: RunRecord,
    core: Rc<Core>,
    panes: Rc<Panes>,
    herdr: Rc<dyn PaneRuntime>,
    asks: Rc<super::asks::Asks>,
    socket: SocketServer,
    ticks: Rc<super::ticks::Ticks>,
    callees: Rc<super::callees::Callees>,
    effects: Rc<super::effects::Effects>,
    interruptions: Rc<super::interruptions::Interruptions>,
    ladder: Rc<super::ladder::Ladder>,
    balancer_timer: RefCell<Option<JoinHandle<()>>>,
    dispatcher: Rc<Dispatcher>,
    routine_watch: Option<Rc<super::routines::RoutineWatch>>,
    tokens: Rc<super::tokens::Tokens>,
    /// The chief's exchange first, then each specialist's.
    exchanges: Rc<Vec<Rc<super::exchange::Exchange>>>,
    briefs: Rc<super::brief::Briefs>,
    review_loop: Option<Rc<super::reviews::Reviews>>,
    linear: Option<Rc<super::linear::Linear>>,
    prs: Option<Rc<super::prs::Prs>>,
    automations: Rc<super::automations::Automations>,
    slack: Option<Rc<super::slack::Slack>>,
    push: Option<Rc<super::push::Push>>,
    decider: Rc<super::decider::Decider>,
    event_router: Rc<super::event_router::EventRouter>,
    ahead: Rc<super::ahead::Ahead>,
    threads: Rc<super::threads::Threads>,
    jobs: Rc<Jobs>,
    prune_timer: RefCell<Option<JoinHandle<()>>>,
    health_timer: RefCell<Option<JoinHandle<()>>>,
    tracking_timer: RefCell<Option<JoinHandle<()>>>,
    review_watch_timer: RefCell<Option<JoinHandle<()>>>,
    routine_timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
    log: Rc<dyn Fn(&str)>,
    stop_deadline: Duration,
}

fn startup_failure(storage: &Storage, run_id: i64) -> Result<(), StorageError> {
    let ended = storage.end_run(run_id, RunEnd::StartupFailed);
    let closed = storage.close();
    ended.and(closed)
}

/// Report how an approved configuration write took effect.
pub(super) fn config_applied(
    proposal: &ProposalRecord,
    mut value: Value,
    restart: &Rc<dyn Fn() -> String>,
) -> Value {
    if applied_config(proposal)
        && let Value::Object(map) = &mut value
    {
        map.insert("restart".into(), Value::String(restart()));
    }
    value
}

pub struct InvestigationAsk<'a> {
    pub projects: &'a [ProjectSpec],
    pub fallbacks: &'a [Option<&'a str>],
    pub located: Option<(String, String, String)>,
    pub tickets: &'a [String],
    pub text: &'a str,
    pub task: &'a str,
    /// `investigate`, or `ticket` to find or create the Linear ticket.
    pub mode: &'a str,
    /// The Slack thread's root ts, which tells apart tickets with no key.
    pub thread: &'a str,
    /// The Slack channel of `thread`, where a ticket discussion posts its ticket's link.
    pub channel: &'a str,
    /// Set for a keyless `@fleet fix`: the discussion only drafts the ticket, and Fleet
    /// creates and takes it.
    pub fix: Option<&'a crate::storage::db::SlackFixStart>,
    /// The path of a Claude skill's `SKILL.md`, when the Claude home has it.
    pub skill: &'a dyn Fn(&str) -> Option<String>,
}

const TICKET_SKILL: &str = "linear-ticket-create";

fn mapped_teams(projects: &[ProjectSpec]) -> Vec<&str> {
    let mut teams: Vec<&str> = Vec::new();
    for team in projects
        .iter()
        .filter_map(|project| project.linear.as_ref().map(|map| map.team.as_str()))
    {
        if !teams.contains(&team) {
            teams.push(team);
        }
    }
    teams
}

fn ticket_task(projects: &[ProjectSpec], skill: &str, request: &str) -> String {
    let teams = mapped_teams(projects);
    let teams = if teams.is_empty() {
        String::new()
    } else {
        format!(", in one of the teams {}", teams.join(", "))
    };
    format!(
        "Find or create the Linear ticket for this, for the owner, who asked from Slack with `@fleet ticket`.\n\
         1. Run `/{TICKET_SKILL}` on the request below. If the Skill tool refuses it, read `{skill}` and follow it: the owner asked for it.\n\
         2. First search Linear for an open ticket that already covers the request, the tickets the thread names included; if one does, reuse it and create nothing.\n\
         3. Otherwise create one ticket, one behavior, in a Backlog state{teams}. Write its title and description in your own words: copy no secret, token or personal data from the thread.\n\
         4. Implement nothing, change no code, start no thread. Ask the owner with `fleet question` only when an ambiguity blocks, in at most two short sentences with no secret or personal data from the thread.\n\
         5. Your report is at most two short sentences: the ticket key, title and URL, and whether it was found or created. When a ticket was found or created, end it, before its `## Remember` section, with the line `fleet-ticket-result: <KEY>`, the ticket key alone.\n\n{request}"
    )
}

/// Ends every discussion asked from Slack. Its draft once stayed in a chat reply,
/// and the thread worked on until the owner ended it by hand.
const SLACK_END: &str = "\n\nThe owner asked from Slack and waits for your report, not a reply in this pane: once your task is done, write your report to the report file named above, then run `fleet thread done`. Fleet reads only that file.";

/// The task of a keyless fix's discussion: a draft only, since Fleet creates the ticket
/// itself and checks it against what it sent before taking it.
fn fix_task(projects: &[ProjectSpec], skill: &str, request: &str) -> String {
    let teams = mapped_teams(projects).join(", ");
    format!(
        "Draft the Linear ticket for this, for the owner, who asked from Slack with `@fleet fix`. Fleet creates the ticket from your draft, then fixes it.\n\
         1. Run `/{TICKET_SKILL}` in its draft-only mode on the request below. If the Skill tool refuses it, read `{skill}` and follow its draft-only mode: the owner asked for it.\n\
         2. Create or edit nothing in Linear: Fleet creates the ticket itself, and this thread has no Linear tools.\n\
         3. Draft one ticket, one behavior, for one of the teams {teams}. Write its title and description in your own words: copy no secret, token or personal data from the thread.\n\
         4. Implement nothing, change no code, start no thread. Ask the owner with `fleet question` only when an ambiguity blocks, in at most two short sentences with no secret or personal data from the thread.\n\
         5. Your report is at most two short sentences: the draft's team and title. End it, before its `## Remember` section, with one line `fleet-ticket-draft: {{\"team\":\"<KEY>\",\"title\":\"<title>\",\"description\":\"<description>\"}}`: strict JSON on that one line, the team key alone, a title of at most 240 characters, a Markdown description of at most 8000 characters with its newlines written as \\n.\n\n{request}"
    )
}

/// Starts a thread for the owner from Slack: its label `project/slug (id)` and its id. The
/// thread records `slack` as it is admitted, before its session can ask anything.
async fn start_labelled(
    threads: &Rc<super::threads::Threads>,
    params: &Value,
    slack: Option<crate::storage::db::SlackStart>,
) -> Result<(String, String), String> {
    let started = threads
        .start_with_slack(&Caller::Owner, Some(params), slack)
        .await
        .map_err(|error| error.message().to_string())?;
    let word = |key: &str| params[key].as_str().unwrap_or_default().to_string();
    Ok((
        format!("{}/{} ({})", word("project"), word("slug"), started.thread),
        started.thread,
    ))
}

pub async fn start_investigation<Start, Started>(
    ask: InvestigationAsk<'_>,
    linear: Option<&super::linear::Linear>,
    log: &dyn Fn(&str),
    on_claude: &dyn Fn(&mut Value),
    start: Start,
) -> Result<String, String>
where
    Start: FnOnce(Value, crate::storage::db::SlackStart) -> Started,
    Started: Future<Output = Result<String, String>>,
{
    if ask.fix.is_some()
        && (ask.mode != "ticket" || ask.channel.is_empty() || ask.thread.is_empty())
    {
        return Err("invalid fix request.".to_string());
    }
    if ask.fix.is_some() && linear.is_none() {
        return Err("Linear is not set up.".to_string());
    }
    let chosen = super::slack::intent::investigation(
        ask.projects,
        ask.fallbacks,
        ask.located,
        ask.tickets,
        ask.text,
    )?;
    let asked = chosen.ticket.as_deref().filter(|ticket| {
        super::slack::intent::ticket_ids(ask.text)
            .iter()
            .any(|id| id == ticket)
    });
    let skill = if ask.mode == "ticket" {
        Some(
            (ask.skill)(TICKET_SKILL)
                .ok_or_else(|| format!("the Claude home has no skill {TICKET_SKILL}"))?,
        )
    } else {
        None
    };
    super::linear::check_investigated(linear, asked, log).await?;
    let (slug, mut task) = match &skill {
        Some(skill) if ask.fix.is_some() => {
            // One slug per fix command, so a failed draft never holds the next one's.
            let since = ask.fix.map(|fix| fix.since.as_str()).unwrap_or_default();
            (
                format!(
                    "{}{}",
                    super::threads::FIX_DISCUSSION,
                    slug_digits(since, super::threads::FIX_DISCUSSION)
                ),
                fix_task(ask.projects, skill, ask.task),
            )
        }
        Some(skill) => {
            // With no ticket key, the thread's ts tells two requests apart.
            let slug = match &chosen.ticket {
                Some(ticket) => format!("{}-ticket", ticket.to_lowercase()),
                None => format!("ticket-{}", slug_digits(ask.thread, "ticket-"))
                    .trim_end_matches('-')
                    .to_string(),
            };
            (slug, ticket_task(ask.projects, skill, ask.task))
        }
        None => (
            chosen.slug,
            format!(
                "Investigate this for the owner, who asked from Slack: find the cause, and write it with the fix you recommend in your report.\n\n{}",
                ask.task
            ),
        ),
    };
    if let Some((repo, dir)) = &chosen.repo {
        task.push_str(&format!(
            "\n\nThe code of {repo} is at {dir}: read it there and change nothing in it."
        ));
    }
    task.push_str(SLACK_END);
    let mut started = json!({
        "project": chosen.project,
        "slug": slug,
        "task": task,
        "discussion": true,
    });
    on_claude(&mut started);
    if ask.fix.is_some() {
        // Only Claude's session denies the Linear tools to a fix discussion.
        started["harness"] = json!("claude");
    }
    // Its questions stay in the owner's DM; a ticket discussion owes its thread a link.
    let slack = if ask.mode == "ticket" && !ask.channel.is_empty() && !ask.thread.is_empty() {
        crate::storage::db::SlackStart::Ticket(crate::storage::db::SlackTicketStart {
            channel: ask.channel.to_string(),
            root_ts: ask.thread.to_string(),
            fix: ask.fix.cloned(),
        })
    } else {
        crate::storage::db::SlackStart::Origin
    };
    start(started, slack).await
}

/// The digits of a Slack ts, as many as fit a slug after `prefix`.
fn slug_digits(ts: &str, prefix: &str) -> String {
    ts.chars()
        .filter(char::is_ascii_digit)
        .take(super::slack::intent::SLUG_MAX - prefix.len())
        .collect()
}

pub async fn start_daemon(options: DaemonOptions) -> Result<Daemon, StartupError> {
    let activity_lines: Rc<RefCell<VecDeque<String>>> = Rc::new(RefCell::new(VecDeque::new()));
    let log: Rc<dyn Fn(&str)> = {
        let outer = options.log.clone();
        let lines = Rc::clone(&activity_lines);
        Rc::new(move |line: &str| {
            let mut lines = lines.borrow_mut();
            if lines.len() >= ACTIVITY_LINES {
                lines.pop_front();
            }
            lines.push_back(line.to_string());
            drop(lines);
            if let Some(outer) = &outer {
                outer(line);
            }
        })
    };
    let health = crate::health::Recorder::new(Rc::clone(&log), Rc::new(now_ms));
    let registry: Rc<ToolRegistry> = options
        .registry
        .clone()
        .unwrap_or_else(|| Rc::new(builtin_tools()));
    let boot = super::modes::boot(&options.config_dir, &options.data_dir, &registry)
        .map_err(StartupError)?;
    let config = boot.config;
    let base_env = options
        .environment
        .clone()
        .unwrap_or_else(|| std::env::vars().collect());
    let mode_configs = Rc::new(super::modes::ModeConfigs::new(&options.config_dir, &config));
    let moves = Rc::new(super::modes::Moves::new(
        Rc::clone(&mode_configs),
        config.mode.clone(),
        &base_env,
    ));

    let socket_path = options.data_dir.join("fleet.sock");
    if socket_path.as_os_str().len() > MAX_SOCKET_PATH_BYTES {
        return Err(StartupError(format!(
            "socket path is longer than {MAX_SOCKET_PATH_BYTES} bytes: {}",
            socket_path.display()
        )));
    }
    make_private_dir(&options.data_dir).map_err(StartupError)?;

    let native: Rc<dyn Native> = match &options.native {
        Some(factory) => factory().map_err(StartupError)?,
        None => Rc::new(load_native()),
    };

    let shown = socket_path.display();
    match probe_socket(&socket_path).await {
        Probe::Running => {
            return Err(StartupError(format!(
                "a fleet daemon is already serving {shown}"
            )));
        }
        Probe::Error(error) => {
            return Err(StartupError(format!(
                "cannot tell whether {shown} is in use ({error}); left untouched"
            )));
        }
        Probe::Stale => {
            log(&format!("removing stale socket {shown}"));
            fs::remove_file(&socket_path)
                .map_err(|error| StartupError(fs_text(&error, "unlink", &socket_path)))?;
        }
        Probe::Absent => {}
    }

    let bin_dir = options.data_dir.join("bin");
    write_wrapper(&bin_dir, &cli_path(&options.cli)).map_err(StartupError)?;
    let settings = Rc::new(hook_settings(&bin_dir.join("fleet").to_string_lossy()));

    let on_fatal = Rc::clone(&options.on_fatal);
    let storage = Rc::new(Storage::open(options.data_dir.join("fleet.sqlite"))?);
    storage.set_mode(config.mode.as_deref());
    if let Some(error) = &boot.error {
        log(&format!(
            "mode: {error}; started on the base config, launches held"
        ));
        storage.set_mode_hold(Some(error));
    }
    storage.set_specialists(config.agents.iter().filter_map(|agent| {
        let specialist = agent.specialist.as_ref()?;
        Some((agent.name.clone(), specialist.repos.clone()))
    }));
    storage.set_live_starts(config.automations.iter().filter_map(|rule| {
        use crate::config::schema::{AutomationMode, AutomationOn};
        use crate::storage::db::{EventKind, LiveStart};
        let kind = match rule.on {
            AutomationOn::Feedback => EventKind::Feedback,
            AutomationOn::Red => EventKind::Red,
            AutomationOn::Conflict => EventKind::Conflict,
            AutomationOn::Thread | AutomationOn::Ticket => return None,
        };
        (rule.mode == AutomationMode::Live).then(|| LiveStart {
            name: rule.name.clone(),
            kind,
            repos: rule.repos.clone(),
        })
    }));
    let (run, previous) = match storage.begin_run(i64::from(std::process::id())) {
        Ok(started) => started,
        Err(error) => {
            let _ = storage.close();
            return Err(error.into());
        }
    };
    storage.recover_turns()?;
    log(&format!("run {} started", run.id));
    if let Some(previous) = &previous
        && !previous.clean
    {
        log(&format!(
            "previous run {} ended without a clean stop",
            previous.id
        ));
    }
    let table: Rc<dyn ProcessTable> = native.clone();
    let scanner = ProcessScanner::new(Rc::clone(&table));
    let shadow_processes = super::ahead_processes::ShadowProcesses::with_scanner(
        Rc::clone(&storage),
        Rc::clone(&table),
        Rc::clone(&scanner),
        Rc::clone(&on_fatal),
    );
    if !shadow_processes.recover().await? {
        log("ahead: unreaped process identities retained; shadow execution waits");
    }
    let homes = super::modes::transcript_homes(&config.homes, &base_env);
    let trust_file = super::modes::claude_trust_file(&config.homes, &base_env);
    let untrusted = Arc::new(Mutex::new(create_trust_reader(trust_file.clone())));
    let homes_env = super::modes::homes_env(&config.homes, &base_env);
    storage.set_health_recorder(health.clone())?;
    let core = Rc::new(Core {
        storage: Rc::clone(&storage),
        config: config.clone(),
        run_id: run.id,
        running: RefCell::new(Vec::new()),
        scanner: Rc::clone(&scanner),
        stopping: Cell::new(false),
        homes_env,
        homes,
        claude_trust: trust_file,
        bin_dir: bin_dir.clone(),
        socket_path: socket_path.clone(),
        base_env,
        live_turns: Rc::new(RefCell::new(HashMap::new())),
    });
    let native_notifier = options.native_notifier.and_then(|install| {
        match install(&options.data_dir) {
            Ok(binary) => binary,
            Err(error) => {
                log(&format!(
                    "Fleet notification bundle unavailable, keeping the previous sender: {error}"
                ));
                None
            }
        }
    });
    let herdr: Rc<dyn PaneRuntime> = crate::runtime::create(
        &config,
        &options.runtime,
        native_notifier,
        Some(health.clone()),
    );
    let mut pane_env = vec![("PATH".to_string(), core.path_env())];
    if let Some(home) = options
        .environment
        .as_deref()
        .and_then(|env| super::modes::env_value(env, "HOME"))
    {
        pane_env.push(("HOME".to_string(), home.to_string()));
    }
    pane_env.extend(core.homes_env.iter().cloned());
    let panes = create_panes(PaneDeps {
        storage: Rc::clone(&storage),
        herdr: herdr.clone(),
        scanner: Rc::clone(&scanner),
        table: Rc::clone(&table),
        run_id: run.id,
        socket_path: socket_path.to_string_lossy().into_owned(),
        env: pane_env.clone(),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        paused: {
            let storage = Rc::clone(&storage);
            let on_fatal = Rc::clone(&on_fatal);
            Rc::new(move || match storage.paused() {
                Ok(paused) => paused,
                Err(error) => {
                    on_fatal(&error);
                    false
                }
            })
        },
        stopping: {
            let core = Rc::clone(&core);
            Rc::new(move || core.stopping.get())
        },
        kill_grace_ms: options.pane_kill_grace_ms.unwrap_or(PANE_KILL_GRACE_MS),
    });
    let swept: Result<(), StorageError> = async {
        for session in storage.open_sessions()? {
            if session.kind == SessionKind::Pane {
                panes.sweep(&session).await?;
                continue;
            }
            let info = session.pid.and_then(|pid| table.process_info(pid as i32));
            if let (Some(pid), Some(started), Some(info)) =
                (session.pid, session.pid_started_at_ms, info)
                && info.started_at_ms == started
            {
                let orphan = Tracker::new(Rc::clone(&table), pid as i32);
                orphan.scan(None);
                orphan.signal(libc::SIGKILL);
                log(&format!(
                    "session {} outlived its daemon; its processes were killed",
                    session.id
                ));
            } else {
                log(&format!("session {} ended while no daemon ran", session.id));
            }
            storage.end_session(
                &session.id,
                &SessionEnd {
                    outcome: SessionOutcome::Crashed,
                    exit_code: None,
                    tokens: None,
                },
            )?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = swept {
        panes.stop().await;
        herdr.shutdown().await;
        let _ = startup_failure(&storage, run.id);
        return Err(error.into());
    }

    let threads_slot: Rc<Slot<super::threads::Threads>> = Rc::new(Slot::default());
    let jobs = create_jobs(JobsOptions {
        storage: Rc::clone(&storage),
        data_dir: options.data_dir.clone(),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        wake: {
            let threads = Rc::clone(&threads_slot);
            Rc::new(move |thread: &str| {
                if let Some(threads) = threads.get() {
                    threads.woken(thread);
                }
            })
        },
        process_info: {
            let native = Rc::clone(&native);
            Rc::new(move |pid| native.process_info(pid))
        },
        max_ms: None,
    });
    jobs.sweep();
    let classify_connection = {
        let jobs = Rc::clone(&jobs);
        let shadow_processes = Rc::clone(&shadow_processes);
        let storage = Rc::clone(&storage);
        let core = Rc::clone(&core);
        let panes = Rc::clone(&panes);
        let native = Rc::clone(&native);
        let on_fatal = Rc::clone(&on_fatal);
        Rc::new(move |connection: &Connection| -> Result<Caller, String> {
            let Some(fd) = connection.fd else {
                return Ok(Caller::Unknown {
                    reason: "connection fd is not readable".into(),
                });
            };
            let sessions = match storage.open_sessions() {
                Ok(sessions) => sessions,
                Err(error) => {
                    on_fatal(&error);
                    return Err(error.message().to_string());
                }
            };
            let is_session = |pid: i32, started: f64| -> Option<String> {
                for session in &sessions {
                    if session.pid == Some(i64::from(pid))
                        && session.pid_started_at_ms == Some(started)
                    {
                        return Some(session.id.clone());
                    }
                }
                for (id, entry) in core.running.borrow().iter() {
                    if entry
                        .tracker
                        .borrow()
                        .as_ref()
                        .is_some_and(|tracker| tracker.matches(pid, started))
                    {
                        return Some(id.clone());
                    }
                }
                panes.matches(pid, started)
            };
            let peer = native.peer_pid(fd).map_err(|error| error.to_string())?;
            let alive = native.peer_alive(fd).map_err(|error| error.to_string())?;
            let snapshot = core
                .scanner
                .caller_snapshot(peer)
                .map_err(|error| error.to_string())?;
            if let Err(error) = shadow_processes.persist(&snapshot) {
                on_fatal(&error);
                return Err(error.message().to_string());
            }
            let is_job = |pid: i32, info: &crate::peer::native::ProcessInfo| {
                shadow_processes
                    .find(pid, info)
                    .or_else(|| jobs.find(pid, info.started_at_ms))
                    .or_else(|| jobs.group(info.pgid))
            };
            let caller = classify_caller(
                peer,
                &is_session,
                &is_job,
                &|pid| snapshot.get(&pid).copied(),
                if alive.is_some() {
                    f64::INFINITY
                } else {
                    connection.connected_at_ms
                },
            );
            let marked = match (&caller, native.environments()) {
                (Caller::Owner, Some(table)) => refuse_marked(
                    peer,
                    table,
                    &|pid| snapshot.get(&pid).copied(),
                    &Live {
                        session: &|id| {
                            sessions.iter().any(|session| session.id == id)
                                || core.running.borrow().iter().any(|(open, _)| open == id)
                        },
                        job: &|id| jobs.is_live(id),
                    },
                ),
                _ => None,
            };
            let caller = marked.map_or(caller, |reason| Caller::Unknown { reason });
            if !matches!(caller, Caller::Unknown { .. }) && alive.is_some_and(|alive| !alive()) {
                return Ok(Caller::Unknown {
                    reason: format!("caller {peer} exited before it was verified"),
                });
            }
            Ok(socket_authority(caller, &core.running.borrow()))
        })
    };

    let fleet = FleetSpec {
        timezone: config.timezone.clone(),
        agents: config.agents.clone(),
        projects: config.projects.clone().into(),
    };
    let callees_slot: Rc<Slot<super::callees::Callees>> = Rc::new(Slot::default());
    let effects_slot: Rc<Slot<super::effects::Effects>> = Rc::new(Slot::default());
    let ticks_slot: Rc<Slot<super::ticks::Ticks>> = Rc::new(Slot::default());
    let review_watch = Rc::new(RefCell::new(None::<ReviewWatch>));
    let reviews: Rc<dyn Fn() -> Option<ReviewWatch>> = {
        let review_watch = Rc::clone(&review_watch);
        Rc::new(move || review_watch.borrow().clone())
    };
    let (published, observed) = tokio::sync::watch::channel(Default::default());
    let mut poller = config
        .sources
        .routines
        .clone()
        .map(|dir| super::routines::Poller::new(dir, config.timezone.clone(), published));
    if let Some(reader) = &mut poller {
        reader.refresh().await;
    }
    let routine_detail = observed.clone();
    let routines: Arc<dyn Fn() -> Option<Routines> + Send + Sync> =
        Arc::new(move || observed.borrow().0.clone());
    let local_routines: Rc<dyn Fn() -> Option<Routines>> = {
        let routines = Arc::clone(&routines);
        Rc::new(move || routines())
    };
    let reviewer = config
        .agents
        .iter()
        .find(|agent| Some(&agent.name) == config.reviews.agent.as_ref())
        .cloned();
    let pr_reviews: Rc<dyn Fn() -> Option<Vec<ReviewRecord>>> = {
        let storage = Rc::clone(&storage);
        let on_fatal = Rc::clone(&on_fatal);
        let has_reviewer = reviewer.is_some();
        let orgs = config.github.orgs.clone();
        Rc::new(move || {
            if !has_reviewer {
                return None;
            }
            match storage.reviews_in_orgs(REVIEW_STATES, 20, &orgs) {
                Ok(found) => Some(found),
                Err(error) => {
                    on_fatal(&error);
                    None
                }
            }
        })
    };
    let mut asks_options = AsksOptions::new(Rc::clone(&storage), fleet.clone());
    asks_options.git = config.binaries.git.clone();
    asks_options.deadline_ms = options.ask_deadline_ms;
    asks_options.wait_ms = options.ask_wait_ms;
    asks_options.log = Some(Rc::clone(&log));
    asks_options.reviews = Some(Rc::clone(&reviews));
    asks_options.pr_reviews = Some(Rc::clone(&pr_reviews));
    asks_options.routines = Some(Rc::clone(&local_routines));
    asks_options.on_recorded = Some({
        let callees = Rc::clone(&callees_slot);
        Rc::new(move || {
            if let Some(callees) = callees.get() {
                callees.dispatch();
            }
        })
    });
    asks_options.on_thread_question = Some({
        let threads = Rc::clone(&threads_slot);
        Rc::new(move |thread: &str, question: &str| match threads.get() {
            Some(threads) => threads.questioned(thread, question),
            None => Ok(()),
        })
    });
    asks_options.on_thread_answer = Some({
        let threads = Rc::clone(&threads_slot);
        Rc::new(
            move |thread: &str, question: &crate::storage::db::QuestionRecord| match threads.get() {
                Some(threads) => threads.answered(thread, question),
                None => Ok(()),
            },
        )
    });
    let asks = create_asks(asks_options);

    let projects_slot: Rc<Slot<super::projects::Projects>> = Rc::new(Slot::default());
    let config_slot: Rc<Slot<super::config_files::ConfigFiles>> = Rc::new(Slot::default());
    let mut proposals_options =
        ProposalsOptions::new(Rc::clone(&storage), fleet.clone(), Rc::clone(&registry));
    proposals_options.ttl_ms = options.proposal_ttl_ms;
    proposals_options.on_approved = Some({
        let effects = Rc::clone(&effects_slot);
        Rc::new(move || {
            if let Some(effects) = effects.get() {
                effects.dispatch();
            }
        })
    });
    proposals_options
        .appliers
        .insert(PROJECT_TOOL.to_string(), {
            let projects = Rc::clone(&projects_slot);
            Rc::new(move |args: &Value| match projects.get() {
                Some(projects) => projects.apply(args),
                None => Err(CallError::other("projects are not ready")),
            })
        });
    proposals_options.appliers.insert(CONFIG_TOOL.to_string(), {
        let files = Rc::clone(&config_slot);
        Rc::new(move |args: &Value| match files.get() {
            Some(files) => files.apply(args),
            None => Err(CallError::other("config files are not ready")),
        })
    });
    let proposals = create_proposals(proposals_options);

    let restart: Rc<dyn Fn() -> String> = {
        let restart = options.restart.clone();
        let config_dir = options.config_dir.clone();
        let data_dir = options.data_dir.clone();
        let registry = Rc::clone(&registry);
        let log = Rc::clone(&log);
        Rc::new(move || {
            let Some(restart) = restart.clone() else {
                return format!(
                    "restart needs the {}; restart the daemon yourself",
                    crate::service::manager::own_job_name()
                );
            };
            if let Err(error) = super::modes::check_next(&config_dir, &data_dir, &registry) {
                return error;
            }
            log("restarting");
            tokio::task::spawn_local(async move {
                tokio::task::yield_now().await;
                restart();
            });
            "restarting".to_string()
        })
    };
    let linear_slot: Rc<Slot<super::linear::Linear>> = Rc::new(Slot::default());
    let orders_slot: Rc<Slot<super::orders::Orders>> = Rc::new(Slot::default());
    let reload: Rc<dyn Fn() -> String> = {
        let intake = Rc::downgrade(&linear_slot);
        let restart = Rc::clone(&restart);
        let active = config.clone();
        let config_dir = options.config_dir.clone();
        let registry = Rc::clone(&registry);
        let storage = Rc::clone(&storage);
        let catalog = fleet.projects.clone();
        Rc::new(move || {
            let mut candidate =
                match check_start_in(&config_dir, &registry, None, active.mode.as_deref()) {
                    Ok(config) => config,
                    Err(error) => return error,
                };
            let projects = catalog.snapshot();
            let candidate_projects =
                std::mem::replace(&mut candidate.projects, active.projects.clone());
            for project in projects.iter().filter(|project| {
                !candidate_projects
                    .iter()
                    .any(|candidate| candidate.slug == project.slug)
            }) {
                match storage.has_live_work(&project.slug) {
                    Ok(false) => {}
                    Ok(true) => {
                        return format!(
                            "project {} has live threads; resolve them first",
                            project.slug
                        );
                    }
                    Err(error) => return error.to_string(),
                }
            }
            if candidate != active
                || active
                    .agents
                    .iter()
                    .filter_map(|agent| agent.project.as_deref())
                    .any(|slug| {
                        projects
                            .iter()
                            .find(|project| project.slug == slug)
                            .map(|project| &project.dir)
                            != candidate_projects
                                .iter()
                                .find(|project| project.slug == slug)
                                .map(|project| &project.dir)
                    })
            {
                return restart();
            }
            if let Some(linear) = intake.upgrade().and_then(|slot| slot.get()) {
                linear.invalidate_origins();
            }
            if *projects == candidate_projects {
                return "unchanged".into();
            }
            catalog.replace(candidate_projects);
            "reloaded".into()
        })
    };
    projects_slot.set(Rc::new(create_projects(ProjectsOptions {
        config_dir: options.config_dir.clone(),
        data_dir: options.data_dir.clone(),
        binaries: config.binaries.clone(),
        storage: Rc::clone(&storage),
        propose: {
            let proposals = Rc::clone(&proposals);
            let reload = Rc::clone(&reload);
            Rc::new(move |session, args, summary| {
                let reserved =
                    proposals.reserve(session, PROJECT_TOOL, &args.to_value(), summary)?;
                let pending =
                    reserved.proposal.status == crate::storage::db::ProposalStatus::Pending;
                let reserved = proposals.proposed(session, reserved)?;
                if !pending {
                    return Ok(reserved.to_value());
                }
                Ok(config_applied(
                    &reserved.proposal,
                    reserved.to_value(),
                    &reload,
                ))
            })
        },
        restart: Rc::clone(&reload),
    })));
    config_slot.set(Rc::new(create_config_files(ConfigFilesOptions {
        log: Rc::clone(&log),
        config_dir: options.config_dir.clone(),
        registry: Rc::clone(&registry),
        storage: Rc::clone(&storage),
        propose: {
            let proposals = Rc::clone(&proposals);
            let reload = Rc::clone(&reload);
            Rc::new(move |session, change, summary| {
                let reserved =
                    proposals.reserve(session, CONFIG_TOOL, &change.to_value(), summary)?;
                let pending =
                    reserved.proposal.status == crate::storage::db::ProposalStatus::Pending;
                let reserved = proposals.proposed(session, reserved)?;
                if !pending {
                    return Ok(reserved.to_value());
                }
                Ok(config_applied(
                    &reserved.proposal,
                    reserved.to_value(),
                    &reload,
                ))
            })
        },
        restart: Rc::clone(&reload),
    })));
    let hid_idle: HidIdle = match options.hid_idle.clone() {
        Some(hid_idle) => hid_idle,
        None => {
            let reader = Rc::new(
                create_idle_reader(
                    config
                        .host
                        .idle
                        .clone()
                        .unwrap_or_else(|| vec![local_idle()]),
                    Rc::clone(&log),
                    IDLE_TIMEOUT_MS,
                )
                .with_health(health.clone()),
            );
            Rc::new(move || {
                let reader = Rc::clone(&reader);
                Box::pin(async move { reader.read().await })
            })
        }
    };
    // The agent of an exchange, with fleet's hook folded into a Claude
    // pane's settings and the Pi guard on a Pi one.
    let exchange_agent = |mut agent: crate::config::schema::AgentSpec, cwd: &Path, out: &Path| {
        let (profile, named_profile) = exchange_agent_profile(&agent, &config.profiles, cwd);
        agent.harness = profile;
        let settings_hash = if agent.harness.kind == HarnessKind::Claude {
            match fs::create_dir_all(cwd)
                .and_then(|()| fs::create_dir_all(out.parent().unwrap_or(cwd)))
                .map_err(|error| format!("cannot create the exchange folder: {error}"))
                .and_then(|()| {
                    with_settings_fingerprint(
                        agent.harness.args.get_or_insert_with(Vec::new),
                        &settings,
                        cwd,
                        out,
                    )
                }) {
                Ok(hash) => hash,
                Err(error) => {
                    log(&format!(
                        "{}: {error}; its settings do not apply",
                        agent.name
                    ));
                    None
                }
            }
        } else {
            None
        };
        agent.harness = with_pi_guard(agent.harness, &bin_dir.join(PI_GUARD).to_string_lossy());
        (agent, named_profile, settings_hash)
    };
    let exchange_deps = |resolved: Option<(
        crate::config::schema::AgentSpec,
        Option<String>,
        Option<String>,
    )>,
                         cwd: String,
                         name_tab: Option<NameTabFn>| {
        let (agent, named_profile, settings_hash) = match resolved {
            Some((agent, named_profile, settings_hash)) => {
                (Some(agent), named_profile, settings_hash)
            }
            None => (None, None, None),
        };
        ExchangeDeps {
            agent,
            named_profile,
            profile_dir: options.data_dir.clone(),
            settings_hash,
            cwd,
            storage: Rc::clone(&storage),
            panes: Rc::new(Rc::clone(&panes)),
            context: {
                let asks = Rc::clone(&asks);
                Rc::new(move |session_id: &str| {
                    asks.context(
                        &Caller::Session {
                            session_id: session_id.to_string(),
                        },
                        None,
                    )
                })
            },
            context_size: {
                let core = Rc::clone(&core);
                let size: ContextSizeFn = Rc::new(move |harness, cwd, since_ms, marker| {
                    let homes = core.homes.clone();
                    Box::pin(super::tasks::read_harness_files(move || {
                        read_context_size(&harness, &cwd, since_ms, &homes, Some(&marker))
                    }))
                });
                size
            },
            log: Rc::clone(&log),
            on_fatal: Rc::clone(&on_fatal),
            name_tab,
            sweep_ms: options.exchange_sweep_ms,
            cold_ms: options.exchange_cold_ms.map(|ms| ms as i64),
            now: None,
            moves: Some(Rc::clone(&moves)),
        }
    };
    let exchange_dir = options.data_dir.join("exchange");
    let name_tab = exchange_name_tab(Rc::clone(&storage), Rc::clone(&herdr));
    let chief = create_exchange(exchange_deps(
        config
            .agents
            .iter()
            .find(|agent| agent.name == INTERLOCUTOR)
            .cloned()
            .map(|agent| {
                exchange_agent(
                    agent,
                    &exchange_dir,
                    &options.data_dir.join("exchange.settings.json"),
                )
            }),
        exchange_dir.to_string_lossy().into_owned(),
        Some(name_tab),
    ));
    // ADR 0024 amended: a specialist with `exchange: true` keeps its own
    // exchange, with no tab name, in the folder its ticks run in.
    let exchanges: Rc<Vec<Rc<super::exchange::Exchange>>> = Rc::new(
        std::iter::once(chief)
            .chain(
                config
                    .agents
                    .iter()
                    .filter(|agent| {
                        agent
                            .specialist
                            .as_ref()
                            .is_some_and(|specialist| specialist.exchange)
                    })
                    .filter_map(|agent| {
                        let cwd = match session_cwd(agent, &config.projects, &options.data_dir) {
                            Ok(cwd) => cwd,
                            Err(error) => {
                                log(&format!("exchange {}: no folder: {error}", agent.name));
                                return None;
                            }
                        };
                        let out = options
                            .data_dir
                            .join("agents")
                            .join(format!("{}.exchange.settings.json", agent.name));
                        let agent = exchange_agent(agent.clone(), Path::new(&cwd), &out);
                        Some(create_exchange(exchange_deps(Some(agent), cwd, None)))
                    }),
            )
            .collect(),
    );
    let threads = super::threads::create_threads(super::threads::ThreadDeps {
        fleet: fleet.clone(),
        storage: Rc::clone(&storage),
        panes: Rc::new(Rc::clone(&panes)),
        git: config.binaries.git.clone(),
        gh: config.binaries.gh.clone(),
        context: {
            let asks = Rc::clone(&asks);
            Rc::new(move |project: &str| {
                asks.context(&Caller::Owner, Some(&json!({ "project": project })))
            })
        },
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        remember: {
            let proposals = Rc::clone(&proposals);
            Rc::new(
                move |session: &str, thread: &str, project: &str, text: &str| {
                    proposals.lesson(session, thread, project, text).map(|_| ())
                },
            )
        },
        stopping: {
            let core = Rc::clone(&core);
            Rc::new(move || core.stopping.get())
        },
        sweep_ms: options.thread_sweep_ms,
        pr_sweep_ms: options.thread_pr_sweep_ms,
        quiet_pr_ms: None,
        busy_wait_ms: None,
        sleep_after_ms: options.thread_sleep_after_ms,
        start_grace_ms: None,
        threads_root: None,
        context_size: Some({
            let core = Rc::clone(&core);
            let size: ContextSizeFn = Rc::new(move |harness, cwd, since_ms, marker| {
                let homes = core.homes.clone();
                Box::pin(super::tasks::read_harness_files(move || {
                    read_context_size(&harness, &cwd, since_ms, &homes, Some(&marker))
                }))
            });
            size
        }),
        turn: Some({
            let core = Rc::clone(&core);
            let turn: TurnFn = Rc::new(move |harness, cwd, since_ms, marker| {
                let homes = core.homes.clone();
                Box::pin(super::tasks::read_harness_files(move || {
                    read_turn(&harness, &cwd, since_ms, &homes, Some(&marker))
                }))
            });
            turn
        }),
        size_ms: options.thread_size_ms,
        harnesses: HARNESS_KINDS
            .into_iter()
            .filter(|kind| config.binaries.harness(*kind).is_some())
            .collect(),
        profiles: config.profiles.clone(),
        fallbacks: config.fallbacks.clone(),
        settings: Some(settings.to_string()),
        pi_guard: Some(bin_dir.join(PI_GUARD).to_string_lossy().into_owned()),
        adversaries: config.relay.adversaries.clone(),
        intake: config.linear.as_ref().map(|linear| linear.project.clone()),
        moves: Some(Rc::clone(&moves)),
        status_dir: Some(options.data_dir.join("worktree-status")),
        one_shot: Some({
            let core = Rc::clone(&core);
            let herdr = Rc::clone(&herdr);
            let log = Rc::clone(&log);
            Rc::new(
                move |request: OneShotRequest| -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
                    if request.label.stage == Some(SessionStage::Adversary) {
                        return Box::pin(run_adversary(
                            Rc::clone(&core),
                            Rc::clone(&herdr),
                            Rc::clone(&log),
                            request,
                        ));
                    }
                    Box::pin(run_one_shot(Rc::clone(&core), request, OneShotAccess::Configured))
                },
            )
        }),
    });
    threads_slot.set(Rc::clone(&threads));
    threads.set_jobs(Rc::clone(&jobs));
    threads.set_setup_env(pane_env);
    let pane_state = pane_state_of(&panes);
    let spend_lock = Rc::new(tokio::sync::Mutex::new(()));
    let interruptions = create_interruptions(InterruptionsOptions {
        storage: Rc::clone(&storage),
        herdr: herdr.clone(),
        pane_state: Rc::clone(&pane_state),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        sweep_ms: options.interrupt_sweep_ms,
        now: None,
        spend: Some(SpendOptions {
            homes: core.homes.clone(),
            timezone: config.timezone.clone(),
            threshold: config.alerts.thread_tokens_per_day,
            budget: Budget::default(),
            lock: Rc::clone(&spend_lock),
        }),
        has_interlocutor: config.agents.iter().any(|agent| agent.name == INTERLOCUTOR),
    });
    let push = config.firebase.clone().map(|firebase| {
        super::push::Push::new(super::push::PushOptions {
            storage: Rc::clone(&storage),
            data_dir: options.data_dir.clone(),
            config: firebase,
            curl: config.binaries.curl().to_string(),
            security: config.binaries.security().to_string(),
            health: health.clone(),
            log: Rc::clone(&log),
            on_fatal: Rc::clone(&on_fatal),
            look_ms: options.interrupt_sweep_ms,
        })
    });
    let ladder = super::ladder::create_ladder(super::ladder::LadderDeps {
        storage: Rc::clone(&storage),
        pane_state: Rc::clone(&pane_state),
        prompt: {
            let panes = Rc::clone(&panes);
            Rc::new(move |id: String, text: String| {
                let panes = Rc::clone(&panes);
                Box::pin(async move { Panes::prompt(&panes, &id, &text, 30_000, false).await })
            })
        },
        handover: {
            let threads = Rc::clone(&threads);
            Rc::new(move |id: String, step: String| {
                let threads = Rc::clone(&threads);
                Box::pin(async move {
                    threads
                        .handover_now(&Caller::Owner, Some(&json!({"id": id, "step": step})))
                        .await
                        .map(|_| ())
                })
            })
        },
        rule_on: {
            let catalog = fleet.projects.clone();
            Rc::new(move |project: &str| {
                catalog.get(project).is_some_and(|project| {
                    crate::config::schema::wake_rule_enabled(
                        &project,
                        crate::config::schema::WakeRule::IdleLadder,
                    )
                })
            })
        },
        has_report: {
            let threads = Rc::clone(&threads);
            Rc::new(move |thread| threads.has_report(thread))
        },
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        sweep_ms: options.interrupt_sweep_ms,
        now: None,
    });

    let pr_overview: super::pr_overview::PrSlot = Rc::default();
    let mode_fn: Rc<dyn Fn() -> CallResult<Value>> = {
        use std::os::unix::fs::MetadataExt;
        type EntryStamp = (String, u64, u64, i64, i64);
        type ModeCache = (
            std::time::Instant,
            Vec<EntryStamp>,
            Rc<super::modes::ModeConfigs>,
            Vec<String>,
        );
        const MODE_CACHE_TTL: Duration = Duration::from_secs(60);
        let stamp_file = |label: String, path: &Path| -> Option<EntryStamp> {
            let meta = std::fs::metadata(path).ok()?;
            Some((
                label,
                meta.ino(),
                meta.len(),
                meta.mtime(),
                meta.mtime_nsec(),
            ))
        };
        let fingerprint = move |dir: &Path| -> Vec<EntryStamp> {
            let mut stamps = Vec::new();
            if let Some(stamp) = stamp_file("fleet.toml".into(), &dir.join("fleet.toml")) {
                stamps.push(stamp);
            }
            for sub in ["agents", "projects", "automations"] {
                let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if let Some(stamp) = stamp_file(format!("{sub}/{name}"), &entry.path()) {
                        stamps.push(stamp);
                    }
                }
            }
            stamps.sort();
            stamps
        };
        let moves = Rc::clone(&moves);
        let storage = Rc::clone(&storage);
        let running = config.mode.clone();
        let names: Vec<String> = config.modes.keys().cloned().collect();
        let data_dir = options.data_dir.clone();
        let config_dir = options.config_dir.clone();
        let mode_cache: RefCell<Option<ModeCache>> = RefCell::new(None);
        Rc::new(move || {
            let hold = storage.mode_hold();
            let pending = hold.is_none()
                && super::modes::read_mode(&data_dir).is_ok_and(|file| file != running);
            let fp = fingerprint(&config_dir);
            let taken = mode_cache
                .borrow_mut()
                .take()
                .filter(|(at, old_fp, _, _)| at.elapsed() <= MODE_CACHE_TTL && *old_fp == fp);
            let (at, configs, active_names, cacheable) = match taken {
                Some((at, _, configs, cached_names)) => (at, configs, cached_names, true),
                None => {
                    let configs = Rc::new(super::modes::ModeConfigs::unpinned(&config_dir));
                    match crate::config::load::mode_names(&config_dir) {
                        Some(loaded) => (std::time::Instant::now(), configs, loaded, true),
                        None => (std::time::Instant::now(), configs, names.clone(), false),
                    }
                }
            };
            let mut moving = serde_json::Map::new();
            for name in active_names
                .iter()
                .filter(|name| running.as_ref() != Some(*name))
            {
                let switch = super::modes::Moves::new(Rc::clone(&configs), Some(name.clone()), &[]);
                moving.insert(name.clone(), json!(switch.stale(&storage)?));
            }
            if cacheable && !configs.has_failures() {
                *mode_cache.borrow_mut() = Some((at, fp, configs, active_names.clone()));
            }
            Ok(json!({
                "mode": running,
                "pending": pending,
                "modes": active_names,
                "modeError": hold,
                "stale": moves.stale(&storage)?,
                "moves": moving,
            }))
        })
    };
    let pane_observe = pane_observe_of(&panes);
    let board_deps = Rc::new(BoardDeps {
        github_orgs: config.github.orgs.clone(),
        storage: Rc::clone(&storage),
        worker: Some(BoardWorker::new(
            options.data_dir.join("fleet.sqlite"),
            core.claude_trust.clone(),
            reviewer.is_some(),
        )),
        fleet: fleet.clone(),
        pane_state: Rc::clone(&pane_observe),
        blocked_since: {
            let interruptions = Rc::clone(&interruptions);
            Rc::new(move |id: &str| interruptions.blocked_since(id))
        },
        pending: Some({
            let exchanges = Rc::clone(&exchanges);
            Rc::new(move |id: &str| exchanges.iter().find_map(|exchange| exchange.pending(id)))
        }),
        untrusted: None,
        reviews: Some(Rc::clone(&reviews)),
        pr_reviews: None,
        routines: Some(routines),
        recap_at: config
            .slack
            .as_ref()
            .map(|slack| slack.recap_at.clone())
            .unwrap_or_default(),
        prs: Some(super::pr_overview::PrFeed {
            slot: Rc::clone(&pr_overview),
            channel: config
                .slack
                .as_ref()
                .and_then(|slack| slack.tech_pr_channel.clone()),
        }),
        homes: Some(core.homes.clone()),
        turns: Default::default(),
        pid: std::process::id(),
        started_at: run.started_at.clone(),
        rss_bytes: Rc::new(crate::peer::native::rss_bytes),
        now: None,
        mode: Some(Rc::clone(&mode_fn)),
    });
    let jump = Rc::new(create_jump(JumpDeps {
        storage: Rc::clone(&storage),
        herdr: herdr.clone(),
        pane_state: Rc::clone(&pane_state),
        now: None,
    }));

    let slack_slot: Rc<Slot<super::slack::Slack>> = Rc::new(Slot::default());
    let ahead_slot: Rc<Slot<super::ahead::Ahead>> = Rc::new(Slot::default());
    let automations_slot: Rc<Slot<super::automations::Automations>> = Rc::new(Slot::default());
    let prs_slot: Rc<Slot<super::prs::Prs>> = Rc::new(Slot::default());
    let review_slot: Rc<RefCell<Option<super::slack::ReviewStartFn>>> = Rc::default();
    let pause_fn: Rc<dyn Fn() -> CallResult<Value>> = {
        let core = Rc::clone(&core);
        let panes = Rc::clone(&panes);
        let threads = Rc::clone(&threads);
        let log = Rc::clone(&log);
        Rc::new(move || {
            // Atomically set paused and revoke active desktop turns before returning so a
            // rapid pause -> resume can never re-authorize an interrupted Desktop Chief process.
            core.storage.pause_and_revoke_turns()?;
            core.live_turns.borrow_mut().clear();
            for (_, entry) in core.running.borrow().iter() {
                if entry.reason.get().is_none() {
                    entry.reason.set(Some("paused"));
                }
                entry.signal.abort();
            }
            let panes = Rc::clone(&panes);
            threads.interrupted(async move { panes.interrupt().await });
            log("paused");
            Ok(json!({ "paused": true }))
        })
    };
    let resume_fn: Rc<dyn Fn() -> CallResult<Value>> = {
        let core = Rc::clone(&core);
        let log = Rc::clone(&log);
        let ticks = Rc::clone(&ticks_slot);
        let callees = Rc::clone(&callees_slot);
        let effects = Rc::clone(&effects_slot);
        let exchanges = Rc::clone(&exchanges);
        let jobs = Rc::clone(&jobs);
        Rc::new(move || {
            if let Some(error) = core.storage.mode_hold() {
                return Err(CallError::refused(format!(
                    "resume refused: launches are held because the mode cannot load ({error}); fix it with fleet mode <name>"
                )));
            }
            core.storage.set_paused(false)?;
            log("resumed");
            jobs.dispatch();
            if let Some(ticks) = ticks.get() {
                ticks.evaluate()?;
            }
            if let Some(callees) = callees.get() {
                callees.dispatch();
            }
            if let Some(effects) = effects.get() {
                effects.dispatch();
            }
            for exchange in exchanges.iter() {
                exchange.ensure()?;
            }
            Ok(json!({ "paused": false }))
        })
    };
    let proofs = Rc::new(super::proofs::Proofs::new(
        storage.clone(),
        threads.clone(),
        asks.clone(),
        config.binaries.gh.clone(),
        config.github.orgs.clone(),
    ));
    let proc = options.proc.as_deref().unwrap_or(Path::new("/proc"));
    let machine = Rc::new(super::machine::Machine {
        threads: Rc::clone(&threads),
        storage: Rc::clone(&storage),
        projects: board_deps.fleet.projects.clone(),
        git: config.binaries.git.clone(),
        proc: proc.to_path_buf(),
        data: options.data_dir.clone(),
        trust: create_trust_reader(core.claude_trust.clone()),
        pane_state: Rc::clone(&pane_observe),
        blocked_since: {
            let interruptions = Rc::clone(&interruptions);
            Rc::new(move |session: &str| interruptions.blocked_since(session))
        },
    });
    let dispatch = DispatcherDeps {
        settings: config.balancer.clone(),
        threads: Rc::clone(&threads),
        storage: Rc::clone(&storage),
        projects: board_deps.fleet.projects.clone(),
        git: config.binaries.git.clone(),
        here: Rc::clone(&machine),
        log: Rc::clone(&log),
        ssh: options.ssh.clone(),
        pace: Pace::default(),
        minute: {
            let timezone = config.timezone.clone();
            Rc::new(move || super::slack::quiet::local_minute(now_ms(), &timezone))
        },
    };
    let dispatcher =
        Dispatcher::with_links(dispatch, options.ssh.is_none() || options.keep_injected_ssh);
    let mut methods = super::methods::socket_methods(super::methods::MethodDeps {
        linear_slot: Rc::clone(&linear_slot),
        orders_slot: Rc::clone(&orders_slot),
        ahead_slot: Rc::clone(&ahead_slot),
        asks: Rc::clone(&asks),
        automations_slot: Rc::clone(&automations_slot),
        board_deps: Rc::clone(&board_deps),
        routine_detail,
        config: &config,
        config_slot: Rc::clone(&config_slot),
        core: Rc::clone(&core),
        dispatcher: Rc::clone(&dispatcher),
        exchanges: Rc::clone(&exchanges),
        jobs: Rc::clone(&jobs),
        jump: Rc::clone(&jump),
        log: Rc::clone(&log),
        machine,
        mode_fn: Rc::clone(&mode_fn),
        options: &options,
        push: push.clone(),
        panes: Rc::clone(&panes),
        pane_state: Rc::clone(&pane_observe),
        pause_fn: Rc::clone(&pause_fn),
        projects_slot: Rc::clone(&projects_slot),
        proposals: Rc::clone(&proposals),
        prs_slot: Rc::clone(&prs_slot),
        registry: Rc::clone(&registry),
        reload: Rc::clone(&reload),
        restart: Rc::clone(&restart),
        resume_fn: Rc::clone(&resume_fn),
        review_slot: Rc::clone(&review_slot),
        run: &run,
        slack_slot: Rc::clone(&slack_slot),
        proofs: proofs.clone(),
        spend_lock: Rc::clone(&spend_lock),
        storage: Rc::clone(&storage),
        threads: Rc::clone(&threads),
    });

    let hello = Rc::new(OnceCell::<Value>::new());
    methods.insert("hello".into(), {
        let hello = Rc::clone(&hello);
        sync_method(Access::Any, move |params, _| {
            no_params(&params, "hello")?;
            Ok(hello.get().expect("hello manifest initialized").clone())
        })
    });
    let method_access: serde_json::Map<String, Value> = methods
        .iter()
        .map(|(name, method)| (name.clone(), Value::from(method.access.as_str())))
        .collect();
    hello
        .set(json!({
            "protocol": 1,
            "fleet": env!("CARGO_PKG_VERSION"),
            "schema": crate::storage::db::SCHEMA_VERSION,
            "runtime": { "name": herdr.name(), "capabilities": herdr.capabilities() },
            "methods": method_access,
        }))
        .expect("hello manifest initialized once");

    let mut socket_options = SocketServerOptions::new(classify_connection, Rc::clone(&on_fatal));
    socket_options.prepare_caller = Some(scan_preparer(
        Rc::clone(&scanner),
        Some(health.clone()),
        CALLER_SCAN_TOTAL,
    ));
    socket_options.skip_caller_scan.insert("hello".into());
    socket_options.acts_as_owner = {
        let storage = Rc::clone(&storage);
        let on_fatal = Rc::clone(&on_fatal);
        Rc::new(move |id: &str| {
            let caller = Caller::Session {
                session_id: id.to_string(),
            };
            match actor(&storage, &caller, "owner action", "acts as the owner") {
                Ok(_) => true,
                Err(CallError::Storage(error)) => {
                    on_fatal(&error);
                    false
                }
                Err(_) => false,
            }
        })
    };
    socket_options.desktop_gate = Some({
        let storage = Rc::clone(&storage);
        let on_fatal = Rc::clone(&on_fatal);
        Rc::new(move |id: &str, method: &str| {
            match super::exchange::desktop_method_refusal(&storage, id, method) {
                Ok(refusal) => refusal,
                Err(error) => {
                    on_fatal(&error);
                    Some(format!("{method} refused: storage error"))
                }
            }
        })
    });
    socket_options.health = Some(health.clone());
    socket_options.log = Rc::clone(&log);
    socket_options.stopping = {
        let core = Rc::clone(&core);
        Rc::new(move || core.stopping.get())
    };
    let socket = create_socket_server(methods, socket_options);

    let served: Result<(), String> = (|| {
        socket.listen(&socket_path)?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))
            .map_err(|error| fs_text(&error, "chmod", &socket_path))?;
        if let Some(failure) = self_check(&socket_path, native.as_ref()) {
            return Err(failure);
        }
        // Only the process that actually bound the socket can recover a dispatch.
        storage
            .recover_automation_runs(&iso_string(now_ms()))
            .map_err(|error| error.message().to_string())
    })();
    if let Err(error) = served {
        socket.close();
        panes.stop().await;
        herdr.shutdown().await;
        let _ = startup_failure(&storage, run.id);
        return Err(StartupError(format!(
            "cannot serve {}: {error}",
            socket_path.display()
        )));
    }

    let run_one_shot_fn: super::ticks::RunOneShot = {
        let core = Rc::clone(&core);
        Rc::new(move |request: OneShotRequest| -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
            Box::pin(run_one_shot(Rc::clone(&core), request, OneShotAccess::Configured))
        })
    };
    let run_inspection_fn: super::ticks::RunOneShot = {
        let core = Rc::clone(&core);
        Rc::new(move |request: OneShotRequest| -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
            Box::pin(run_one_shot(Rc::clone(&core), request, OneShotAccess::Inspection))
        })
    };
    let ticks = create_ticks(TicksOptions {
        storage: Rc::clone(&storage),
        fleet: fleet.clone(),
        data_dir: options.data_dir.clone(),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        run_one_shot: Rc::clone(&run_one_shot_fn),
        run_in_exchange: Some({
            let exchanges = Rc::clone(&exchanges);
            Rc::new(move |agent: String, text: String, timeout_ms: i64| {
                let exchange = exchanges
                    .iter()
                    .find(|exchange| exchange.name() == agent)
                    .cloned();
                Box::pin(async move {
                    match exchange {
                        Some(exchange) => exchange.run_turn(&text, timeout_ms).await,
                        None => Ok(super::exchange::TurnRun::Unavailable(format!(
                            "{agent} has no exchange"
                        ))),
                    }
                })
            })
        }),
        timeout_ms: options.tick_timeout_ms,
        now: None,
        intake: config.linear.as_ref().map(|linear| linear.project.clone()),
    });
    ticks_slot.set(Rc::clone(&ticks));
    ticks.start();
    let callees = create_callees(CalleesOptions {
        storage: Rc::clone(&storage),
        fleet: fleet.clone(),
        data_dir: options.data_dir.clone(),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        run_one_shot: Rc::clone(&run_one_shot_fn),
    });
    callees_slot.set(Rc::clone(&callees));
    let (interlocutor, interlocutor_cwd) = {
        let agent = config
            .agents
            .iter()
            .find(|agent| agent.name == super::exchange::INTERLOCUTOR)
            .cloned();
        let cwd = match &agent {
            Some(agent) => {
                match super::ticks::session_cwd(agent, &config.projects, &options.data_dir) {
                    Ok(cwd) => Some(cwd),
                    Err(error) => {
                        log(&format!("decider: no folder for {}: {error}", agent.name));
                        None
                    }
                }
            }
            None => None,
        };
        (agent.filter(|_| cwd.is_some()), cwd.unwrap_or_default())
    };
    let mut unavailable: Vec<(String, String)> = Vec::new();
    let addressable: Vec<(crate::config::schema::AgentSpec, String)> = config
        .agents
        .iter()
        .filter(|agent| agent.name != super::exchange::INTERLOCUTOR)
        .filter_map(|agent| {
            match super::ticks::session_cwd(agent, &config.projects, &options.data_dir) {
                Ok(cwd) => Some((agent.clone(), cwd)),
                Err(error) => {
                    log(&format!("slack: no folder for {}: {error}", agent.name));
                    unavailable.push((agent.name.clone(), error.to_string()));
                    None
                }
            }
        })
        .collect();
    let start_thread: super::linear::StartThread = {
        let threads = Rc::clone(&threads);
        Rc::new(move |params| {
            let threads = Rc::clone(&threads);
            Box::pin(async move {
                threads
                    .start(&Caller::Owner, Some(&params))
                    .await
                    .map(|started| started.thread)
                    .map_err(|error| error.message().to_string())
            })
        })
    };
    let prs = config.binaries.gh.as_ref().map(|gh| {
        let prs_deps = super::prs::PrsDeps {
            overview: Some(Rc::clone(&pr_overview)),
            storage: Rc::clone(&storage),
            gh: gh.clone(),
            git: config.binaries.git.clone(),
            repos: Vec::new(),
            start_thread: {
                let threads = Rc::clone(&threads);
                Rc::new(move |params, guard| {
                    let threads = Rc::clone(&threads);
                    Box::pin(
                        async move { threads.start_pr(&params, guard).await.map(|s| s.thread) },
                    )
                })
            },
            start_pinned: {
                let threads = Rc::clone(&threads);
                Some(Rc::new(move |params, guard, pin: super::prs::PrPin| {
                    let threads = Rc::clone(&threads);
                    Box::pin(async move {
                        threads
                            .start_pr_on(&params, guard, Some((&pin.head, &pin.repo)))
                            .await
                            .map(|s| s.thread)
                    })
                }))
            },
            feedback: {
                let threads = Rc::clone(&threads);
                Rc::new(move |event| {
                    threads
                        .admit_pr_feedback(event)
                        .map_err(|error| error.message().to_string())
                })
            },
            log: Rc::clone(&log),
            on_fatal: Rc::clone(&on_fatal),
            poll_ms: None,
            now: None,
            recap: config.slack.as_ref().and_then(|slack| {
                Some(super::recap::Settings {
                    at: slack.recap_at.clone(),
                    channel: slack.tech_pr_channel.clone()?,
                    timezone: config.timezone.clone(),
                })
                .filter(|settings| !settings.at.is_empty())
            }),
            orgs: config.github.orgs.clone(),
            council: config.council.clone(),
            notice: config
                .slack
                .as_ref()
                .filter(|slack| slack.fixed_notice)
                .map(|slack| slack.users.keys().cloned().collect()),
        };
        super::prs::prs_with_projects(prs_deps, Some(fleet.projects.clone()))
    });
    if let Some(prs) = &prs {
        prs_slot.set(Rc::clone(prs));
    }
    use super::automations::DispatchError::{Refused, Uncertain};
    let act: super::automations::DispatchEvent = {
        let prs = prs.clone();
        let threads = Rc::clone(&threads);
        let linear = Rc::clone(&linear_slot);
        Rc::new(move |event: OwnerEvent, action: String| {
            let (prs, threads, linear) = (prs.clone(), Rc::clone(&threads), linear.get());
            Box::pin(async move {
                let no_gh = || Refused("gh is not set up.".into());
                let message = |error: CallError| Uncertain(error.message().into());
                let thread = event.thread.clone();
                let Some(step) = event_step(event.kind, &action) else {
                    return Err(Refused("Unknown action".into()));
                };
                match step {
                    EventStep::StartThread => prs
                        .ok_or_else(no_gh)?
                        .dispatch_event_start(&event)
                        .await
                        .map(|_| ()),
                    EventStep::MarkReady => prs
                        .ok_or_else(no_gh)?
                        .mark_ready(&event.id)
                        .await
                        .map_err(Uncertain),
                    EventStep::Relaunch => {
                        threads
                            .dispatch_relaunch(&event.subject, RELAUNCH_STEP, Some(&event.id))
                            .await
                    }
                    EventStep::RetryTicket => linear
                        .ok_or_else(|| Refused("Linear is not set up.".into()))?
                        .dispatch_retry(&event.subject, Some(&event.id)),
                    EventStep::Resolve => {
                        let id =
                            thread.ok_or_else(|| Refused("This event has no thread.".into()))?;
                        threads
                            .resolve(Some(&json!({ "id": id })))
                            .await
                            .map(|_| ())
                            .map_err(message)
                    }
                    EventStep::Handover => {
                        let id =
                            thread.ok_or_else(|| Refused("This event has no thread.".into()))?;
                        threads
                            .handover_now(
                                &Caller::Owner,
                                Some(&json!({ "id": id, "step": HANDOVER_STEP })),
                            )
                            .await
                            .map(|_| ())
                            .map_err(message)
                    }
                    EventStep::Extend | EventStep::Dismiss => Ok(()),
                }
            })
        })
    };
    let slack_start: super::slack::StartFn = {
        let threads = Rc::clone(&threads);
        Rc::new(move |params: Value| {
            let threads = Rc::clone(&threads);
            Box::pin(async move { Ok(start_labelled(&threads, &params, None).await?.0) })
        })
    };
    let on_claude = {
        let catalog = fleet.projects.clone();
        move |params: &mut Value| {
            if params["project"]
                .as_str()
                .and_then(|slug| catalog.get(slug))
                .is_some_and(|project| project.thread_harness.kind != HarnessKind::Claude)
            {
                params["harness"] = json!("claude");
            }
        }
    };
    let review_route: super::slack::ReviewStartFn = {
        let prs = prs.clone();
        let threads = Rc::clone(&threads);
        let storage = Rc::clone(&storage);
        let watcher_dir = config.sources.review_watch.clone();
        let admission = Rc::new(RefCell::new(HashSet::<String>::new()));
        // The last admission per PR, so an entry that waited for it links that
        // request even once it has settled.
        let admitted = Rc::new(RefCell::new(
            HashMap::<String, (std::time::Instant, String)>::new(),
        ));
        let on_claude = on_claude.clone();
        let slack_on = config.slack.is_some();
        let fallback = config
            .slack
            .as_ref()
            .and_then(|slack| slack.review_project.clone());
        Rc::new(move |params: Value, origin: super::slack::ReviewOrigin| {
            let (prs, threads, storage, admission, admitted) = (
                prs.clone(),
                Rc::clone(&threads),
                Rc::clone(&storage),
                Rc::clone(&admission),
                Rc::clone(&admitted),
            );
            let (fallback, watcher_dir, on_claude) =
                (fallback.clone(), watcher_dir.clone(), on_claude.clone());
            Box::pin(async move {
                use crate::storage::db::{SlackReview, SlackReviewExecutor};
                let repo = params["repo"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let number = params["number"].as_i64().unwrap_or_default();
                let key = format!("{repo}#{number}");
                let asked = std::time::Instant::now();
                // It joins a review that runs: a later failure starts again for it too.
                let by_owner = origin.asked();
                let renew = |thread: &str| {
                    if !by_owner {
                        return Ok(());
                    }
                    storage
                        .renew_slack_review(thread, &crate::time::iso_string(crate::time::now_ms()))
                        .map_err(|e| e.message().to_string())
                };
                // Another entry is admitting this PR: wait for it, then the
                // dedupe below links its request instead of refusing this one.
                let mut waited = 0;
                while !admission.borrow_mut().insert(key.clone()) {
                    if waited >= 600 {
                        return Err("Une review démarre déjà sur cette PR".into());
                    }
                    waited += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                let joined = admitted
                    .borrow()
                    .get(&key)
                    .filter(|(at, _)| *at >= asked && origin.retry.is_none())
                    .map(|(_, thread)| thread.clone());
                if let Some(thread) = joined {
                    admission.borrow_mut().remove(&key);
                    renew(&thread)?;
                    if !origin.channel.is_empty() {
                        storage
                            .adopt_running_local_review(
                                &thread,
                                &origin.channel,
                                &origin.root_ts,
                                &origin.request_ts,
                                &repo,
                                number,
                            )
                            .map_err(|e| e.message().to_string())?;
                    }
                    return Ok(super::slack::ReviewStarted {
                        label: format!(
                            "Review déjà suivie : https://github.com/{repo}/pull/{number}"
                        ),
                        thread,
                    });
                }
                let result = async {
                    if storage.paused().map_err(|e| e.message().to_string())? {
                        return Err("fleet est en pause".into());
                    }
                    let prs = prs.ok_or("gh is not set up.")?;
                    let target = prs.review_target(&repo, number).await?;
                    if let Some(retry) = &origin.retry {
                        let posted = prs.posted_review(&retry.run).await?;
                        retry.check(&target.head, posted.as_ref())?;
                    }
                    // Another author's PR goes through the review watcher: a
                    // review request on GitHub, nothing stored (works without [slack]).
                    if !target.own
                        && origin.retry.is_none()
                        && let Some(dir) = watcher_dir.as_deref()
                    {
                        let label = prs.request_watcher_review(&target, Path::new(dir)).await?;
                        return Ok(super::slack::ReviewStarted {
                            label,
                            thread: String::new(),
                        });
                    }
                    // Own PR dry-runs via pr-review-watch are retired: refuse
                    // before dedup so no posting worker or stale watcher row is reused.
                    if target.own {
                        return Err(
                            "pr-review-watch was retired: no dry-run review on your own PR".into(),
                        );
                    }
                    // The worker fallback stores a SlackReview row, which only
                    // the Slack sweep settles.
                    if !slack_on {
                        return Err(
                            "fleet review needs [slack] configured to settle its result".into()
                        );
                    }
                    let asked = origin.asked() || origin.retry.is_some();
                    let row = SlackReview {
                        thread: String::new(),
                        channel: origin.channel,
                        root_ts: origin.root_ts,
                        request_ts: origin.request_ts,
                        repo: repo.clone(),
                        number,
                        head: target.head.clone(),
                        reviewer: target.reviewer.clone(),
                        own: target.own,
                        baseline_review: target.baseline_review,
                        executor: SlackReviewExecutor::Thread,
                        receipt: None,
                        created_at: origin.created_at,
                        verify_started_at: None,
                        result: None,
                        reaction: "pending".into(),
                        reacted_at: None,
                    };
                    let followed = if origin.retry.is_some() {
                        None
                    } else {
                        // The owner asks again: a review of this PR that runs answers it,
                        // or one waiting for its next attempt starts now.
                        let waiting = if by_owner {
                            storage.hasten_slack_review_retry(
                                &row,
                                &crate::time::iso_string(crate::time::now_ms()),
                            )
                        } else {
                            Ok(None)
                        };
                        match waiting.map_err(|e| e.message().to_string())? {
                            Some(thread) => Some(thread),
                            None => {
                                let running = storage
                                    .pending_slack_review_for(
                                        &repo,
                                        number,
                                        &target.head,
                                        &target.reviewer,
                                        by_owner,
                                    )
                                    .map_err(|e| e.message().to_string())?
                                    .map(|run| run.thread);
                                if let Some(thread) = &running {
                                    renew(thread)?;
                                    if !row.channel.is_empty() {
                                        storage
                                            .adopt_running_local_review(
                                                thread,
                                                &row.channel,
                                                &row.root_ts,
                                                &row.request_ts,
                                                &repo,
                                                number,
                                            )
                                            .map_err(|e| e.message().to_string())?;
                                    }
                                }
                                running
                            }
                        }
                    };
                    if let Some(thread) = followed {
                        return Ok(super::slack::ReviewStarted {
                            label: format!(
                                "Review déjà suivie : https://github.com/{repo}/pull/{number}"
                            ),
                            thread,
                        });
                    }
                    let review = if let Some(retry) = &origin.retry {
                        crate::storage::db::SlackStart::ReviewRetry {
                            from: retry.run.thread.clone(),
                            review: Box::new(row),
                        }
                    } else if origin.again {
                        crate::storage::db::SlackStart::ReviewAgain(Box::new(row))
                    } else {
                        crate::storage::db::SlackStart::Review(Box::new(row))
                    };
                    let mut params = prs
                        .council_params_with(
                            &target,
                            fallback.as_deref(),
                            watcher_dir.as_deref(),
                            asked,
                        )
                        .await?;
                    on_claude(&mut params);
                    threads
                        .supersede_settled_review(
                            params["project"].as_str().unwrap_or_default(),
                            params["slug"].as_str().unwrap_or_default(),
                            &repo,
                            number,
                            origin.retry.as_ref().map(|retry| retry.run.thread.as_str()),
                        )
                        .await
                        .map_err(|e| e.message().to_string())?;
                    let started = threads
                        .start_with_slack(&Caller::Owner, Some(&params), Some(review))
                        .await
                        .map_err(|e| e.message().to_string())?;
                    Ok(super::slack::ReviewStarted {
                        label: format!(
                            "Review via worker : {}/{} ({})",
                            params["project"].as_str().unwrap_or_default(),
                            params["slug"].as_str().unwrap_or_default(),
                            started.thread
                        ),
                        thread: started.thread,
                    })
                }
                .await;
                if let Ok(started) = &result {
                    admitted.borrow_mut().insert(
                        key.clone(),
                        (std::time::Instant::now(), started.thread.clone()),
                    );
                }
                admission.borrow_mut().remove(&key);
                result
            })
        })
    };
    *review_slot.borrow_mut() = Some(Rc::clone(&review_route));
    let slack_investigate: super::slack::StartFn = {
        let prs = prs.clone();
        let linear = Rc::clone(&linear_slot);
        let log = Rc::clone(&log);
        let threads = Rc::clone(&threads);
        let projects = fleet.projects.clone();
        let skills = skill_dirs(HarnessKind::Claude, &core.homes, &homedir())
            .into_iter()
            .next();
        let fallbacks: Vec<Option<String>> = config
            .slack
            .as_ref()
            .map(|slack| {
                vec![
                    slack.investigate_project.clone(),
                    slack.review_project.clone(),
                ]
            })
            .unwrap_or_default();
        Rc::new(move |params: Value| {
            let (prs, threads, on_claude) = (prs.clone(), Rc::clone(&threads), on_claude.clone());
            let (projects, fallbacks, skills) =
                (projects.clone(), fallbacks.clone(), skills.clone());
            let (linear, log) = (linear.get(), Rc::clone(&log));
            Box::pin(async move {
                let strings = |key: &str| -> Vec<String> {
                    params[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                };
                let mut located = None;
                if let Some(prs) = &prs {
                    for repo in strings("repos") {
                        if let Some((project, dir)) = prs.locate(&repo).await {
                            located = Some((project, repo, dir));
                            break;
                        }
                    }
                }
                let fallbacks: Vec<Option<&str>> = fallbacks.iter().map(Option::as_deref).collect();
                let fix = match params.get("fix") {
                    None => None,
                    Some(fix) => Some(super::linear::fix_start(fix)?),
                };
                start_investigation(
                    InvestigationAsk {
                        projects: &projects.snapshot(),
                        fallbacks: &fallbacks,
                        located,
                        tickets: &strings("tickets"),
                        text: params["text"].as_str().unwrap_or_default(),
                        task: params["task"].as_str().unwrap_or_default(),
                        mode: params["mode"].as_str().unwrap_or("investigate"),
                        thread: params["thread"].as_str().unwrap_or_default(),
                        channel: params["channel"].as_str().unwrap_or_default(),
                        fix: fix.as_ref(),
                        skill: &|name| {
                            let path = skills.as_ref()?.join(name).join("SKILL.md");
                            path.is_file().then(|| path.to_string_lossy().into_owned())
                        },
                    },
                    linear.as_deref(),
                    &*log,
                    &on_claude,
                    |started, slack| async move {
                        Ok(start_labelled(&threads, &started, Some(slack)).await?.0)
                    },
                )
                .await
            })
        })
    };
    let slack_fix: super::slack::StartFn = {
        let linear = Rc::clone(&linear_slot);
        Rc::new(move |params: Value| {
            let linear = linear.get();
            Box::pin(async move {
                let ticket = params["ticket"].as_str().unwrap_or_default().to_string();
                linear
                    .ok_or_else(|| "Linear is not set up.".to_string())?
                    .fix(&ticket, params["since"].as_str())
                    .await
            })
        })
    };
    let slack_fix_ticket = {
        let none = "Not started: Linear is not set up.";
        let linear = Rc::clone(&linear_slot);
        let (preflight_linear, create_linear, lookup_linear) =
            (Rc::clone(&linear), Rc::clone(&linear), Rc::clone(&linear));
        super::slack::FixActions {
            draft: {
                let (threads, storage) = (Rc::clone(&threads), Rc::clone(&storage));
                let (linear, log) = (Rc::clone(&linear_slot), Rc::clone(&log));
                Rc::new(move |thread: String| {
                    let (threads, linear, log) =
                        (Rc::clone(&threads), linear.get(), Rc::clone(&log));
                    let record = storage.thread(&thread);
                    Box::pin(async move {
                        let record = match record {
                            Ok(record) => record,
                            Err(error) => {
                                log(&format!("slack: cannot read thread {thread}: {error}"));
                                return super::slack::TicketDraft::Waiting;
                            }
                        };
                        super::linear::ticket_draft(
                            linear.as_deref(),
                            record.as_ref().map(|record| record.state),
                            || record.as_ref().map_or(Ok(None), |r| threads.report_text(r)),
                            &*log,
                        )
                    })
                })
            },
            preflight: Rc::new(move |draft: super::slack::FixDraft, since: String| {
                let linear = preflight_linear.get();
                Box::pin(async move {
                    match linear {
                        Some(linear) => linear.fix_preflight(&draft.team, &since).await,
                        None => Err(none.to_string()),
                    }
                })
            }),
            create: Rc::new(
                move |id: String, team: String, draft: super::slack::FixDraft, since: String| {
                    let linear = create_linear.get();
                    Box::pin(async move {
                        match linear {
                            Some(linear) => {
                                linear.fix_create_issue(&id, &team, &draft, &since).await
                            }
                            None => super::slack::FixCreateOutcome::Unknown,
                        }
                    })
                },
            ),
            lookup: Rc::new(move |id: String| {
                let linear = lookup_linear.get();
                Box::pin(async move {
                    match linear {
                        Some(linear) => linear.fix_lookup(&id).await,
                        None => super::slack::FixLookup::Unknown,
                    }
                })
            }),
            take: Rc::new(move |take: super::slack::TakeFix, owner_only| {
                let linear = linear.get();
                Box::pin(async move {
                    match linear {
                        Some(linear) => linear.fix_take(&take, owner_only).await,
                        None => none.to_string(),
                    }
                })
            }),
        }
    };
    let slack_control = |run: &Rc<dyn Fn() -> CallResult<Value>>, said: &'static str| {
        let run = Rc::clone(run);
        let on_fatal = Rc::clone(&on_fatal);
        let control: super::slack::ControlFn = Rc::new(move || {
            let run = Rc::clone(&run);
            let on_fatal = Rc::clone(&on_fatal);
            Box::pin(async move {
                run().map(|_| said.to_string()).map_err(|error| {
                    if let CallError::Storage(storage_error) = &error {
                        on_fatal(storage_error);
                    }
                    error.message().to_string()
                })
            })
        });
        control
    };
    let slack = config.slack.as_ref().map(|slack| {
        super::slack::create_slack(super::slack::SlackOptions {
            storage: Rc::clone(&storage),
            api: super::slack::api::SlackApi::from_binaries(&config.binaries)
                .with_health(health.clone()),
            config: slack.clone(),
            auto_verdict: config.council.auto_verdict,
            source_policy: config.superagent.sources.get("slack").cloned(),
            timezone: config.timezone.clone(),
            log: Rc::clone(&log),
            on_fatal: Rc::clone(&on_fatal),
            now: None,
            mono: None,
            sweep_ms: options.interrupt_sweep_ms,
            sleep: None,
            actions: super::slack::SlackActions {
                asks: Rc::clone(&asks),
                act: {
                    let act = Rc::clone(&act);
                    Rc::new(move |event, action| {
                        let dispatch = act(event, action);
                        Box::pin(async move {
                            dispatch.await.map_err(|error| error.message().to_string())
                        })
                    })
                },
                start: slack_start,
                ticket_result: {
                    let (threads, storage) = (Rc::clone(&threads), Rc::clone(&storage));
                    let (linear, log) = (Rc::clone(&linear_slot), Rc::clone(&log));
                    Rc::new(move |thread: String| {
                        let (threads, linear, log) =
                            (Rc::clone(&threads), linear.get(), Rc::clone(&log));
                        let record = storage.thread(&thread);
                        Box::pin(async move {
                            let record = match record {
                                Ok(record) => record,
                                Err(error) => {
                                    log(&format!("slack: cannot read thread {thread}: {error}"));
                                    return super::slack::TicketResult::Waiting;
                                }
                            };
                            super::linear::ticket_result(
                                linear.as_deref(),
                                record.as_ref().map(|record| record.state),
                                || record.as_ref().map_or(Ok(None), |r| threads.report_text(r)),
                                &*log,
                            )
                            .await
                        })
                    })
                },
                review: Rc::clone(&review_route),
                review_approval: {
                    let prs = prs.clone();
                    Rc::new(move |run| {
                        let prs = prs.clone();
                        Box::pin(async move {
                            prs.ok_or("gh is not set up.")?.slack_approval(&run).await
                        })
                    })
                },
                review_posted: {
                    let prs = prs.clone();
                    Rc::new(move |run| {
                        let prs = prs.clone();
                        Box::pin(async move {
                            prs.ok_or("gh is not set up.")?.posted_review(&run).await
                        })
                    })
                },
                review_activity: {
                    let prs = prs.clone();
                    Rc::new(move |repo, number| {
                        let prs = prs.clone();
                        Box::pin(async move {
                            prs.ok_or("gh is not set up.")?
                                .review_activity(&repo, number)
                                .await
                        })
                    })
                },
                investigate: slack_investigate,
                fix: slack_fix,
                fix_ticket: slack_fix_ticket,
                pause: slack_control(&pause_fn, "fleet is paused."),
                resume: slack_control(&resume_fn, "fleet resumed."),
                resolve: {
                    let threads = Rc::clone(&threads);
                    Rc::new(move |id: String| {
                        let threads = Rc::clone(&threads);
                        Box::pin(async move {
                            let params = json!({ "id": id });
                            threads
                                .when_free(Some(&params), &super::threads::RESOLVE_PARAMS)
                                .await;
                            threads
                                .resolve(Some(&params))
                                .await
                                .map(|_| ())
                                .map_err(|error| error.message().to_string())
                        })
                    })
                },
                relaunch: {
                    let threads = Rc::clone(&threads);
                    Rc::new(move |id: String| {
                        let threads = Rc::clone(&threads);
                        Box::pin(async move { threads.relaunch(&id, RELAUNCH_STEP).await })
                    })
                },
                activity: {
                    let lines = Rc::clone(&activity_lines);
                    Rc::new(move |id: &str| {
                        let lines = lines.borrow();
                        let mut found: Vec<String> = lines
                            .iter()
                            .rev()
                            .filter(|line| line.contains(id))
                            .take(ACTIVITY_SHOWN)
                            .cloned()
                            .collect();
                        found.reverse();
                        found
                    })
                },
                proposals: Rc::clone(&proposals),
                topo: {
                    let deps = Rc::clone(&board_deps);
                    Rc::new(move |filter: Option<String>| {
                        let deps = Rc::clone(&deps);
                        Box::pin(async move {
                            let value = board_snapshot(&deps).await.map_err(|e| e.to_string())?;
                            let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
                            let snapshot = Snapshot::from_value(value)?;
                            super::slack::topo_blocks(&snapshot, filter.as_deref(), home.as_deref())
                        })
                    })
                },
                restart: Rc::clone(&reload),
                chief: super::slack::ChiefDeps {
                    agent: interlocutor.clone(),
                    cwd: interlocutor_cwd.clone(),
                    agents: addressable,
                    unavailable,
                    run_one_shot: Rc::clone(&run_one_shot_fn),
                    run_inspection: Rc::clone(&run_inspection_fn),
                },
            },
        })
    });
    if let Some(slack) = &slack {
        slack_slot.set(Rc::clone(slack));
    }
    let ahead = super::ahead::create_ahead(super::ahead::AheadDeps {
        storage: Rc::clone(&storage),
        config: config.superagent.clone(),
        fleet: fleet.clone(),
        agent: interlocutor.clone(),
        git: config.binaries.git.clone(),
        gh: config.binaries.gh.clone(),
        data_dir: options.data_dir.clone(),
        processes: Rc::clone(&shadow_processes),
        config_dir: options.config_dir.clone(),
        threads_root: crate::paths::default_threads_root(),
        owner_home: PathBuf::from(homedir()),
        homes: super::modes::all_homes(&config, mode_configs.get(None).as_deref())
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        model: Rc::clone(&run_one_shot_fn),
        abort_model: {
            let core = Rc::clone(&core);
            let fatal = Rc::clone(&on_fatal);
            Rc::new(move |chain| {
                for (id, entry) in core.running.borrow().iter() {
                    match core.storage.session(id) {
                        Ok(Some(session)) if session.chain.as_deref() == Some(chain) => {
                            entry.signal.abort()
                        }
                        Err(error) => fatal(&error),
                        _ => {}
                    }
                }
            })
        },
        log: Rc::clone(&log),
        fatal: Rc::clone(&on_fatal),
        now: None,
        poll_ms: None,
    });
    ahead_slot.set(Rc::clone(&ahead));
    ahead.start()?;
    let event_router = super::event_router::create_router(super::event_router::RouterDeps {
        storage: Rc::clone(&storage),
        policy: config.superagent.clone(),
        agent: interlocutor.clone(),
        run: Rc::clone(&run_one_shot_fn),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
    });
    event_router.start()?;
    let decider = super::decider::create_decider(super::decider::DeciderDeps {
        storage: Rc::clone(&storage),
        agent: interlocutor,
        cwd: interlocutor_cwd,
        run_one_shot: Rc::clone(&run_one_shot_fn),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        sweep_ms: None,
        timeout_ms: None,
    });
    decider.start();
    callees.dispatch();
    let effects = create_effects(EffectsOptions {
        storage: Rc::clone(&storage),
        registry: Rc::clone(&registry),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        stop_wait_ms: None,
    });
    effects_slot.set(Rc::clone(&effects));
    effects.dispatch();
    interruptions.start();
    ladder.start();
    let balancer_timer = RefCell::new(Some(dispatcher.follow()));
    let routine_watch = config.sources.routines.as_ref().map(|_| {
        let watch = super::routines::create_routine_watch(super::routines::RoutineWatchOptions {
            storage: Rc::clone(&storage),
            routines: Rc::clone(&local_routines),
            log: Rc::clone(&log),
            on_fatal: Rc::clone(&on_fatal),
            sweep_ms: None,
            now: None,
        });
        watch.start();
        watch
    });
    let project_of: HashMap<String, Option<String>> = config
        .agents
        .iter()
        .map(|agent| (agent.name.clone(), agent.project.clone()))
        .collect();
    let tokens = create_tokens(TokensOptions {
        storage: Rc::clone(&storage),
        herdr: herdr.clone(),
        pane_state: Rc::clone(&pane_state),
        project_of: Rc::new(move |agent: &str| project_of.get(agent).cloned().flatten()),
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        sweep_ms: options.token_sweep_ms,
        now: None,
    });
    panes.start_reaping(options.reap_ms.unwrap_or(REAP_MS));
    tokens.start();
    for exchange in exchanges.iter() {
        if let Err(error) = exchange.ensure() {
            on_fatal(&error);
        }
        exchange.start();
    }
    let briefs = create_briefs(BriefDeps {
        storage: Rc::clone(&storage),
        agent: config
            .agents
            .iter()
            .find(|agent| agent.name == INTERLOCUTOR)
            .cloned(),
        cwd: {
            let projects = fleet.projects.clone();
            let data_dir = options.data_dir.clone();
            Rc::new(move |agent| session_cwd(agent, &projects.snapshot(), &data_dir))
        },
        run_one_shot: Rc::clone(&run_one_shot_fn),
        hid_idle,
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        sweep_ms: options.brief_sweep_ms,
        away_ms: options.brief_away_ms,
        now: None,
    });
    briefs.start();
    let review_loop = match (&reviewer, &config.binaries.gh) {
        (Some(reviewer), Some(gh)) => {
            let review_deps = super::reviews::ReviewDeps {
                storage: Rc::clone(&storage),
                agent: reviewer.clone(),
                gh: gh.clone(),
                git: config.binaries.git.clone(),
                repos: Vec::new(),
                data_dir: options.data_dir.clone(),
                run_observer: {
                    let core = Rc::clone(&core);
                    Rc::new(move |request, checkout| {
                        Box::pin(run_one_shot(
                            Rc::clone(&core),
                            request,
                            OneShotAccess::ReviewObserver { checkout },
                        ))
                    })
                },
                log: Rc::clone(&log),
                on_fatal: Rc::clone(&on_fatal),
                poll_ms: options.review_poll_ms,
                settle_ms: options.review_settle_ms,
                now: None,
                orgs: config.github.orgs.clone(),
                trusted_requester_ids: config.reviews.trusted_requester_ids.clone(),
            };
            let reviews =
                super::reviews::reviews_with_projects(review_deps, Some(fleet.projects.clone()));
            reviews.start()?;
            Some(reviews)
        }
        _ => None,
    };
    let linear = match &config.linear {
        Some(linear) => {
            let agent = config
                .agents
                .iter()
                .find(|agent| agent.name == linear.agent)
                .cloned();
            let intake = config
                .projects
                .iter()
                .find(|project| project.slug == linear.project)
                .cloned();
            match (agent, intake) {
                (Some(agent), Some(intake)) => {
                    let resolve_thread: super::linear::ResolveThread = {
                        let threads = Rc::clone(&threads);
                        Rc::new(move |id| {
                            let threads = Rc::clone(&threads);
                            Box::pin(async move {
                                threads
                                    .resolve(Some(&json!({ "id": id })))
                                    .await
                                    .map(|_| ())
                                    .map_err(|error| error.message().to_string())
                            })
                        })
                    };
                    let trust: super::linear::TrustFn = {
                        let reader = Arc::clone(&untrusted);
                        Rc::new(move |paths| {
                            let reader = Arc::clone(&reader);
                            Box::pin(async move {
                                super::tasks::read_harness_files(move || {
                                    reader
                                        .lock()
                                        .unwrap_or_else(|error| error.into_inner())
                                        .trust(&paths)
                                })
                                .await
                                .ok()
                                .flatten()
                            })
                        })
                    };
                    let intake_deps = super::linear::LinearDeps {
                        storage: Rc::clone(&storage),
                        config: linear.clone(),
                        agent,
                        intake,
                        projects: Vec::new(),
                        curl: config.binaries.curl().to_string(),
                        git: config.binaries.git.clone(),
                        security: config.binaries.security().to_string(),
                        run_one_shot: Rc::clone(&run_one_shot_fn),
                        start_thread: Rc::clone(&start_thread),
                        start_order: {
                            let orders = Rc::clone(&orders_slot);
                            Rc::new(move |params| {
                                let orders = orders.get();
                                Box::pin(async move {
                                    let orders = orders.ok_or("the orders are not ready")?;
                                    let started = orders.start(Some(&params)).await;
                                    let shown =
                                        started.map_err(|error| error.message().to_string())?;
                                    super::orders::started_thread(&shown)
                                })
                            })
                        },
                        resolve_thread,
                        trust,
                        log: Rc::clone(&log),
                        on_fatal: Rc::clone(&on_fatal),
                        poll_ms: None,
                        now: None,
                    };
                    let intake_loop = super::linear::linear_with_projects(
                        intake_deps,
                        Some(fleet.projects.clone()),
                    );
                    intake_loop.start()?;
                    linear_slot.set(Rc::clone(&intake_loop));
                    Some(intake_loop)
                }
                _ => None,
            }
        }
        None => None,
    };
    if let Some(prs) = &prs {
        storage.expect_source("github", now_ms());
        prs.start();
    }
    if linear.is_some() {
        storage.expect_source("linear", now_ms());
    }
    if config.sources.review_watch.is_some() {
        storage.expect_source("watcher", now_ms());
    }
    if let Some(slack) = &slack {
        slack.start();
        slack.start_reader();
    }
    if let Some(push) = &push {
        push.start();
    }
    let held: super::automations::HeldEvent = {
        let prs = prs.clone();
        Rc::new(move |event: OwnerEvent| {
            let prs = prs.clone();
            Box::pin(async move {
                match prs {
                    Some(prs) => prs.branch_held(&event).await,
                    None => Ok(None),
                }
            })
        })
    };
    let automations = super::automations::create_automations(super::automations::AutomationsDeps {
        storage: Rc::clone(&storage),
        rules: config.automations.clone(),
        act: Rc::clone(&act),
        held,
        log: Rc::clone(&log),
        on_fatal: Rc::clone(&on_fatal),
        poll_ms: None,
        now: None,
    });
    automations_slot.set(Rc::clone(&automations));
    automations.start();
    let database = options.data_dir.join("fleet.sqlite");
    prune_database(&storage, database.clone(), &*log).await;
    let prune_every = options.prune_ms.unwrap_or(PRUNE_MS);
    let prune_timer = {
        let storage = Rc::clone(&storage);
        let log = Rc::clone(&log);
        tokio::task::spawn_local(named_loop("prune", async move {
            loop {
                tokio::time::sleep(Duration::from_millis(prune_every)).await;
                prune_database(&storage, database.clone(), &*log).await;
            }
        }))
    };
    let health_timer = {
        let storage = Rc::clone(&storage);
        let log = Rc::clone(&log);
        tokio::task::spawn_local(async move {
            use tokio::time::{Instant, MissedTickBehavior, interval_at};
            let now = Instant::now();
            let probe_every = Duration::from_secs(1);
            let flush_every = Duration::from_millis(crate::health::FLUSH_MS);
            let mut probe = interval_at(now + probe_every, probe_every);
            let mut flush = interval_at(now + flush_every, flush_every);
            probe.set_missed_tick_behavior(MissedTickBehavior::Skip);
            flush.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    due = probe.tick() => {
                        let delay = due.elapsed();
                        let slowest = take_slowest_poll();
                        health.loop_delay(delay);
                        if let Some(line) = stall_line(delay, slowest) {
                            log(&line);
                        }
                    }
                    _ = flush.tick() => {
                        crate::harness::transcripts::discussion::close_idle();
                        if let Err(error) = storage.flush_health() {
                            log(&format!(
                                "health: {error}; pending observations retained for retry"
                            ));
                        }
                    }
                }
            }
        })
    };
    threads.begin();
    if storage.paused()? {
        let panes = Rc::clone(&panes);
        threads.interrupted(async move { panes.interrupt().await });
    }

    let tracking_timer = slack.clone().filter(|s| s.follows_reviews()).map(|s| {
        let log = log.clone();
        tokio::task::spawn_local(named_loop("outgoing_reviews", async move {
            loop {
                if let Err(e) = proofs.follow_reviews(&s).await {
                    log(&format!("outgoing reviews: {}", e.message()));
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        }))
    });
    let routine_timer = poller.map(|mut reader| {
        tokio::task::spawn_local(named_loop("routine_read", async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                reader.refresh().await;
            }
        }))
    });
    let watcher_dir = config.sources.review_watch.clone();
    let watch_orgs = config.github.orgs.clone();
    let review_watch_timer = watcher_dir.is_some().then(|| {
        let storage = Rc::clone(&storage);
        let log = Rc::clone(&log);
        tokio::task::spawn_local(named_loop("review_watch", async move {
            loop {
                let dir = watcher_dir.clone();
                let orgs = watch_orgs.clone();
                let at = now_ms();
                let observed = tokio::task::spawn_blocking(move || {
                    read_watchers_in_orgs(dir.as_deref(), at, &orgs)
                })
                .await;
                match observed {
                    Ok(observed) => {
                        if observed.as_ref().is_some_and(ReviewWatch::is_readable) {
                            storage.note_read("watcher", at);
                        }
                        review_watch.replace(observed);
                    }
                    Err(error) => log(&format!("review watcher read: {error}")),
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }))
    });

    Ok(Daemon {
        socket_path,
        run,
        core,
        panes,
        herdr,
        asks,
        socket,
        ticks,
        callees,
        effects,
        interruptions,
        ladder,
        balancer_timer,
        dispatcher,
        routine_watch,
        tokens,
        exchanges,
        briefs,
        review_loop,
        linear,
        prs,
        automations,
        slack,
        push,
        decider,
        event_router,
        ahead,
        threads,
        jobs,
        prune_timer: RefCell::new(Some(prune_timer)),
        health_timer: RefCell::new(Some(health_timer)),
        tracking_timer: RefCell::new(tracking_timer),
        review_watch_timer: RefCell::new(review_watch_timer),
        routine_timer: RefCell::new(routine_timer),
        stopped: Cell::new(false),
        log,
        stop_deadline: options
            .stop_deadline_ms
            .map_or(super::shutdown::STOP_DEADLINE, Duration::from_millis),
    })
}

impl Daemon {
    pub async fn run_one_shot(&self, request: OneShotRequest) -> CallResult<DaemonOneShotResult> {
        run_one_shot(Rc::clone(&self.core), request, OneShotAccess::Configured).await
    }

    pub async fn start_pane_session(&self, request: PaneRequest) -> CallResult<PaneStartResult> {
        self.core.check_agent(request.agent.as_deref())?;
        self.panes.start(request).await
    }

    pub async fn prompt_pane_session(
        &self,
        id: &str,
        text: &str,
        timeout_ms: i64,
        wait: bool,
    ) -> CallResult<PanePromptResult> {
        self.panes.prompt(id, text, timeout_ms, wait).await
    }

    pub async fn read_pane_session(
        &self,
        id: &str,
        source: &str,
        lines: i64,
    ) -> CallResult<String> {
        self.panes.read(id, source, lines, false).await
    }

    pub async fn pane_session_state(&self, id: &str) -> CallResult<PaneStatus> {
        self.panes.state(id).await
    }

    pub async fn pane_context_size(&self, id: &str) -> CallResult<Option<ContextSize>> {
        let session = self.core.storage.session(id)?;
        let Some((session, cwd)) = session
            .filter(|session| session.pane_id.is_some())
            .and_then(|session| session.cwd.clone().map(|cwd| (session, cwd)))
        else {
            return Err(CallError::range(format!("unknown pane session {id}")));
        };
        let since = parse_ms(&session.started_at).map_or(f64::NAN, |ms| ms as f64);
        let homes = self.core.homes.clone();
        super::tasks::read_harness_files(move || {
            read_context_size(&session.harness, &cwd, since, &homes, None)
        })
        .await
    }

    pub async fn end_pane_session(&self, id: &str) -> CallResult<&'static str> {
        self.panes.end(id).await
    }

    pub async fn stop(&self) -> Result<(), StorageError> {
        if self.stopped.replace(true) {
            return Ok(());
        }
        self.core.stopping.set(true);
        let trace = super::shutdown::StopTrace::new(self.stop_deadline, Rc::clone(&self.log));
        let timers = [
            self.health_timer.borrow_mut().take(),
            self.tracking_timer.borrow_mut().take(),
            self.review_watch_timer.borrow_mut().take(),
            self.routine_timer.borrow_mut().take(),
            self.prune_timer.borrow_mut().take(),
            self.balancer_timer.borrow_mut().take(),
        ];
        let timers: Vec<_> = timers.into_iter().flatten().collect();
        for timer in &timers {
            timer.abort();
        }
        trace
            .step("timers", async {
                for timer in timers {
                    let _ = timer.await;
                }
            })
            .await;
        let steps = [
            trace.begin(
                "ticks",
                Some(Rc::clone(&self.ticks)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "callees",
                Some(Rc::clone(&self.callees)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "effects",
                Some(Rc::clone(&self.effects)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "interruptions",
                Some(Rc::clone(&self.interruptions)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "ladder",
                Some(Rc::clone(&self.ladder)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "routine watch",
                self.routine_watch
                    .clone()
                    .map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "tokens",
                Some(Rc::clone(&self.tokens)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "exchanges",
                Some(Rc::clone(&self.exchanges)).map(|exchanges| async move {
                    for exchange in exchanges.iter() {
                        exchange.stop().await;
                    }
                }),
            ),
            trace.begin(
                "briefs",
                Some(Rc::clone(&self.briefs)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "reviews",
                self.review_loop
                    .clone()
                    .map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "linear",
                self.linear
                    .clone()
                    .map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "prs",
                self.prs
                    .clone()
                    .map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "slack",
                self.slack
                    .clone()
                    .map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "push",
                self.push
                    .clone()
                    .map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "automations",
                Some(Rc::clone(&self.automations)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "event router",
                Some(Rc::clone(&self.event_router)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "ahead",
                Some(Rc::clone(&self.ahead)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "decider",
                Some(Rc::clone(&self.decider)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "threads",
                Some(Rc::clone(&self.threads)).map(|part| async move { part.stop().await }),
            ),
            trace.begin(
                "jobs",
                Some(Rc::clone(&self.jobs)).map(|part| async move { part.stop().await }),
            ),
        ];
        let entries: Vec<Rc<Running>> = self
            .core
            .running
            .borrow()
            .iter()
            .map(|(_, entry)| Rc::clone(entry))
            .collect();
        for entry in &entries {
            if entry.reason.get().is_none() {
                entry.reason.set(Some("daemon-stopped"));
            }
            entry.signal.abort();
        }
        self.asks.release();
        let socket = self.socket.clone();
        let socket_stopped = trace.spawn("socket", async move { socket.stop().await });
        trace.step("socket", socket_stopped.wait()).await;
        trace
            .step("machine links", self.dispatcher.links.stop())
            .await;
        trace
            .step("running runs", async {
                for entry in &entries {
                    entry.done.wait().await;
                }
            })
            .await;
        for (name, stopped) in steps {
            if let Some(stopped) = stopped {
                trace.step(name, stopped.wait()).await;
            }
        }
        let panes = Rc::clone(&self.panes);
        let panes_stopped = trace.spawn("panes", async move { panes.stop().await });
        trace.step("panes", panes_stopped.wait()).await;
        let herdr = Rc::clone(&self.herdr);
        let runtime_stopped = trace.spawn("runtime", async move { herdr.shutdown().await });
        trace.step("runtime", runtime_stopped.wait()).await;
        trace.finish();
        let ended = self.core.storage.end_run(self.run.id, RunEnd::Clean);
        let closed = self.core.storage.close();
        ended.and(closed)
    }
}

pub(crate) fn exchange_agent_profile(
    agent: &crate::config::schema::AgentSpec,
    profiles: &std::collections::BTreeMap<String, HarnessProfile>,
    cwd: &Path,
) -> (HarnessProfile, Option<String>) {
    let named_profile = &agent.pane_profile;
    let profile = match named_profile {
        Some(name) => crate::harness::kinds::with_allow(profiles[name].clone(), &agent.allow),
        None => agent.harness.clone(),
    };
    let profile = if agent.name == INTERLOCUTOR {
        crate::harness::kinds::chief_pane_profile(
            profile,
            &super::exchange::resume_note_path(&cwd.to_string_lossy()),
        )
    } else {
        profile
    };
    (profile, named_profile.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_storage;

    #[test]
    fn the_cli_of_a_daemon_has_its_place_even_while_it_is_gone() {
        let root = tempfile::tempdir().expect("folder");
        let dir = root.path().join("bin");
        std::fs::create_dir(&dir).expect("bin");
        assert_eq!(cli_near(&dir), dir.join("fleet"), "it can be put back");
        let above = root.path().join("fleet");
        std::fs::write(&above, "").expect("a build of the tests");
        assert_eq!(cli_near(&dir), above);
        std::fs::write(dir.join("fleet"), "").expect("installed");
        assert_eq!(cli_near(&dir), dir.join("fleet"));
    }

    #[test]
    fn exchange_uses_the_pane_profile_for_argv_and_rotation() {
        use super::super::panes::pane_args;
        use crate::config::schema::AgentSpec;
        use crate::harness::kinds::{chief_pane_profile, effective_context_limit};

        let hosted = HarnessProfile {
            kind: HarnessKind::Claude,
            model: Some("hosted-sonnet".into()),
            args: None,
            context_limit: None,
        };
        let local = HarnessProfile {
            kind: HarnessKind::Pi,
            model: Some("local-host/small-model".into()),
            args: None,
            context_limit: Some(40_000),
        };
        let profiles = std::collections::BTreeMap::from([("chief-inkling".into(), local)]);
        let mut agent = AgentSpec {
            name: INTERLOCUTOR.into(),
            role: "chief".into(),
            harness: hosted.clone(),
            harness_profile: None,
            pane_profile: Some("chief-inkling".into()),
            project: None,
            triggers: Vec::new(),
            tools: Vec::new(),
            autonomy: Vec::new(),
            can_ask: Vec::new(),
            slack: false,
            allow: vec!["Bash(fleet:*)".into()],
            specialist: None,
        };
        let cwd = Path::new("/tmp/exchange");
        let (pane, name) = exchange_agent_profile(&agent, &profiles, cwd);
        assert_eq!(name.as_deref(), Some("chief-inkling"));
        let guarded = with_pi_guard(pane.clone(), "/tmp/fleet-guard.ts");
        let argv = pane_args(&guarded, "chief");
        assert_eq!(pane.kind, HarnessKind::Pi);
        assert!(
            argv.windows(2)
                .any(|pair| pair == ["--model", "local-host/small-model"])
        );
        assert!(argv.iter().any(|arg| arg.contains("Bash(fleet:*)")));
        assert!(
            argv.windows(2)
                .any(|pair| pair == ["-e", "/tmp/fleet-guard.ts"])
        );
        assert_eq!(effective_context_limit(&pane), 40_000);
        assert_eq!(agent.harness, hosted);
        assert_eq!(effective_context_limit(&agent.harness), 150_000);

        agent.pane_profile = None;
        let legacy = chief_pane_profile(
            hosted,
            &super::super::exchange::resume_note_path("/tmp/exchange"),
        );
        assert_eq!(
            pane_args(&exchange_agent_profile(&agent, &profiles, cwd).0, "chief"),
            pane_args(&legacy, "chief")
        );
    }

    #[test]
    fn native_review_observer_has_no_configured_socket_authority() {
        let session = Caller::Session {
            session_id: "s1".into(),
        };
        let classify = |access| {
            let running = Rc::new(Running {
                access,
                tracker: RefCell::new(None),
                signal: Rc::new(AbortSignal::default()),
                reason: Cell::new(None),
                done: Done::new(),
            });
            socket_authority(session.clone(), &[("s1".into(), running)])
        };
        assert_eq!(classify(OneShotAccess::Configured), session);
        assert_eq!(
            classify(OneShotAccess::ReviewObserver { checkout: true }),
            Caller::Unknown {
                reason: "native review observer".into()
            }
        );
    }

    #[test]
    fn an_inspection_one_shot_adds_no_guard_to_a_pi_profile() {
        let profile = HarnessProfile {
            kind: HarnessKind::Pi,
            model: None,
            args: Some(vec!["--no-tools".into()]),
            context_limit: None,
        };
        let configured = one_shot_profile(profile.clone(), &OneShotAccess::Configured, "/g");
        assert_eq!(
            configured.args.expect("args"),
            ["-e".to_string(), "/g".to_string(), "--no-tools".to_string()]
        );
        for access in [
            OneShotAccess::Inspection,
            OneShotAccess::ReviewObserver { checkout: true },
        ] {
            assert_eq!(one_shot_profile(profile.clone(), &access, "/g"), profile);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn context_cancellation_drops_all_admitted_observations() {
        tokio::task::LocalSet::new()
            .run_until(async {
                for yield_before_cancel in [false, true] {
                    let dir = tempfile::tempdir().unwrap();
                    let path = dir.path().join("health.sqlite");
                    let storage = open_storage(&path).unwrap();
                    let health = crate::health::Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
                    storage.set_health_recorder(health.clone()).unwrap();
                    let active = Rc::new(Cell::new(0));
                    struct Observation(Rc<Cell<usize>>);
                    impl Drop for Observation {
                        fn drop(&mut self) {
                            self.0.set(self.0.get() - 1);
                        }
                    }
                    let running = Rc::clone(&active);
                    let pane_state: PaneStateFn = Rc::new(move |_| {
                        running.set(running.get() + 1);
                        let observation = Observation(Rc::clone(&running));
                        let span = health.host("terminal.get");
                        Box::pin(async move {
                            let _held = (observation, span);
                            std::future::pending().await
                        })
                    });
                    let rows = vec![json!({"session":"a"}), json!({"session":"b"})];
                    let mut request = Box::pin(context_pane_states(&rows, &pane_state));
                    std::future::poll_fn(|cx| {
                        assert!(request.as_mut().poll(cx).is_pending());
                        std::task::Poll::Ready(())
                    })
                    .await;
                    if yield_before_cancel {
                        tokio::task::yield_now().await;
                    }
                    drop(request);
                    tokio::task::yield_now().await;
                    assert_eq!(active.get(), 0, "readers outlived the cancelled context");
                    storage.close().unwrap();
                    let reopened = Storage::open(&path).unwrap();
                    let metrics = reopened.metrics(&iso_string(0), &iso_string(1)).unwrap().0;
                    assert_eq!(metrics["health"]["host"]["terminal.get"]["calls"], 2);
                    assert_eq!(metrics["health"]["host"]["terminal.get"]["cancelled"], 2);
                    reopened.close().unwrap();
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn context_reads_keep_parallelism_order_and_missing_sessions() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let started = Rc::new(Cell::new(0));
                let gate = Rc::new(tokio::sync::Notify::new());
                let calls = Rc::clone(&started);
                let pane_state: PaneStateFn = Rc::new(move |id| {
                    calls.set(calls.get() + 1);
                    let (calls, gate) = (Rc::clone(&calls), Rc::clone(&gate));
                    let status = if id == "b" {
                        crate::runtime::AgentStatus::Idle
                    } else {
                        crate::runtime::AgentStatus::Working
                    };
                    if calls.get() == 2 {
                        gate.notify_waiters();
                    }
                    Box::pin(async move {
                        if calls.get() < 2 {
                            gate.notified().await;
                        }
                        Ok(PaneStatus::Agent(status))
                    })
                });
                let rows = vec![json!({"session":"b"}), json!({}), json!({"session":"a"})];
                let states = tokio::time::timeout(
                    Duration::from_secs(5),
                    context_pane_states(&rows, &pane_state),
                )
                .await
                .expect("context reads must run concurrently")
                .unwrap();
                assert_eq!(states, vec![json!("idle"), Value::Null, json!("working")]);
                assert_eq!(started.get(), 2);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_chief_exchange_names_its_tab_coordinator() {
        use crate::config::schema::AgentSpec;
        use crate::daemon::exchange::{ExchangePanes, INTERLOCUTOR};
        use crate::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult};
        use crate::runtime::{
            AgentInfo, AgentStart, AgentStatus, Capabilities, Identity, MetadataReport, PaneEntry,
            PaneObservation, PaneProcesses, PromptOptions, ReadOptions, RuntimeError, Sound,
            WorkspaceCreated, WorkspaceEntry,
        };
        use crate::storage::db::PaneFields;

        struct StubRuntime {
            renamed: RefCell<Vec<(String, String)>>,
        }

        impl PaneRuntime for StubRuntime {
            fn name(&self) -> &'static str {
                "stub"
            }
            fn capabilities(&self) -> Capabilities {
                Capabilities {
                    focus: false,
                    notify: false,
                    metadata: false,
                    identity: Identity::Reported,
                }
            }
            fn shutdown(&self) -> LocalFuture<'_, ()> {
                Box::pin(async {})
            }
            fn observe_panes(
                &self,
            ) -> LocalFuture<'_, Result<Option<Vec<PaneObservation>>, RuntimeError>> {
                Box::pin(async { Ok(None) })
            }
            fn metadata_generation(&self) -> Option<u64> {
                None
            }
            fn observation_generation(&self) -> u64 {
                0
            }
            fn invalidate_observations(&self) {}
            fn untested_version(&self, _version: &str) -> Option<String> {
                None
            }
            fn version(&self) -> LocalFuture<'_, Result<String, RuntimeError>> {
                Box::pin(async { Ok("0.0.0".to_string()) })
            }
            fn server_running(&self) -> LocalFuture<'_, Result<bool, RuntimeError>> {
                Box::pin(async { Ok(true) })
            }
            fn workspace_create<'a>(
                &'a self,
                _cwd: &'a str,
                _label: &'a str,
                _env: &'a [(String, String)],
            ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "workspace_create")) })
            }
            fn tab_create<'a>(
                &'a self,
                _workspace_id: &'a str,
                _cwd: &'a str,
                _label: &'a str,
                _env: &'a [(String, String)],
            ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "tab_create")) })
            }
            fn workspace_close<'a>(
                &'a self,
                _workspace_id: &'a str,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn workspace_list(&self) -> LocalFuture<'_, Result<Vec<WorkspaceEntry>, RuntimeError>> {
                Box::pin(async { Ok(Vec::new()) })
            }
            fn pane_list<'a>(
                &'a self,
                _workspace_id: &'a str,
            ) -> LocalFuture<'a, Result<Vec<PaneEntry>, RuntimeError>> {
                Box::pin(async {
                    Ok(vec![PaneEntry {
                        pane_id: "p1".to_string(),
                        tab_id: "t1".to_string(),
                        agent: None,
                    }])
                })
            }
            fn pane_close<'a>(
                &'a self,
                _pane_id: &'a str,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn tab_close<'a>(
                &'a self,
                _tab_id: &'a str,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn tab_rename<'a>(
                &'a self,
                tab_id: &'a str,
                label: &'a str,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                self.renamed
                    .borrow_mut()
                    .push((tab_id.to_string(), label.to_string()));
                Box::pin(async { Ok(()) })
            }
            fn pane_run<'a>(
                &'a self,
                _pane_id: &'a str,
                _line: &'a str,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn agent_start<'a>(
                &'a self,
                _start: AgentStart<'a>,
            ) -> LocalFuture<'a, Result<AgentInfo, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "agent_start")) })
            }
            fn agent_get<'a>(
                &'a self,
                _target: &'a str,
            ) -> LocalFuture<'a, Result<Option<AgentInfo>, RuntimeError>> {
                Box::pin(async { Ok(None) })
            }
            fn agent_prompt<'a>(
                &'a self,
                _target: &'a str,
                _prompt: &'a str,
                _options: PromptOptions,
            ) -> LocalFuture<'a, Result<AgentStatus, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "agent_prompt")) })
            }
            fn agent_read<'a>(
                &'a self,
                _target: &'a str,
                _options: ReadOptions,
            ) -> LocalFuture<'a, Result<String, RuntimeError>> {
                Box::pin(async { Ok(String::new()) })
            }
            fn agent_send_keys<'a>(
                &'a self,
                _target: &'a str,
                _keys: &'a [String],
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Ok(()) })
            }
            fn pane_process_info<'a>(
                &'a self,
                _pane_id: &'a str,
            ) -> LocalFuture<'a, Result<PaneProcesses, RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "pane_process_info")) })
            }
            fn notification_show<'a>(
                &'a self,
                _title: &'a str,
                _body: &'a str,
                _sound: Sound,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "notify")) })
            }
            fn notification_show_with_heading<'a>(
                &'a self,
                _title: &'a str,
                _body: &'a str,
                _sound: Sound,
                _heading: Option<(&'a str, &'a str)>,
                _link: Option<&'a str>,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "notify")) })
            }
            fn agent_focus<'a>(
                &'a self,
                _target: &'a str,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "focus")) })
            }
            fn pane_report_metadata<'a>(
                &'a self,
                _pane_id: &'a str,
                _report: MetadataReport<'a>,
            ) -> LocalFuture<'a, Result<(), RuntimeError>> {
                Box::pin(async { Err(RuntimeError::unsupported("stub", "metadata")) })
            }
        }

        struct StubPanes {
            storage: Rc<Storage>,
            run_id: i64,
        }

        impl ExchangePanes for StubPanes {
            fn start(
                &self,
                request: PaneRequest,
            ) -> LocalFuture<'static, CallResult<PaneStartResult>> {
                let storage = Rc::clone(&self.storage);
                let run_id = self.run_id;
                Box::pin(async move {
                    let id = "ex-session".to_string();
                    storage.begin_session(
                        &id,
                        run_id,
                        "claude",
                        Some(&PaneFields {
                            agent_name: request.name,
                            cwd: request.cwd,
                            thread: request.thread,
                        }),
                        request.agent.as_deref(),
                        None,
                        None,
                    )?;
                    storage.set_session_pane(&id, "w1", "p1", "stub")?;
                    Ok(PaneStartResult::Started { session_id: id })
                })
            }
            fn prompt(
                &self,
                _id: String,
                _prompt: String,
                _timeout_ms: i64,
                _wait: Option<bool>,
            ) -> LocalFuture<'static, CallResult<PanePromptResult>> {
                Box::pin(async {
                    Ok(PanePromptResult::Settled {
                        status: AgentStatus::Idle,
                    })
                })
            }
            fn read(
                &self,
                _id: String,
                _source: &'static str,
                _lines: i64,
                _ansi: bool,
            ) -> LocalFuture<'static, CallResult<String>> {
                Box::pin(async { Ok(String::new()) })
            }
            fn state(&self, _id: String) -> LocalFuture<'static, CallResult<PaneStatus>> {
                Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) })
            }
            fn end(&self, _id: String) -> LocalFuture<'static, CallResult<&'static str>> {
                Box::pin(async { Ok("ok") })
            }
        }

        tokio::task::LocalSet::new()
            .run_until(async {
                let dir = tempfile::tempdir().unwrap();
                let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
                let (run, _) = storage.begin_run(1).unwrap();

                let runtime = Rc::new(StubRuntime {
                    renamed: RefCell::new(Vec::new()),
                });
                let name_tab = exchange_name_tab(
                    Rc::clone(&storage),
                    Rc::clone(&runtime) as Rc<dyn PaneRuntime>,
                );
                let exchange = create_exchange(ExchangeDeps {
                    named_profile: None,
                    profile_dir: dir.path().into(),
                    settings_hash: None,
                    agent: Some(AgentSpec {
                        harness_profile: None,
                        pane_profile: None,
                        specialist: None,
                        name: INTERLOCUTOR.to_string(),
                        role: "chief".to_string(),
                        harness: HarnessProfile {
                            kind: HarnessKind::Claude,
                            model: Some("m1".to_string()),
                            args: Some(Vec::new()),
                            context_limit: None,
                        },
                        project: None,
                        tools: Vec::new(),
                        autonomy: Vec::new(),
                        can_ask: Vec::new(),
                        triggers: Vec::new(),
                        slack: false,
                        allow: Vec::new(),
                    }),
                    cwd: dir.path().to_string_lossy().into_owned(),
                    storage: Rc::clone(&storage),
                    panes: Rc::new(StubPanes {
                        storage: Rc::clone(&storage),
                        run_id: run.id,
                    }),
                    context: Rc::new(|_| Ok(json!({}))),
                    context_size: Rc::new(|_, _, _, _| Box::pin(async { Ok(None) })),
                    log: Rc::new(|_| {}),
                    on_fatal: Rc::new(|error| panic!("{error}")),
                    name_tab: Some(name_tab),
                    sweep_ms: None,
                    cold_ms: None,
                    now: None,
                    moves: None,
                });
                exchange.sweep().await;
                exchange.stop().await;
                assert!(storage.session("ex-session").unwrap().is_some());
                assert_eq!(
                    *runtime.renamed.borrow(),
                    vec![("t1".to_string(), EXCHANGE_TAB.to_string())]
                );
            })
            .await;
    }

    fn timeline_storage(events: usize) -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().expect("dir");
        let storage = open_storage(dir.path().join("fleet.sqlite")).expect("open");
        let raw = rusqlite::Connection::open(dir.path().join("fleet.sqlite")).expect("raw");
        for n in 0..events {
            raw.execute(
                "INSERT INTO journal (at, kind, thread, subject, text) VALUES ('t', 'wake', NULL, ?, 'x')",
                [n.to_string()],
            )
            .expect("insert");
        }
        (dir, storage)
    }

    #[test]
    fn timeline_resets_a_cursor_of_another_database_or_past_the_newest_seq() {
        let (_dir, storage) = timeline_storage(3);
        let first = timeline(&storage, None).expect("first");
        let epoch = first["epoch"].as_str().expect("epoch").to_string();
        assert_eq!(first["events"].as_array().map(Vec::len), Some(3));
        assert_eq!(first["reset"], json!(false));
        let ask = |params: Value| timeline(&storage, Some(&params)).expect("answer");
        let resume = ask(json!({"epoch": epoch, "after": 3}));
        assert_eq!(
            (&resume["events"], &resume["next"], &resume["reset"]),
            (&json!([]), &json!(3), &json!(false))
        );
        for after in [1, 3, 99] {
            let foreign = ask(json!({"epoch": "other", "after": after}));
            assert_eq!(foreign["reset"], json!(true), "after {after}");
            assert_eq!(foreign["events"].as_array().map(Vec::len), Some(3));
            assert_eq!(foreign["epoch"], json!(epoch));
        }
        let above = ask(json!({"epoch": epoch, "after": 99}));
        assert_eq!(above["reset"], json!(true));
        assert_eq!(above["events"].as_array().map(Vec::len), Some(3));
        assert_eq!(ask(json!({"epoch": "other"}))["reset"], json!(true));
        assert_eq!(ask(json!({"epoch": epoch}))["reset"], json!(false));
        let (_empty_dir, empty) = timeline_storage(0);
        let reset = timeline(&empty, Some(&json!({"epoch": "other", "after": 0}))).expect("empty");
        assert_eq!(
            (&reset["reset"], &reset["next"]),
            (&json!(true), &Value::Null)
        );
    }

    #[test]
    fn timeline_keeps_the_cursor_once_every_event_is_pruned() {
        let (dir, storage) = timeline_storage(3);
        let epoch = storage.journal_epoch().expect("epoch");
        let raw = rusqlite::Connection::open(dir.path().join("fleet.sqlite")).expect("raw");
        raw.execute("DELETE FROM journal", []).expect("prune");
        let page = timeline(&storage, Some(&json!({"epoch": epoch, "after": 3}))).expect("page");
        assert_eq!(
            (&page["events"], &page["next"], &page["reset"]),
            (&json!([]), &json!(3), &json!(false))
        );
    }

    #[test]
    fn timeline_keeps_one_thread_or_a_recent_window_and_names_the_thread() {
        let (dir, storage) = timeline_storage(0);
        let raw = rusqlite::Connection::open(dir.path().join("fleet.sqlite")).expect("raw");
        for (at, thread) in [
            ("2020-01-01T00:00:00.000Z".to_string(), "old"),
            (iso_string(now_ms()), "new"),
        ] {
            raw.execute(
                "INSERT INTO journal (at, kind, thread, subject, text) VALUES (?, 'wake', ?, 'k', 'x')",
                [at.as_str(), thread],
            )
            .expect("insert");
        }
        let threads = |params: Value| -> Vec<Value> {
            timeline(&storage, Some(&params)).expect("page")["events"]
                .as_array()
                .expect("events")
                .iter()
                .map(|event| event["thread"].clone())
                .collect()
        };
        assert_eq!(threads(json!({"since": "1h"})), vec![json!("new")]);
        assert_eq!(threads(json!({"thread": "old"})), vec![json!("old")]);
        assert!(threads(json!({"project": "p"})).is_empty());
        let event = &timeline(&storage, None).expect("all")["events"][0];
        assert_eq!(
            (&event["slug"], &event["project"]),
            (&Value::Null, &Value::Null)
        );
    }

    #[test]
    fn timeline_refuses_unknown_keys_and_out_of_range_values() {
        let (_dir, storage) = timeline_storage(1);
        for bad in [
            json!({"after": 1}),
            json!({"epoch": "e", "after": -1}),
            json!({"epoch": "e", "after": "1"}),
            json!({"limit": 0}),
            json!({"limit": 501}),
            json!({"limit": 1.5}),
            json!({"epoch": 1}),
            json!({"since": "1h", "x": 1}),
            json!({"since": "0h"}),
            json!({"since": "1w"}),
            json!({"since": 3600}),
            json!({"thread": ""}),
            json!({"project": ""}),
            json!({"thread": 1}),
        ] {
            assert!(timeline(&storage, Some(&bad)).is_err(), "{bad}");
        }
        assert_eq!(
            timeline(&storage, Some(&json!({"limit": 1}))).expect("one")["events"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
    }
}

async fn prune_database(storage: &Storage, path: std::path::PathBuf, log: &dyn Fn(&str)) {
    let token = std::sync::Arc::new(());
    if let Err(e) = storage.prune_wait(Some(std::sync::Arc::downgrade(&token))) {
        log(&e.to_string());
        return;
    }
    let result = tokio::task::spawn_blocking(move || {
        let _active = token;
        Storage::open_board_maintenance(&path)?.prune(&iso_string(now_ms() - PRUNE_AGE_MS))
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r.map_err(|e| e.to_string()));
    if let Err(e) = storage.prune_wait(None) {
        log(&e.to_string());
    }
    match result {
        Ok(counts) => {
            let counts: Vec<_> = to_json(&counts)
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, count)| count.as_i64().unwrap_or(0) > 0)
                .map(|(table, count)| format!("{table} {count}"))
                .collect();
            if !counts.is_empty() {
                log(&format!("storage: pruned {}", counts.join(", ")));
            }
        }
        Err(error) => log(&format!(
            "storage: prune failed, retry next period: {error}"
        )),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn prune_worker_uses_full_and_rolls_back_before_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.sqlite");
    let store = crate::database::open_storage(&path).unwrap();
    let settings = Storage::open_board_maintenance(&path)
        .unwrap()
        .settings()
        .unwrap();
    assert_eq!(settings.synchronous, 2);
    assert!(settings.foreign_keys);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("INSERT INTO journal(at,kind,subject,text) VALUES ('2000','test','s','t');
      CREATE TRIGGER rollback_prune AFTER DELETE ON journal BEGIN SELECT RAISE(ABORT,'blocked'); END;").unwrap();
    let log = RefCell::new(Vec::new());
    prune_database(&store, path.clone(), &|line| {
        log.borrow_mut().push(line.to_owned())
    })
    .await;
    assert!(log.borrow()[0].contains("blocked"));
    let count = || {
        raw.query_row("SELECT count(*) FROM journal WHERE kind='test'", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(count(), 1);
    raw.execute_batch("DROP TRIGGER rollback_prune").unwrap();
    prune_database(&store, path, &|_| {}).await;
    assert_eq!(count(), 0);
    assert_eq!(store.settings().unwrap().synchronous, 2);
}

#[test]
fn prune_worker_allows_ladder_to_reserve_its_write_before_reading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.sqlite");
    let store = crate::database::open_storage(&path).unwrap();
    let raw = rusqlite::Connection::open(path).unwrap();
    use crate::storage::db::{NewQuestion, QuestionFrom};
    store
        .ask_question(
            &NewQuestion {
                id: "q".into(),
                from: QuestionFrom::Agent("a".into()),
                project: None,
                chain: "c".into(),
                digest: "d".into(),
                session_id: None,
                text: "question".into(),
                options: vec![],
                created_at: "2000".into(),
            },
            false,
            true,
        )
        .unwrap();
    store.escalate_question("q", "help", None, "2000").unwrap();
    raw.execute_batch("BEGIN IMMEDIATE").unwrap();
    let token = std::sync::Arc::new(());
    store
        .prune_wait(Some(std::sync::Arc::downgrade(&token)))
        .unwrap();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2100));
        drop(token);
        // Model a maintenance writer acquiring the lock immediately afterward.
        std::thread::sleep(std::time::Duration::from_millis(100));
        raw.execute_batch("COMMIT").unwrap();
    });
    assert_eq!(store.remind_plan_questions("2001", "2002").unwrap(), ["q"]);
    writer.join().unwrap();
    store.prune_wait(None).unwrap();
}
