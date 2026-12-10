//! Wiring of every loop, the methods table and the daemon handle.
//!
//! Differences from the TS, all forced by the runtime:
//! - the daemon runs on a `current_thread` runtime inside a `LocalSet`;
//! - `onFatal` receives the [`StorageError`] (the only fatal error);
//! - the `peerPid` self-check reads the peer of its own client end, which is
//!   the same lookup the accepted end would give;
//! - the `fleet` wrapper execs the sibling `fleet` binary (`cli` seam).
//!
//! Steps 5 to 7 (exchange, threads, reviews) are marked `// step N: ...`.

use super::asks::{
    AsksOptions, create_asks, optional_text, record, text, thread_activity, to_json,
};
use super::board::{BoardDeps, BoardWorker, board_item, board_snapshot, read_pane_state};
use super::brief::{BriefDeps, HidIdle, create_briefs};
use super::callees::{CalleesOptions, create_callees};
use super::config_files::{ConfigFilesOptions, create_config_files};
use super::effects::{EffectsOptions, create_effects};
use super::exchange::{
    ContextSizeFn, ExchangeDeps, INTERLOCUTOR, TurnFn, actor, create_exchange, owner_or_exchange,
};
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
    Access, CallContext, CallError, CallResult, Connection, LocalFuture, Method, Methods,
    SocketServer, SocketServerOptions, create_socket_server, scan_preparer,
};
use super::tasks::{Done, Slot};
use super::threads::cost::Cost;
use super::ticks::{TicksOptions, create_ticks, session_cwd};
use super::tokens::{TokensOptions, create_tokens};
use crate::board::model::Snapshot;
use crate::config::checks::check_start_in;
use crate::config::schema::{
    FleetConfig, FleetSpec, HARNESS_KINDS, HarnessKind, HarnessProfile, ProjectSpec,
};
use crate::errno;
use crate::harness::kinds::{review_observer, with_pi_guard};
use crate::harness::run::{
    AbortSignal, OneShotOptions, OneShotOutcome, OneShotResult, ProcessScanner, Tracker,
    run_one_shot as run_harness,
};
use crate::harness::transcripts::{
    Budget, ContextSize, Homes, homedir, read_context_size, read_turn, resolve_homes,
};
use crate::harness::trust::create_trust_reader;
use crate::host::alive::alive;
use crate::host::idle::{IDLE_TIMEOUT_MS, create_idle_reader, local_idle};
use crate::ids::uuid_v4;
use crate::paths::LABEL;
use crate::peer::caller::{Caller, classify_caller};
use crate::peer::native::{Native, ProcessTable, load_native};
use crate::runtime::{PaneRuntime, RuntimeOptions};
use crate::sources::review_watch::{ReviewWatch, read_watchers};
use crate::sources::routines::{Reading, Routines, kernel_birth, launch_agents_dir, read_routines};
use crate::storage::db::{
    EventKind, JournalFilter, OwnerEvent, ProposalRecord, REVIEW_STATES, ReviewRecord, RunEnd,
    RunRecord, SessionEnd, SessionKind, SessionLabel, SessionOutcome, SessionTokens, Storage,
    StorageError,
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
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

const MAX_SOCKET_PATH_BYTES: usize = 103;
const PROBE_TIMEOUT_MS: u64 = 1000;
/// Longest wait for the fresh process scan a caller's identity needs. It sits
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
pub type NativeNotifier = fn(&Path) -> std::io::Result<Option<PathBuf>>;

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

struct Running {
    access: OneShotAccess,
    tracker: RefCell<Option<Rc<Tracker>>>,
    signal: Rc<AbortSignal>,
    reason: Cell<Option<&'static str>>,
    done: Done,
}

struct Core {
    storage: Rc<Storage>,
    config: FleetConfig,
    run_id: i64,
    /// In start order, like the TS `Map`: the caller classifier takes the first match.
    running: RefCell<Vec<(String, Rc<Running>)>>,
    scanner: Rc<ProcessScanner>,
    stopping: Cell<bool>,
    homes_env: Vec<(String, String)>,
    homes: Homes,
    bin_dir: PathBuf,
    socket_path: PathBuf,
    base_env: Vec<(String, String)>,
}

impl Core {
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

async fn run_one_shot(
    core: Rc<Core>,
    request: OneShotRequest,
    access: OneShotAccess,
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
            Ok(pid) if pid as u32 == std::process::id() => return None,
            Ok(pid) => format!("peer pid {pid}, expected {}", std::process::id()),
            Err(error) => error.to_string(),
        },
    };
    Some(format!("peerPid self-check failed: {observed}"))
}

pub(crate) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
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

fn cli_path(option: &Option<PathBuf>) -> PathBuf {
    if let Some(cli) = option {
        return cli.clone();
    }
    let here = std::env::current_exe().unwrap_or_default();
    let beside = here.parent().map(|dir| dir.join("fleet"));
    let above = here
        .parent()
        .and_then(Path::parent)
        .map(|dir| dir.join("fleet"));
    [beside, above]
        .into_iter()
        .flatten()
        .find(|candidate| candidate.exists())
        .unwrap_or_else(|| PathBuf::from("fleet"))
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

/// Emoji names a `react` call may list, per list.
const REACT_MAX: usize = 10;

/// The message and the emoji lists of a `react` call: `url` is one Slack
/// message permalink or identifier `<channel>:<ts>`; `remove` and `add` hold
/// emoji names, colons allowed.
fn react_params(params: Option<&Value>) -> CallResult<(String, String, Vec<String>, Vec<String>)> {
    let params = record(params)?;
    if let Some(key) = params
        .keys()
        .find(|key| !matches!(key.as_str(), "url" | "add" | "remove"))
    {
        return Err(CallError::other(format!("react does not take {key}")));
    }
    let Some((channel, ts)) = super::slack::intent::message_ref(&text(&params, "url")?) else {
        return Err(CallError::refused(
            "react refused: give one Slack message link (https://<workspace>.slack.com/archives/<channel>/p<ts>) or identifier <channel>:<ts>",
        ));
    };
    let emoji = |name: &str| -> CallResult<Vec<String>> {
        let Some(value) = params.get(name) else {
            return Ok(Vec::new());
        };
        let Some(entries) = value.as_array() else {
            return Err(CallError::other(format!(
                "{name} must be an array of strings"
            )));
        };
        if entries.len() > REACT_MAX {
            return Err(CallError::range(format!(
                "{name} has at most {REACT_MAX} entries"
            )));
        }
        entries
            .iter()
            .map(|entry| {
                let raw = entry.as_str().ok_or_else(|| {
                    CallError::other(format!("{name} must be an array of strings"))
                })?;
                let bare = raw.trim_matches(':');
                let valid = (1..=100).contains(&bare.len())
                    && bare.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"_+-'".contains(&b)
                    });
                if valid {
                    Ok(bare.to_string())
                } else {
                    Err(CallError::other(format!(
                        "{name}: not an emoji name: {raw}"
                    )))
                }
            })
            .collect()
    };
    let (remove, add) = (emoji("remove")?, emoji("add")?);
    if remove.is_empty() && add.is_empty() {
        return Err(CallError::other("react needs at least one add or remove"));
    }
    Ok((channel, ts, remove, add))
}

fn sync_method(
    access: Access,
    handler: impl Fn(Option<Value>, CallContext) -> CallResult<Value> + 'static,
) -> Method {
    async_method(access, move |params, ctx| {
        std::future::ready(handler(params, ctx))
    })
}

fn async_method<F, Fut>(access: Access, handler: F) -> Method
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

/// One bounded `gh` read in its own process group. Output stops at 1 MiB and
/// the read at `timeout`; the whole group is then killed before the leader is
/// reaped, so its pid still names this group and a descendant that keeps the
/// pipes open never outlives the read.
async fn metrics_gh_read(gh: &str, args: &[String], timeout: Duration) -> Option<String> {
    use tokio::io::AsyncReadExt;
    const LIMIT: usize = 1 << 20;
    let mut command = tokio::process::Command::new(gh);
    command
        .args(args)
        .env_clear()
        .envs(super::threads::env_with_gh())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .process_group(0);
    let mut child = command.spawn().ok()?;
    let group = child.id().and_then(|pid| i32::try_from(pid).ok());
    let mut stdout = child.stdout.take()?;
    let mut out = Vec::new();
    let read = tokio::time::timeout(timeout, async {
        let mut chunk = [0u8; 8192];
        loop {
            let count = stdout.read(&mut chunk).await.ok()?;
            if count == 0 {
                return Some(());
            }
            if out.len() + count > LIMIT {
                return None;
            }
            out.extend_from_slice(&chunk[..count]);
        }
    })
    .await;
    if let Some(group) = group {
        let _ = crate::peer::native::kill(-group, libc::SIGKILL);
    }
    let status = child.wait().await.ok()?;
    (read.ok()?.is_some() && status.success()).then(|| String::from_utf8_lossy(&out).into_owned())
}

async fn metrics_github(
    metrics: &mut Value,
    reviews: &[crate::storage::db::SlackReview],
    gh: Option<&str>,
) {
    use crate::storage::db::{metrics_review_endpoint, metrics_review_matches};
    let Some(gh) = gh else {
        return;
    };
    // Keep the complete command below the CLI's ten-second socket timeout.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(7);
    for review in reviews {
        let timeout = deadline
            .saturating_duration_since(tokio::time::Instant::now())
            .as_millis()
            .min(2000) as u64;
        if timeout == 0 {
            break;
        }
        let Some(endpoint) = metrics_review_endpoint(review) else {
            continue;
        };
        let args = vec!["api".into(), "--method".into(), "GET".into(), endpoint];
        let read = metrics_gh_read(gh, &args, Duration::from_millis(timeout)).await;
        let Some(actual) = read
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(|v| {
                v["state"].is_string()
                    && v["commit_id"].is_string()
                    && v["user"]["login"].is_string()
                    && v["html_url"].is_string()
                    && v["submitted_at"].as_str().and_then(parse_ms).is_some()
            })
        else {
            continue;
        };
        let key = if metrics_review_matches(review, &actual) {
            "matched"
        } else {
            "mismatched"
        };
        let counts = &mut metrics["githubVerdicts"];
        counts[key] = json!(counts[key].as_u64().unwrap_or(0) + 1);
        counts["unavailable"] = json!(counts["unavailable"].as_u64().unwrap_or(0) - 1);
    }
}

async fn context_pane_states(listed: &[Value], pane_state: &PaneStateFn) -> CallResult<Vec<Value>> {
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

fn session_of(caller: &Caller) -> CallResult<String> {
    match caller {
        Caller::Session { session_id } => Ok(session_id.clone()),
        _ => Err(CallError::other(
            "session command refused: the caller is not a fleet session",
        )),
    }
}

/// `timeline {epoch, after, limit, thread, project, since}`: the journal page
/// above a cursor, kept to one thread, one project or a recent window. A
/// cursor of another database, or above its newest `seq`, reads as none.
fn timeline(storage: &Storage, params: Option<&Value>) -> CallResult<Value> {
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

fn no_params(params: &Option<Value>, what: &str) -> CallResult<()> {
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
    decider: Rc<super::decider::Decider>,
    event_router: Rc<super::event_router::EventRouter>,
    ahead: Rc<super::ahead::Ahead>,
    threads: Rc<super::threads::Threads>,
    jobs: Rc<Jobs>,
    prune_timer: RefCell<Option<JoinHandle<()>>>,
    health_timer: RefCell<Option<JoinHandle<()>>>,
    review_watch_timer: RefCell<Option<JoinHandle<()>>>,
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
fn config_applied(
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
}

pub async fn start_investigation<Start, Started>(
    ask: InvestigationAsk<'_>,
    linear: Option<&super::linear::Linear>,
    log: &dyn Fn(&str),
    on_claude: &dyn Fn(&mut Value),
    start: Start,
) -> Result<String, String>
where
    Start: FnOnce(Value) -> Started,
    Started: Future<Output = Result<String, String>>,
{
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
    super::linear::check_investigated(linear, asked, log).await?;
    let mut task = format!(
        "Investigate this for the owner, who asked from Slack: find the cause, and write it with the fix you recommend in your report.\n\n{}",
        ask.task
    );
    if let Some((repo, dir)) = &chosen.repo {
        task.push_str(&format!(
            "\n\nThe code of {repo} is at {dir}: read it there and change nothing in it."
        ));
    }
    let mut started = json!({
        "project": chosen.project,
        "slug": chosen.slug,
        "task": task,
        "discussion": true,
    });
    on_claude(&mut started);
    start(started).await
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
    let mode_configs = Rc::new(super::modes::ModeConfigs::new(&options.config_dir, &config));
    let moves = Rc::new(super::modes::Moves::new(
        Rc::clone(&mode_configs),
        config.mode.clone(),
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
    let homes = resolve_homes(&config.homes, None);
    let claude_home = config.homes.claude.clone().unwrap_or_else(homedir);
    let untrusted = Arc::new(Mutex::new(create_trust_reader(
        Path::new(&claude_home).join(".claude.json"),
    )));
    let homes_env = super::modes::homes_env(&config.homes);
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
        bin_dir: bin_dir.clone(),
        socket_path: socket_path.clone(),
        base_env: options
            .environment
            .clone()
            .unwrap_or_else(|| std::env::vars().collect()),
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
            let is_job = |pid: i32, started: f64| {
                shadow_processes
                    .find(pid, started)
                    .or_else(|| jobs.find(pid, started))
                    .or_else(|| {
                        native
                            .process_info(pid)
                            .and_then(|info| jobs.group(info.pgid))
                    })
            };
            let caller = classify_caller(
                peer,
                &is_session,
                &is_job,
                &|pid| native.process_info(pid),
                connection.connected_at_ms,
            );
            // Keep the configured agent name for reporting, without granting
            // its socket authority (it could even be chief-of-staff).
            if let Caller::Session { session_id } = &caller
                && core.running.borrow().iter().any(|(id, entry)| {
                    id == session_id && matches!(entry.access, OneShotAccess::ReviewObserver { .. })
                })
            {
                return Ok(Caller::Unknown {
                    reason: "native review observer".into(),
                });
            }
            Ok(caller)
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
    let routines: Arc<dyn Fn() -> Option<Routines> + Send + Sync> = {
        let source = config.sources.routines.clone();
        let timezone = config.timezone.clone();
        let previous = Mutex::new((Instant::now(), Vec::new()));
        Arc::new(move || {
            let dir = source.as_deref()?;
            let started = Instant::now();
            let rows = previous
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .1
                .clone();
            let read = read_routines(
                &Reading {
                    dir,
                    timezone: &timezone,
                    launch_agents: &launch_agents_dir(),
                    births: &kernel_birth,
                },
                &rows,
                now_ms(),
            );
            if let Routines::Reading { rows, .. } = &read {
                let mut previous = previous.lock().unwrap_or_else(|error| error.into_inner());
                if started >= previous.0 {
                    *previous = (started, rows.clone());
                }
            }
            Some(read)
        })
    };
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
        Rc::new(move || {
            if !has_reviewer {
                return None;
            }
            match storage.reviews_in(REVIEW_STATES, 20) {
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
                    "restart needs the launchd agent {LABEL}; restart the daemon yourself"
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
    let reload: Rc<dyn Fn() -> String> = {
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
                match storage.live_threads(Some(&project.slug), 1) {
                    Ok(live) if live.total == 0 => {}
                    Ok(_) => {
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
        one_shot: Some({
            let core = Rc::clone(&core);
            Rc::new(
                move |request: OneShotRequest| -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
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
        let moves = Rc::clone(&moves);
        let storage = Rc::clone(&storage);
        let running = config.mode.clone();
        let names: Vec<String> = config.modes.keys().cloned().collect();
        let data_dir = options.data_dir.clone();
        let config_dir = options.config_dir.clone();
        Rc::new(move || {
            let hold = storage.mode_hold();
            let pending = hold.is_none()
                && super::modes::read_mode(&data_dir).is_ok_and(|file| file != running);
            let configs = Rc::new(super::modes::ModeConfigs::unpinned(&config_dir));
            let names =
                crate::config::load::mode_names(&config_dir).unwrap_or_else(|| names.clone());
            let mut moving = serde_json::Map::new();
            for name in names.iter().filter(|name| running.as_ref() != Some(*name)) {
                let switch = super::modes::Moves::new(Rc::clone(&configs), Some(name.clone()));
                moving.insert(name.clone(), json!(switch.stale(&storage)?));
            }
            Ok(json!({
                "mode": running,
                "pending": pending,
                "modes": names,
                "modeError": hold,
                "stale": moves.stale(&storage)?,
                "moves": moving,
            }))
        })
    };
    let board_deps = Rc::new(BoardDeps {
        storage: Rc::clone(&storage),
        worker: Some(BoardWorker::new(
            options.data_dir.join("fleet.sqlite"),
            Path::new(&claude_home).join(".claude.json"),
            reviewer.is_some(),
        )),
        fleet: fleet.clone(),
        pane_state: {
            let panes = Rc::clone(&panes);
            Rc::new(move |id| {
                let panes = Rc::clone(&panes);
                let id = id.to_string();
                Box::pin(async move { panes.observe(&id).await })
            })
        },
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
    let mut methods: Methods = HashMap::new();
    let ahead_slot: Rc<Slot<super::ahead::Ahead>> = Rc::new(Slot::default());
    let automations_slot: Rc<Slot<super::automations::Automations>> = Rc::new(Slot::default());
    let prs_slot: Rc<Slot<super::prs::Prs>> = Rc::new(Slot::default());
    let review_slot: Rc<RefCell<Option<super::slack::ReviewStartFn>>> = Rc::default();
    {
        // The one review route: the Slack callers and every other entry end here.
        let slot = Rc::clone(&review_slot);
        let storage = Rc::clone(&storage);
        methods.insert(
            "review".into(),
            async_method(Access::Owner, move |params, ctx| {
                let route = slot.borrow().clone();
                // The route runs as the owner, so only the owner and the chief
                // may use it: a specialist or a coordinator keeps its own limits.
                let allowed =
                    owner_or_exchange(&storage, &(ctx.caller)(), "review", "asks for a review");
                async move {
                    allowed?;
                    let params = record(params.as_ref())?;
                    if params.keys().any(|key| key != "url") {
                        return Err(CallError::other("review takes only url"));
                    }
                    let url = text(&params, "url")?;
                    let Some((repo, number)) = super::slack::intent::pr_link(&url) else {
                        return Err(CallError::refused(
                            "review refused: give exactly one GitHub pull request URL",
                        ));
                    };
                    let route = route.ok_or_else(|| CallError::other("review is not ready yet"))?;
                    let started = route(
                        json!({ "repo": repo, "number": number }),
                        super::slack::ReviewOrigin::local(iso_string(now_ms())),
                    )
                    .await
                    .map_err(|reason| CallError::refused(format!("review refused: {reason}")))?;
                    Ok(json!({ "thread": started.thread, "label": started.label }))
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&slack_slot);
        let storage = Rc::clone(&storage);
        methods.insert(
            "react".into(),
            async_method(Access::Any, move |params, ctx| {
                let allowed = super::exchange::owner_or_session(&storage, &(ctx.caller)(), "react");
                let slack = slot.get();
                async move {
                    allowed?;
                    let (channel, ts, remove, add) = react_params(params.as_ref())?;
                    let slack = slack
                        .ok_or_else(|| CallError::refused("react needs [slack] configured"))?;
                    let results = slack
                        .change_reactions(&channel, &ts, &remove, &add)
                        .await
                        .map_err(CallError::other)?;
                    Ok(json!({ "channel": channel, "ts": ts, "results": results }))
                }
            }),
        );
    }
    {
        let (slot, storage) = (Rc::clone(&prs_slot), Rc::clone(&storage));
        methods.insert(
            "merge".into(),
            async_method(Access::Owner, move |params, ctx| {
                let target = super::prs::merge_target(&storage, &(ctx.caller)(), params.as_ref());
                let prs = slot.get();
                async move {
                    let (repo, number) = target?;
                    let prs = prs.ok_or_else(|| CallError::other("gh is not set up"))?;
                    prs.merge(&repo, number).await
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&automations_slot);
        methods.insert(
            "automation-list".into(),
            sync_method(Access::Owner, move |params, _ctx| {
                no_params(&params, "automation-list")?;
                slot.get()
                    .ok_or_else(|| CallError::other("automations are starting"))?
                    .list()
                    .map_err(|error| CallError::other(error.message()))
            }),
        );
    }
    {
        let slot = Rc::clone(&automations_slot);
        methods.insert(
            "automation-acknowledge".into(),
            sync_method(Access::Owner, move |params, ctx| {
                let input = record(params.as_ref())?;
                super::projects::only(&input, &["event"], "automation-acknowledge")?;
                let id = text(&input, "event")?;
                slot.get()
                    .ok_or_else(|| CallError::other("automations are starting"))?
                    .acknowledge(&(ctx.caller)(), &id)
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "series".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), "series")?;
                no_params(&params, "series")?;
                storage
                    .series(now_ms())
                    .map_err(|error| CallError::other(error.message()))
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        let gh = config.binaries.gh.clone();
        methods.insert("metrics".into(), async_method(Access::Any, move |params, ctx| {
            let storage = Rc::clone(&storage);
            let gh = gh.clone();
            let allowed = super::exchange::owner_or_session(&storage, &(ctx.caller)(), "metrics");
            async move {
                allowed?;
                let input = record(params.as_ref())?;
                if input.keys().any(|key| key != "since") {
                    return Err(CallError::range("metrics takes only since"));
                }
                let window = optional_text(&input, "since")?.unwrap_or_else(|| "7d".into());
                let age = super::threads::prune_age_ms(&window).filter(|ms| *ms > 0)
                    .ok_or_else(|| CallError::range("metrics since needs a positive integer s, m, h or d (at most 36500d)"))?;
                let until = now_ms();
                storage.flush_health().map_err(|error| CallError::other(error.message()))?;
                let (mut metrics, reviews) = storage.metrics(&iso_string(until-age), &iso_string(until))?;
                crate::health::set_open_files_limit(&mut metrics["health"], crate::peer::native::file_limits::read().map(|limit|limit.soft));
                metrics_github(&mut metrics, &reviews, gh.as_deref()).await;
                Ok(metrics)
            }
        }));
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "timeline".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), "timeline")?;
                timeline(&storage, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        let storage = Rc::clone(&storage);
        methods.insert(
            "day".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), "day")?;
                asks.day(params.as_ref())
            }),
        );
    }
    for (name, action) in [("ahead-list", "list"), ("ahead-cancel", "cancel")] {
        let slot = Rc::clone(&ahead_slot);
        methods.insert(
            name.into(),
            sync_method(Access::Owner, move |params, ctx| {
                let ahead = slot
                    .get()
                    .ok_or_else(|| CallError::other("ahead is starting"))?;
                let caller = (ctx.caller)();
                match action {
                    "list" => ahead.list(&caller, params.as_ref()),
                    _ => ahead.cancel(&caller, params.as_ref()),
                }
            }),
        );
    }
    for name in ["ahead-show", "ahead-retry", "ahead-settle", "ahead-publish"] {
        let slot = Rc::clone(&ahead_slot);
        methods.insert(
            name.into(),
            async_method(Access::Owner, move |params, ctx| {
                let ahead = slot.get();
                let caller = (ctx.caller)();
                async move {
                    let ahead = ahead.ok_or_else(|| CallError::other("ahead is starting"))?;
                    match name {
                        "ahead-show" => ahead.show(&caller, params.as_ref()).await,
                        "ahead-retry" => ahead.retry(&caller, params.as_ref()).await,
                        "ahead-settle" => ahead.settle(&caller, params.as_ref()).await,
                        _ => ahead.publish(&caller, params.as_ref()).await,
                    }
                }
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        let slack = Rc::clone(&slack_slot);
        let run_id = run.id;
        let mode = config.mode.clone();
        methods.insert(
            "status".into(),
            sync_method(Access::Public, move |_, _| {
                Ok(json!({
                    "pid": std::process::id(),
                    "run": to_json(&storage.run(run_id)?),
                    "previousRun": to_json(&storage.previous_run(run_id)?),
                    "storage": to_json(&storage.settings()?),
                    "paused": storage.paused()?,
                    "mode": mode,
                    "modeError": storage.mode_hold(),
                    "slack": slack
                        .get()
                        .map_or_else(|| super::slack::SlackStatus::Off.to_string(), |slack| slack.status()),
                }))
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        let dir = config.sources.routines.clone();
        methods.insert(
            "schedule-list".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&deps.storage, &(ctx.caller)(), "schedule-list")?;
                super::schedules::page(&deps, dir.as_deref(), params.as_ref())
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        let slot = Rc::clone(&config_slot);
        let dir = config.sources.routines.clone();
        methods.insert(
            "schedule-show".into(),
            async_method(Access::Owner, move |params, ctx| {
                let deps = Rc::clone(&deps);
                let files = slot.get();
                let dir = dir.clone();
                let caller = (ctx.caller)();
                async move {
                    let mut detail = super::schedules::show(&deps, params.as_ref())?;
                    let task = &detail["task"];
                    let id = task["id"]
                        .as_str()
                        .ok_or_else(|| CallError::range("Missing task identity."))?;
                    let external = task["source"] == "routine";
                    let editor = if !matches!(caller, Caller::Owner) {
                        Err(CallError::refused("Only the owner can edit this schedule."))
                    } else if external {
                        match super::schedules::producer_for(
                            dir.as_deref(),
                            id,
                            &deps.fleet.timezone,
                            Path::new(&homedir()),
                        ) {
                            Ok(producer) => producer.invoke(None).await,
                            Err(error) => Err(error),
                        }
                    } else {
                        files
                            .ok_or_else(|| CallError::other("config files are not ready"))?
                            .schedule_editor(id)
                    };
                    detail["editor"] =
                        editor.unwrap_or_else(|error| json!({"error":error.message()}));
                    Ok(detail)
                }
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        methods.insert(
            "board".into(),
            async_method(Access::Any, move |params, ctx| {
                let deps = Rc::clone(&deps);
                async move {
                    super::exchange::owner_or_session(&deps.storage, &(ctx.caller)(), "board")?;
                    no_params(&params, "board")?;
                    board_snapshot(&deps).await
                }
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "item".into(),
            sync_method(Access::Owner, move |params, ctx| {
                if !super::routing::trusted_reader(&storage, &(ctx.caller)())? {
                    return Err(CallError::refused(format!(
                        "item refused: only the owner or {INTERLOCUTOR} reads dashboard details"
                    )));
                }
                board_item(&storage, params.as_ref(), None)
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        let pane_state = Rc::clone(&pane_state);
        let storage = Rc::clone(&storage);
        let core = Rc::clone(&core);
        let jobs = Rc::clone(&jobs);
        let starts = Rc::clone(&threads);
        methods.insert(
            "context".into(),
            async_method(Access::Any, move |params, ctx| {
                let asks = Rc::clone(&asks);
                let pane_state = Rc::clone(&pane_state);
                let storage = Rc::clone(&storage);
                let core = Rc::clone(&core);
                let jobs = Rc::clone(&jobs);
                let starts = Rc::clone(&starts);
                async move {
                    // A late scan may hide a session: refuse (retryable)
                    // rather than answer it with the reduced view.
                    ctx.refuse_if_late_and_unknown()?;
                    if super::coordination_context::memory_requested(params.as_ref())? {
                        return asks.memory(&(ctx.caller)());
                    }
                    let index = super::coordination_context::requested(params.as_ref())?;
                    let ids = super::coordination_context::ids_requested(params.as_ref())?;
                    if let Some(recalled) = super::routing::recall(&storage, &(ctx.caller)(), params.as_ref())? {
                        return Ok(recalled);
                    }
                    let mut context = match asks.context_view(&(ctx.caller)(), params.as_ref(), index)? {
                        Value::Object(map) => map,
                        other => return Ok(other),
                    };
                    let listed = match context.get("threads") {
                        Some(Value::Array(listed)) => listed.iter().filter(|row| {
                            ids.as_ref().is_none_or(|ids| super::coordination_context::matches_id(row, ids))
                        }).cloned().collect::<Vec<_>>(),
                        _ => Vec::new(),
                    };
                    let states = context_pane_states(&listed, &pane_state).await?;
                    let mut threads = Vec::new();
                    for (thread, pane) in listed.into_iter().zip(states) {
                        let mut thread = thread;
                        if let Value::Object(map) = &mut thread {
                            let id = map
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let activity =
                                thread_activity(&storage, &core.homes, &id, &pane, now_ms()).await?;
                            map.insert("activity".into(), activity);
                            map.insert("jobs".into(), Value::Array(jobs.listed(&id)));
                            map.insert("pane".into(), pane);
                        }
                        threads.push(thread);
                    }
                    if let Some(ids) = ids {
                        let questions = context.get("questions").and_then(Value::as_array)
                            .into_iter().flatten().filter(|row| super::coordination_context::matches_id(row, &ids))
                            .collect::<Vec<_>>();
                        return Ok(json!({"threads":threads,"questions":questions}));
                    }
                    context.insert("threads".into(), Value::Array(threads));
                    if super::routing::trusted_reader(&storage,&(ctx.caller)())? {
                        let recent=storage.recent_source_events(20)?;
                        if !recent.is_empty() {context.insert("sourceEvents".into(),json!(recent.iter().map(|event|json!({"id":event.id,"source":event.source,"key":event.key,"state":event.state,
                            "summary":super::slack::redact::redact(&event.text).chars().take(300).collect::<String>(),"context":format!("fleet context --event {}",event.id)})).collect::<Vec<_>>()));}
                        match starts.queue_list()?.get("items") {
                            Some(Value::Array(items)) if !items.is_empty() => {
                                context.insert("queue".into(), Value::Array(items.clone()));
                            }
                            _ => {}
                        }
                    }
                    let context = Value::Object(context);
                    if index { super::coordination_context::index(&context) } else { Ok(context) }
                }
            }),
        );
    }
    for method in ["watchdog-snapshot", "watchdog-report"] {
        let storage = Rc::clone(&storage);
        let panes = Rc::clone(&panes);
        let core = Rc::clone(&core);
        let threads = Rc::clone(&threads);
        let policy = config.superagent.watchdog.clone();
        let inspection = config
            .agents
            .iter()
            .find(|agent| agent.name == "chief-of-staff")
            .map(|agent| {
                json!({
                    "harness": crate::config::schema::harness_value(&agent.harness),
                    "binary": config.binaries.harness(agent.harness.kind),
                })
            });
        let launch = json!({
            "mode": config.mode,
            "homes": {
                "claude": config.homes.claude,
                "codex": config.homes.codex,
                "pi": config.homes.pi,
            },
            "inspection": inspection,
        });
        methods.insert(
            method.into(),
            async_method(Access::Owner, move |params, ctx| {
                let storage = Rc::clone(&storage);
                let panes = Rc::clone(&panes);
                let core = Rc::clone(&core);
                let threads = Rc::clone(&threads);
                let policy = policy.clone();
                let launch = launch.clone();
                async move {
                    super::watchdog::owner_only(&(ctx.caller)())?;
                    if method == "watchdog-snapshot" {
                        let fields = record(params.as_ref())?;
                        if fields.keys().any(|key| key != "id") {
                            return Err(CallError::range("watchdog-snapshot takes only id"));
                        }
                        let mut snapshot = super::watchdog::snapshot(
                            &storage,
                            &panes,
                            &core.homes,
                            &text(&fields, "id")?,
                        )
                        .await?;
                        // The mode and homes this daemon runs, so the
                        // watchdog judges under them.
                        if let Some(fields) = snapshot.as_object_mut()
                            && fields.get("paused") != Some(&Value::Bool(true))
                        {
                            fields.insert("launch".into(), launch);
                        }
                        Ok(snapshot)
                    } else {
                        super::watchdog::report(
                            &storage,
                            &panes,
                            &core.homes,
                            &threads,
                            &policy,
                            &(ctx.caller)(),
                            params.as_ref(),
                        )
                        .await
                    }
                }
            }),
        );
    }
    for (method, following) in [("thread-follow", true), ("thread-handback", false)] {
        let storage = Rc::clone(&storage);
        methods.insert(
            method.into(),
            sync_method(Access::Any, move |params, ctx| {
                super::routing::subscription(&storage, &(ctx.caller)(), params.as_ref(), following)
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "thread-steer".into(),
            sync_method(Access::Owner, move |params, ctx| {
                super::routing::steer(&storage, &(ctx.caller)(), params.as_ref())
            }),
        );
    }
    {
        let jobs = Rc::clone(&jobs);
        methods.insert(
            "job-stop".into(),
            async_method(Access::Any, move |params, ctx| {
                let jobs = Rc::clone(&jobs);
                async move {
                    let input = record(params.as_ref())?;
                    if input.keys().any(|key| key != "id") {
                        return Err(CallError::range("job-stop takes only id"));
                    }
                    jobs.stop_job(&(ctx.caller)(), &text(&input, "id")?).await
                }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-start".into(),
            async_method(Access::Any, move |params, ctx| {
                let threads = Rc::clone(&threads);
                async move {
                    let caller = (ctx.caller)();
                    if params
                        .as_ref()
                        .is_some_and(|params| params.get("queue").is_some())
                    {
                        return threads.enqueue(&caller, params.as_ref()).await;
                    }
                    let started = threads.start(&caller, params.as_ref()).await?;
                    Ok(started.to_value())
                }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue".into(),
            sync_method(Access::Any, move |params, _| {
                no_params(&params, "queue")?;
                threads.queue_list()
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "followup-add".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::followups::add(&storage, &(ctx.caller)(), params.as_ref(), now_ms())
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "followup-list".into(),
            sync_method(Access::Any, move |params, ctx| {
                no_params(&params, "followup-list")?;
                super::followups::list(&storage, &(ctx.caller)())
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "followup-cancel".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::followups::cancel(&storage, &(ctx.caller)(), params.as_ref(), now_ms())
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue-remove".into(),
            sync_method(Access::Any, move |params, ctx| {
                threads.queue_remove(&(ctx.caller)(), params.as_ref())
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue-max".into(),
            sync_method(Access::Any, move |params, ctx| {
                threads.queue_max(&(ctx.caller)(), params.as_ref())
            }),
        );
    }
    {
        let slot = Rc::clone(&projects_slot);
        methods.insert(
            "project-add".into(),
            sync_method(Access::Any, move |params, ctx| match slot.get() {
                Some(projects) => projects.add(&(ctx.caller)(), params.as_ref()),
                None => Err(CallError::other("projects are not ready")),
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        let storage = Rc::clone(&storage);
        methods.insert(
            "config-show".into(),
            sync_method(Access::Owner, move |params, ctx| {
                if !super::routing::trusted_reader(&storage, &(ctx.caller)())? {
                    return Err(CallError::refused(format!(
                        "config show refused: only the owner or {INTERLOCUTOR} reads configuration"
                    )));
                }
                match slot.get() {
                    Some(files) => files.show(params.as_ref()),
                    None => Err(CallError::other("config files are not ready")),
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        let dir = config.sources.routines.clone();
        let timezone = config.timezone.clone();
        methods.insert(
            "schedule-edit".into(),
            async_method(Access::Owner, move |params, ctx| {
                let caller = (ctx.caller)();
                let files = slot.get();
                let dir = dir.clone();
                let timezone = timezone.clone();
                async move {
                    if !matches!(caller, Caller::Owner) {
                        return Err(CallError::refused("only the owner can edit schedules"));
                    }
                    if params
                        .as_ref()
                        .and_then(|p| p["id"].as_str())
                        .is_some_and(|id| id.starts_with("routine:"))
                    {
                        let (id, rev, changes) =
                            super::schedules::producer::edit_args(params.as_ref())?;
                        let producer = super::schedules::producer_for(
                            dir.as_deref(),
                            &id,
                            &timezone,
                            Path::new(&homedir()),
                        )?;
                        return producer.invoke(Some((rev, changes))).await;
                    }
                    files
                        .ok_or_else(|| CallError::other("config files are not ready"))?
                        .edit_schedule(&caller, params.as_ref())
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        methods.insert(
            "config-put".into(),
            sync_method(Access::Any, move |params, ctx| match slot.get() {
                Some(files) => files.put(&(ctx.caller)(), params.as_ref()),
                None => Err(CallError::other("config files are not ready")),
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        methods.insert(
            "config-remove".into(),
            sync_method(Access::Any, move |params, ctx| match slot.get() {
                Some(files) => files.remove(&(ctx.caller)(), params.as_ref()),
                None => Err(CallError::other("config files are not ready")),
            }),
        );
    }
    {
        let restart = Rc::clone(&restart);
        methods.insert(
            "restart".into(),
            sync_method(Access::Owner, move |params, _| {
                no_params(&params, "restart")?;
                let outcome = restart();
                if outcome != "restarting" {
                    return Err(CallError::other(outcome));
                }
                Ok(json!({ "restarting": true }))
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        let storage = Rc::clone(&storage);
        methods.insert(
            "thread-handover".into(),
            async_method(Access::Any, move |params, ctx| {
                let (threads, storage) = (Rc::clone(&threads), Rc::clone(&storage));
                async move {
                    let caller = (ctx.caller)();
                    actor(&storage, &caller, "thread handover", "hands a thread over")?;
                    if params
                        .as_ref()
                        .is_none_or(|fields| fields.get("cancel").is_none())
                    {
                        threads
                            .when_free(params.as_ref(), &super::threads::HANDOVER_PARAMS)
                            .await;
                    }
                    Ok(threads.handover(&caller, params.as_ref()).await?.to_value())
                }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-resolve".into(),
            async_method(Access::Owner, move |params, ctx| {
                let threads = Rc::clone(&threads);
                async move {
                    let caller = (ctx.caller)();
                    Ok(threads
                        .resolve_for(&caller, params.as_ref())
                        .await?
                        .to_value())
                }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-sleep".into(),
            async_method(Access::Owner, move |params, _| {
                let threads = Rc::clone(&threads);
                async move { threads.sleep_owner(params.as_ref()).await }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        let storage = Rc::clone(&storage);
        methods.insert(
            "thread-prune".into(),
            async_method(Access::Owner, move |params, ctx| {
                let threads = Rc::clone(&threads);
                let storage = Rc::clone(&storage);
                async move {
                    owner_or_exchange(&storage, &(ctx.caller)(), "thread prune", "prunes threads")?;
                    threads.prune(params.as_ref()).await
                }
            }),
        );
    }
    {
        let cost = Rc::new(Cost {
            storage: Rc::clone(&storage),
            homes: core.homes.clone(),
            lock: Rc::clone(&spend_lock),
            budget: Budget::default(),
        });
        methods.insert(
            "thread-cost".into(),
            async_method(Access::Any, move |params, ctx| {
                let cost = Rc::clone(&cost);
                async move { cost.call(&(ctx.caller)(), params.as_ref()).await }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-done".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(threads.done(&(ctx.caller)(), params.as_ref())?.to_value())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "ask-result".into(),
            sync_method(Access::Any, move |params, ctx| {
                Ok(to_json(
                    &asks.ask_result_by(&(ctx.caller)(), params.as_ref())?,
                ))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "ask".into(),
            async_method(Access::Session, move |params, ctx| {
                let asks = Rc::clone(&asks);
                async move {
                    let session = session_of(&(ctx.caller)())?;
                    asks.ask(&session, params.as_ref(), &ctx.signal).await
                }
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "ask-thread".into(),
            async_method(Access::Session, move |params, ctx| {
                let asks = Rc::clone(&asks);
                async move {
                    let session = session_of(&(ctx.caller)())?;
                    asks.ask_thread(&session, params.as_ref(), &ctx.signal)
                        .await
                }
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "answer".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.answer(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "question".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.question(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "answer-question".into(),
            sync_method(Access::Owner, move |params, ctx| {
                Ok(to_json(&asks.answer_by(&(ctx.caller)(), params.as_ref())?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "escalate".into(),
            sync_method(Access::Owner, move |params, _| {
                Ok(to_json(&asks.escalate(params.as_ref())?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "answer-worker".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(to_json(&asks.answer_worker(
                    &session_of(&(ctx.caller)())?,
                    params.as_ref(),
                )?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "withdraw-question".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(to_json(&asks.withdraw_question(
                    &session_of(&(ctx.caller)())?,
                    params.as_ref(),
                )?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "note".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.note(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "propose".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(proposals
                    .propose(&session_of(&(ctx.caller)())?, params.as_ref())?
                    .to_value())
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "remember".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(proposals
                    .remember(&session_of(&(ctx.caller)())?, params.as_ref())?
                    .to_value())
            }),
        );
    }
    {
        let jobs = Rc::clone(&jobs);
        methods.insert(
            "run".into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                jobs.run(params.as_ref())
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        let restart = Rc::clone(&reload);
        methods.insert(
            "approve".into(),
            sync_method(Access::Owner, move |params, ctx| {
                let approved = proposals.approve(&(ctx.caller)(), params.as_ref())?;
                Ok(config_applied(&approved, to_json(&approved), &restart))
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "reject".into(),
            sync_method(Access::Owner, move |params, ctx| {
                Ok(to_json(
                    &proposals.reject(&(ctx.caller)(), params.as_ref())?,
                ))
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "settle".into(),
            sync_method(Access::Owner, move |params, ctx| {
                Ok(to_json(
                    &proposals.settle(&(ctx.caller)(), params.as_ref())?,
                ))
            }),
        );
    }
    {
        let jump = Rc::clone(&jump);
        methods.insert(
            "jump".into(),
            async_method(Access::Owner, move |params, _| {
                let jump = Rc::clone(&jump);
                async move { jump.jump(params.as_ref()).await }
            }),
        );
    }
    let pause_fn: Rc<dyn Fn() -> CallResult<Value>> = {
        let core = Rc::clone(&core);
        let panes = Rc::clone(&panes);
        let threads = Rc::clone(&threads);
        let log = Rc::clone(&log);
        Rc::new(move || {
            core.storage.set_paused(true)?;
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
    {
        let pause = Rc::clone(&pause_fn);
        methods.insert(
            "pause".into(),
            sync_method(Access::Owner, move |_, _| pause()),
        );
    }
    {
        let resume = Rc::clone(&resume_fn);
        methods.insert(
            "resume".into(),
            sync_method(Access::Owner, move |_, _| resume()),
        );
    }
    {
        let mode = Rc::clone(&mode_fn);
        methods.insert(
            "mode".into(),
            sync_method(Access::Public, move |params, _| {
                no_params(&params, "mode")?;
                mode()
            }),
        );
    }
    {
        let core = Rc::clone(&core);
        let restart = Rc::clone(&restart);
        let launchd = options.restart.is_some();
        let running = config.mode.clone();
        let held = storage.mode_hold().is_some();
        let config_dir = options.config_dir.clone();
        let data_dir = options.data_dir.clone();
        let registry = Rc::clone(&registry);
        let log = Rc::clone(&log);
        methods.insert(
            "mode-set".into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                let params = record(params.as_ref())?;
                if params
                    .keys()
                    .any(|key| key != "name" && key != "force" && key != "from")
                {
                    return Err(CallError::other("mode-set takes only name, force and from"));
                }
                let name = text(&params, "name")?;
                let force = match params.get("force") {
                    None => false,
                    Some(Value::Bool(force)) => *force,
                    Some(_) => return Err(CallError::other("force must be a boolean")),
                };
                // `from` is the mode the caller saw running (null: the base
                // config); a stale one is refused.
                let from = match params.get("from") {
                    None => None,
                    Some(Value::Null) => Some(None),
                    Some(Value::String(from)) => Some(Some(from.as_str())),
                    Some(_) => return Err(CallError::other("from must be a string or null")),
                };
                if let Some(from) = from
                    && from != running.as_deref()
                {
                    let said = |mode: Option<&str>| {
                        mode.map_or("the base config".to_string(), |mode| format!("mode {mode}"))
                    };
                    return Err(CallError::refused(format!(
                        "mode-set refused: the daemon runs {}, not {}",
                        said(running.as_deref()),
                        said(from)
                    )));
                }
                check_start_in(&config_dir, &registry, None, Some(&name))
                    .map_err(|error| CallError::refused(format!("mode-set refused: {error}")))?;
                if !held && running.as_deref() == Some(name.as_str()) {
                    super::modes::write_mode(&data_dir, &name).map_err(CallError::other)?;
                    return Ok(json!({ "mode": name, "status": "unchanged" }));
                }
                let one_shots = core.running.borrow().len();
                if one_shots > 0 && !force {
                    return Err(CallError::refused(format!(
                        "mode-set refused: {one_shots} one-shot session(s) running would be stopped; wait for them or pass force"
                    )));
                }
                let previous = super::modes::read_mode(&data_dir);
                super::modes::write_mode(&data_dir, &name).map_err(CallError::other)?;
                log(&format!("mode set to {name}"));
                if !launchd {
                    return Ok(json!({ "mode": name, "status": "restart-pending" }));
                }
                core.stopping.set(true);
                let outcome = restart();
                if outcome != "restarting" {
                    core.stopping.set(false);
                    let restored = match previous {
                        Ok(Some(previous)) => super::modes::write_mode(&data_dir, &previous),
                        Ok(None) => super::modes::clear_mode(&data_dir),
                        Err(error) => Err(error),
                    };
                    if let Err(error) = restored {
                        log(&format!("mode: could not restore the mode file: {error}"));
                    }
                    return Err(CallError::other(outcome));
                }
                Ok(json!({ "mode": name, "status": "restarting" }))
            }),
        );
    }
    {
        let exchanges = Rc::clone(&exchanges);
        methods.insert(
            "fresh".into(),
            async_method(Access::Owner, move |params, _| {
                let exchanges = Rc::clone(&exchanges);
                async move {
                    let params = record(params.as_ref())?;
                    if params.keys().any(|key| key != "agent") {
                        return Err(CallError::other("fresh takes only agent"));
                    }
                    let agent = optional_text(&params, "agent")?
                        .unwrap_or_else(|| INTERLOCUTOR.to_string());
                    let Some(exchange) = exchanges.iter().find(|exchange| exchange.name() == agent)
                    else {
                        return Err(CallError::refused(format!(
                            "fresh refused: {agent} has no exchange"
                        )));
                    };
                    Ok(exchange.fresh().await?.to_value())
                }
            }),
        );
    }

    // A hook runs in its own process, so it reports each deny here and the
    // daemon log counts it with the socket's refusals. Any caller may write
    // one line, so each field is checked against a fixed list first. The
    // report is self-reported telemetry: a local process can send one that no
    // hook denied, so the count is a friction signal, not an audit trail.
    methods.insert("friction".into(), {
        let log = Rc::clone(&log);
        sync_method(Access::Any, move |params, ctx| {
            let fields = record(params.as_ref())?;
            let text = |name: &str| fields.get(name).and_then(Value::as_str).unwrap_or_default();
            if text("source") != "hook"
                || ![super::shows::RULE_ANTI_POLL, super::shows::RULE_ALLOW].contains(&text("rule"))
            {
                return Err(CallError::range("friction takes a hook source and rule"));
            }
            if fields.get("tool").and_then(Value::as_str).is_none() {
                return Err(CallError::range("friction needs a tool"));
            }
            let tool = super::shows::friction_tool(text("tool"));
            log(&super::socket::friction_line(
                "hook",
                text("rule"),
                &[("tool", tool)],
                Some(&(ctx.caller)()),
            ));
            Ok(Value::Null)
        })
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
    let linear_slot: Rc<Slot<super::linear::Linear>> = Rc::new(Slot::default());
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
            Box::pin(async move {
                let started = threads
                    .start(&Caller::Owner, Some(&params))
                    .await
                    .map_err(|error| error.message().to_string())?;
                let word = |key: &str| params[key].as_str().unwrap_or_default().to_string();
                Ok(format!(
                    "{}/{} ({})",
                    word("project"),
                    word("slug"),
                    started.thread
                ))
            })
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
                    .filter(|(at, _)| *at >= asked)
                    .map(|(_, thread)| thread.clone());
                if let Some(thread) = joined {
                    admission.borrow_mut().remove(&key);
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
                    // Another author's PR goes through the review watcher: a
                    // review request on GitHub, nothing stored (works without [slack]).
                    if !target.own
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
                    if let Some(run) = storage
                        .pending_slack_review_for(&repo, number, &target.head, &target.reviewer)
                        .map_err(|e| e.message().to_string())?
                    {
                        return Ok(super::slack::ReviewStarted {
                            label: format!(
                                "Review déjà suivie : https://github.com/{repo}/pull/{number}"
                            ),
                            thread: run.thread,
                        });
                    }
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
                    let mut params = prs
                        .council_params_with(&target, fallback.as_deref(), watcher_dir.as_deref())
                        .await?;
                    on_claude(&mut params);
                    threads
                        .supersede_settled_review(
                            params["project"].as_str().unwrap_or_default(),
                            params["slug"].as_str().unwrap_or_default(),
                            &repo,
                            number,
                        )
                        .await
                        .map_err(|e| e.message().to_string())?;
                    let started = threads
                        .start_with_slack_review(&Caller::Owner, Some(&params), Some(row))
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
        let start = Rc::clone(&slack_start);
        let projects = fleet.projects.clone();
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
            let (prs, start, on_claude) = (prs.clone(), Rc::clone(&start), on_claude.clone());
            let (projects, fallbacks) = (projects.clone(), fallbacks.clone());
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
                start_investigation(
                    InvestigationAsk {
                        projects: &projects.snapshot(),
                        fallbacks: &fallbacks,
                        located,
                        tickets: &strings("tickets"),
                        text: params["text"].as_str().unwrap_or_default(),
                        task: params["task"].as_str().unwrap_or_default(),
                    },
                    linear.as_deref(),
                    &*log,
                    &on_claude,
                    |started| start(started),
                )
                .await
            })
        })
    };
    let slack_control = |run: &Rc<dyn Fn() -> CallResult<Value>>, said: &'static str| {
        let run = Rc::clone(run);
        let control: super::slack::ControlFn = Rc::new(move || {
            let run = Rc::clone(&run);
            Box::pin(async move {
                run()
                    .map(|_| said.to_string())
                    .map_err(|error| error.message().to_string())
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
    let prune = {
        let storage = Rc::clone(&storage);
        let log = Rc::clone(&log);
        Rc::new(
            move || match storage.prune(&iso_string(now_ms() - PRUNE_AGE_MS)) {
                Ok(counts) => {
                    let counts: Vec<String> = match to_json(&counts) {
                        Value::Object(map) => map
                            .iter()
                            .filter(|(_, count)| count.as_i64().unwrap_or(0) > 0)
                            .map(|(table, count)| format!("{table} {count}"))
                            .collect(),
                        _ => Vec::new(),
                    };
                    if !counts.is_empty() {
                        log(&format!("storage: pruned {}", counts.join(", ")));
                    }
                }
                Err(error) => log(&format!(
                    "storage: prune failed, retry next period: {error}"
                )),
            },
        )
    };
    prune();
    let prune_every = options.prune_ms.unwrap_or(PRUNE_MS);
    let prune_timer = tokio::task::spawn_local(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(prune_every)).await;
            prune();
        }
    });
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
                    due = probe.tick() => health.loop_delay(due.elapsed()),
                    _ = flush.tick() => {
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

    let watcher_dir = config.sources.review_watch.clone();
    let review_watch_timer = watcher_dir.is_some().then(|| {
        let storage = Rc::clone(&storage);
        let log = Rc::clone(&log);
        tokio::task::spawn_local(async move {
            loop {
                let dir = watcher_dir.clone();
                let at = now_ms();
                let observed =
                    tokio::task::spawn_blocking(move || read_watchers(dir.as_deref(), at)).await;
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
        })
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
        routine_watch,
        tokens,
        exchanges,
        briefs,
        review_loop,
        linear,
        prs,
        automations,
        slack,
        decider,
        event_router,
        ahead,
        threads,
        jobs,
        prune_timer: RefCell::new(Some(prune_timer)),
        health_timer: RefCell::new(Some(health_timer)),
        review_watch_timer: RefCell::new(review_watch_timer),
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
            self.review_watch_timer.borrow_mut().take(),
            self.prune_timer.borrow_mut().take(),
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
        let ticks = Rc::clone(&self.ticks);
        let ticks_stopped = trace.spawn("ticks", async move { ticks.stop().await });
        let callees = Rc::clone(&self.callees);
        let callees_stopped = trace.spawn("callees", async move { callees.stop().await });
        let effects = Rc::clone(&self.effects);
        let effects_stopped = trace.spawn("effects", async move { effects.stop().await });
        let interruptions = Rc::clone(&self.interruptions);
        let interruptions_stopped =
            trace.spawn("interruptions", async move { interruptions.stop().await });
        let ladder = Rc::clone(&self.ladder);
        let ladder_stopped = trace.spawn("ladder", async move { ladder.stop().await });
        let routine_watch_stopped = self
            .routine_watch
            .clone()
            .map(|watch| trace.spawn("routine watch", async move { watch.stop().await }));
        let tokens = Rc::clone(&self.tokens);
        let tokens_stopped = trace.spawn("tokens", async move { tokens.stop().await });
        let exchanges = Rc::clone(&self.exchanges);
        let exchange_stopped = trace.spawn("exchanges", async move {
            for exchange in exchanges.iter() {
                exchange.stop().await;
            }
        });
        let briefs = Rc::clone(&self.briefs);
        let briefs_stopped = trace.spawn("briefs", async move { briefs.stop().await });
        let reviews_stopped = self
            .review_loop
            .clone()
            .map(|reviews| trace.spawn("reviews", async move { reviews.stop().await }));
        let linear_stopped = self
            .linear
            .clone()
            .map(|linear| trace.spawn("linear", async move { linear.stop().await }));
        let prs_stopped = self
            .prs
            .clone()
            .map(|prs| trace.spawn("prs", async move { prs.stop().await }));
        let slack_stopped = self
            .slack
            .clone()
            .map(|slack| trace.spawn("slack", async move { slack.stop().await }));
        let automations = Rc::clone(&self.automations);
        let automations_stopped =
            trace.spawn("automations", async move { automations.stop().await });
        let event_router = Rc::clone(&self.event_router);
        let router_stopped = trace.spawn("event router", async move { event_router.stop().await });
        let ahead = Rc::clone(&self.ahead);
        let ahead_stopped = trace.spawn("ahead", async move { ahead.stop().await });
        let decider = Rc::clone(&self.decider);
        let decider_stopped = trace.spawn("decider", async move { decider.stop().await });
        let threads = Rc::clone(&self.threads);
        let threads_stopped = trace.spawn("threads", async move { threads.stop().await });
        let jobs = Rc::clone(&self.jobs);
        let jobs_stopped = trace.spawn("jobs", async move { jobs.stop().await });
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
            .step("running runs", async {
                for entry in &entries {
                    entry.done.wait().await;
                }
            })
            .await;
        let steps = [
            ("ticks", Some(ticks_stopped)),
            ("callees", Some(callees_stopped)),
            ("effects", Some(effects_stopped)),
            ("interruptions", Some(interruptions_stopped)),
            ("ladder", Some(ladder_stopped)),
            ("tokens", Some(tokens_stopped)),
            ("exchanges", Some(exchange_stopped)),
            ("briefs", Some(briefs_stopped)),
            ("decider", Some(decider_stopped)),
            ("event router", Some(router_stopped)),
            ("automations", Some(automations_stopped)),
            ("ahead", Some(ahead_stopped)),
            ("reviews", reviews_stopped),
            ("linear", linear_stopped),
            ("prs", prs_stopped),
            ("slack", slack_stopped),
            ("routine watch", routine_watch_stopped),
            ("threads", Some(threads_stopped)),
            ("jobs", Some(jobs_stopped)),
        ];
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
                    let storage = Storage::open(&path).unwrap();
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
                let storage = Rc::new(Storage::open(dir.path().join("fleet.sqlite")).unwrap());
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
        let storage = Storage::open(dir.path().join("fleet.sqlite")).expect("open");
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
