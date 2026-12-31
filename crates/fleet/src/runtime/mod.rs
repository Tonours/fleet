//! Data exchanged between Fleet and its pane runtime adapters.

pub mod hc;
pub mod herdr;

use crate::config::schema::{Binaries, FleetConfig, Runtime};
use crate::peer::marks::{JOB_MARK, SESSION_MARK};
use crate::platform::notify::{LEGACY_NOTIFIER, Sender};
use crate::tools::registry::LocalFuture;
use std::fmt;
use std::rc::Rc;

/// What a runtime command never gets. On Linux, the marks of a session or job:
/// the command can start the shared core, whose shells would all carry them.
const NOT_INHERITED: &[&str] = if cfg!(target_os = "linux") {
    &[SESSION_MARK, JOB_MARK]
} else {
    &[]
};

/// Optional test and host overrides passed when constructing a [`PaneRuntime`].
#[derive(Debug, Clone, Default)]
pub struct RuntimeOptions {
    pub herdr_session: Option<String>,
    pub hc_env: Vec<(String, String)>,
    pub notifier: Option<String>,
}

/// Construct the configured pane runtime adapter.
pub fn create(
    config: &FleetConfig,
    options: &RuntimeOptions,
    native_notifier: Option<Sender>,
    health: Option<crate::health::Recorder>,
) -> Rc<dyn PaneRuntime> {
    create_for(
        config.runtime,
        &config.binaries,
        options,
        native_notifier,
        health,
    )
}

pub(crate) fn create_for(
    runtime: Runtime,
    binaries: &Binaries,
    options: &RuntimeOptions,
    native_notifier: Option<Sender>,
    health: Option<crate::health::Recorder>,
) -> Rc<dyn PaneRuntime> {
    match runtime {
        Runtime::Hc => {
            let mut adapter = hc::create_hc(hc::HcOptions {
                health,
                binary: binaries.hc.clone().unwrap_or_default(),
                env: options.hc_env.clone(),
                notifier: options
                    .notifier
                    .clone()
                    .unwrap_or_else(|| LEGACY_NOTIFIER.to_string()),
                app: binaries.herdr_app.clone(),
            });
            if let Some(sender) = native_notifier {
                adapter = adapter.with_native_notifier(sender);
            }
            Rc::new(adapter)
        }
        Runtime::Herdr => {
            let mut adapter = herdr::create_herdr(herdr::HerdrOptions {
                binary: binaries.herdr.clone().unwrap_or_default(),
                session: options
                    .herdr_session
                    .clone()
                    .filter(|name| !name.is_empty()),
                env: Vec::new(),
            });
            if let Some(health) = health {
                adapter = adapter.with_health(health);
            }
            if let Some(sender) = native_notifier {
                adapter = adapter.with_native_notifier(sender);
            }
            Rc::new(adapter)
        }
    }
}

pub const SHELLS: [&str; 12] = [
    "sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "csh", "nu", "xonsh", "pwsh",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStatus {
    Idle,
    Working,
    Blocked,
    Done,
    Unknown,
}

impl AgentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadSource {
    Visible,
    Recent,
    RecentUnwrapped,
}

impl ReadSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Recent => "recent",
            Self::RecentUnwrapped => "recent-unwrapped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadOptions {
    pub source: ReadSource,
    pub lines: u64,
    /// `--format ansi`.
    pub ansi: bool,
}

/// Standard [`RuntimeError::code`] values that the daemon branches on.
pub mod code {
    pub const PANE_BUSY: &str = "agent_pane_busy";
    pub const AGENT_NOT_READY: &str = "agent_not_ready";
    pub const AGENT_NOT_FOUND: &str = "agent_not_found";
    pub const AGENT_EXITED: &str = "agent_exited";
    pub const AGENT_BLOCKED: &str = "agent_blocked";
    pub const PROMPT_STALLED: &str = "agent_prompt_stalled";
    pub const PANE_NOT_FOUND: &str = "pane_not_found";
    pub const TIMEOUT: &str = "timeout";
    pub const NOTIFICATION_NOT_STARTED: &str = "notification_not_started";
    pub const UNSUPPORTED: &str = "unsupported";
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeError {
    pub code: String,
    pub message: String,
}

impl RuntimeError {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }

    pub fn unsupported(runtime: &str, operation: &str) -> Self {
        Self::new(
            code::UNSUPPORTED,
            format!("{runtime} does not support {operation}"),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Identity {
    /// The runtime reports the shell pid of a pane; fleet cross-checks it.
    Reported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Capabilities {
    pub focus: bool,
    pub notify: bool,
    pub metadata: bool,
    pub identity: Identity,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RuntimeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInfo {
    pub name: Option<String>,
    pub status: AgentStatus,
    pub pane_id: String,
    pub workspace_id: String,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneProcess {
    pub pid: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneProcesses {
    pub shell_pid: Option<i64>,
    pub foreground_process_group_id: Option<i64>,
    pub processes: Vec<PaneProcess>,
}

pub struct ReapInventory {
    pub workspaces: Vec<WorkspaceEntry>,
    pub panes: std::collections::HashMap<String, Vec<PaneEntry>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneEntry {
    pub pane_id: String,
    pub tab_id: String,
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceCreated {
    pub workspace_id: String,
    pub tab_id: String,
    pub pane_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub workspace_id: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct AgentStart<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub pane_id: &'a str,
    pub timeout_ms: Option<u64>,
    pub args: &'a [String],
}

#[derive(Debug, Clone, Copy)]
pub struct PromptOptions {
    pub timeout_ms: u64,
    pub wait: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Request,
    Done,
}

#[derive(Debug, Clone)]
pub struct MetadataReport<'a> {
    pub source: &'a str,
    pub seq: i64,
    pub ttl_ms: i64,
    pub agent: &'a str,
    pub display_agent: &'a str,
    pub tokens: &'a [(String, String)],
}

/// A full-list observation; `status: None` means the terminal does not run
/// fleet's agent. Actions must use the fresh get/proof methods instead.
#[derive(Debug, Clone)]
pub struct PaneObservation {
    pub pane_id: String,
    pub shell_pid: Option<i64>,
    pub status: Option<AgentStatus>,
    pub workspace: Option<String>,
    /// When the host created the terminal and last changed its status. A
    /// difference is a change; equal or missing times prove nothing.
    pub created_ms: Option<i64>,
    pub status_ms: Option<i64>,
}

/// Operations Fleet uses to manage panes and communicate with their agents.
pub trait PaneRuntime {
    fn reap_inventory(&self) -> LocalFuture<'_, Result<ReapInventory, RuntimeError>> {
        Box::pin(async move {
            Ok(ReapInventory {
                workspaces: self.workspace_list().await?,
                panes: Default::default(),
            })
        })
    }
    /// The value of `runtime` in `fleet.toml` and of `sessions.runtime`.
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    fn shutdown(&self) -> LocalFuture<'_, ()>;
    fn observe_panes(&self) -> LocalFuture<'_, Result<Option<Vec<PaneObservation>>, RuntimeError>>;
    fn metadata_generation(&self) -> Option<u64>;
    fn observation_generation(&self) -> u64;
    fn invalidate_observations(&self);
    fn untested_version(&self, version: &str) -> Option<String>;
    fn version(&self) -> LocalFuture<'_, Result<String, RuntimeError>>;
    fn server_running(&self) -> LocalFuture<'_, Result<bool, RuntimeError>>;
    fn workspace_create<'a>(
        &'a self,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>>;
    fn tab_create<'a>(
        &'a self,
        workspace_id: &'a str,
        cwd: &'a str,
        label: &'a str,
        env: &'a [(String, String)],
    ) -> LocalFuture<'a, Result<WorkspaceCreated, RuntimeError>>;
    fn workspace_close<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn workspace_list(&self) -> LocalFuture<'_, Result<Vec<WorkspaceEntry>, RuntimeError>>;
    fn pane_list<'a>(
        &'a self,
        workspace_id: &'a str,
    ) -> LocalFuture<'a, Result<Vec<PaneEntry>, RuntimeError>>;
    fn pane_close<'a>(&'a self, pane_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn tab_close<'a>(&'a self, tab_id: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn tab_rename<'a>(
        &'a self,
        tab_id: &'a str,
        label: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
    /// Types `line` in the shell of a pane and runs it, without waiting for it
    /// to end. `agent_pane_busy` while the shell is not ready.
    fn pane_run<'a>(
        &'a self,
        pane_id: &'a str,
        line: &'a str,
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn agent_start<'a>(
        &'a self,
        start: AgentStart<'a>,
    ) -> LocalFuture<'a, Result<AgentInfo, RuntimeError>>;
    fn agent_get<'a>(
        &'a self,
        target: &'a str,
    ) -> LocalFuture<'a, Result<Option<AgentInfo>, RuntimeError>>;
    fn agent_prompt<'a>(
        &'a self,
        target: &'a str,
        prompt: &'a str,
        options: PromptOptions,
    ) -> LocalFuture<'a, Result<AgentStatus, RuntimeError>>;
    /// Whether the runtime said, within `timeout_ms`, that the agent of a pane
    /// stopped working. One that cannot tell says `false` at once.
    fn agent_rest<'a>(
        &'a self,
        _pane_id: &'a str,
        _timeout_ms: u64,
    ) -> LocalFuture<'a, Result<bool, RuntimeError>> {
        Box::pin(async { Ok(false) })
    }
    fn agent_read<'a>(
        &'a self,
        target: &'a str,
        options: ReadOptions,
    ) -> LocalFuture<'a, Result<String, RuntimeError>>;
    fn agent_send_keys<'a>(
        &'a self,
        target: &'a str,
        keys: &'a [String],
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn pane_process_info<'a>(
        &'a self,
        pane_id: &'a str,
    ) -> LocalFuture<'a, Result<PaneProcesses, RuntimeError>>;
    fn notification_show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn notification_show_with_heading<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
        sound: Sound,
        heading: Option<(&'a str, &'a str)>,
        link: Option<&'a str>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn agent_focus<'a>(&'a self, target: &'a str) -> LocalFuture<'a, Result<(), RuntimeError>>;
    fn pane_report_metadata<'a>(
        &'a self,
        pane_id: &'a str,
        report: MetadataReport<'a>,
    ) -> LocalFuture<'a, Result<(), RuntimeError>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    const RECORDS: &str = "FLEET_TEST_RECORDS";
    const NAME: &str =
        "runtime::tests::a_runtime_command_inherits_everything_but_the_marks_of_a_session_or_job";

    /// Runs this same test in a process that carries the marks, which cannot be
    /// set safely in this one.
    #[test]
    fn a_runtime_command_inherits_everything_but_the_marks_of_a_session_or_job() {
        if let Some(records) = std::env::var_os(RECORDS) {
            return run_every_command(Path::new(&records));
        }
        let dir = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env(RECORDS, dir.path())
            .env(SESSION_MARK, OsStr::from_bytes(b"s\xff"))
            .env(JOB_MARK, "j1")
            .env("NOT_UTF8", OsStr::from_bytes(b"\xff"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        for command in ["herdr", "hc", "hc-connect"] {
            let env = std::fs::read(dir.path().join(command)).unwrap();
            let has = |entry: &[u8]| env.split(|byte| *byte == 0).any(|line| line == entry);
            assert!(has(b"NOT_UTF8=\xff"), "{command}");
            let marked = !cfg!(target_os = "linux");
            assert_eq!(has(b"FLEET_SESSION_ID=s\xff"), marked, "{command}");
            assert_eq!(has(b"FLEET_JOB_ID=j1"), marked, "{command}");
        }
    }

    fn run_every_command(records: &Path) {
        let script = |name: &str| {
            let binary = records.join(format!("{name}.sh"));
            let body = format!(
                "#!/bin/sh\nto=\n[ \"$1\" = connect ] && to=-connect\nenv -0 > '{}'\"$to\"\n",
                records.join(name).display()
            );
            std::fs::write(&binary, body).unwrap();
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
            binary.to_string_lossy().into_owned()
        };
        let herdr = herdr::create_herdr(herdr::HerdrOptions {
            binary: script("herdr"),
            ..Default::default()
        });
        let hc = hc::create_hc(hc::HcOptions {
            binary: script("hc"),
            ..Default::default()
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let _ = herdr.version().await;
            let _ = hc.version().await;
            let _ = hc.workspace_list().await;
        });
    }
}
