//! The service manager of the host: launchd, or the user instance of systemd.
//! A value, not a `cfg`, so tests drive both on either OS.

use super::{launchd, systemd};
use crate::harness::run::read_command;
use crate::paths::LABEL;
use crate::peer::native::current_uid;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const COMMAND_TIMEOUT_MS: u64 = 15_000;

/// Seconds the manager waits after SIGTERM before SIGKILL. The daemon's stop gives
/// its steps 12 s, then writes the clean marker and closes storage (two SQLite
/// busy waits of 2 s at most); 20 s leaves margin so a stop that stays within
/// its steps is not killed and recorded as a crash.
pub(super) const EXIT_TIMEOUT_SECS: u32 = 20;

/// A stop returns once the job is gone, which can take the whole
/// `EXIT_TIMEOUT_SECS`; it gets that plus a margin.
const STOP_TIMEOUT_MS: u64 = (EXIT_TIMEOUT_SECS as u64 + 10) * 1000;

/// Each holds the path of its command.
#[derive(Clone)]
pub enum Manager {
    Launchd(String),
    Systemd(String),
}

/// What a job runs, as its plist or unit states it.
pub struct Definition<'a> {
    pub label: &'a str,
    pub root: &'a Path,
    pub working_dir: &'a Path,
    pub log: &'a Path,
    pub env: &'a [(String, String)],
}

#[derive(Default)]
pub(super) struct Loaded {
    pub(super) loaded: bool,
    pub(super) pid: Option<u64>,
    /// Its owner keeps it from starting with their session (systemd only).
    pub(super) disabled: bool,
}

/// The path a definition names as the daemon: `<root>/bin/fleet-daemon`.
pub(super) fn daemon_bin(root: &Path) -> String {
    root.join("bin")
        .join("fleet-daemon")
        .to_string_lossy()
        .into_owned()
}

impl Manager {
    pub fn host() -> Self {
        if cfg!(target_os = "macos") {
            Self::Launchd("/bin/launchctl".to_string())
        } else {
            Self::Systemd("/usr/bin/systemctl".to_string())
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Launchd(_) => "launchd",
            Self::Systemd(_) => "systemd",
        }
    }

    /// What this manager calls the file that defines a job.
    pub(super) fn noun(&self) -> &'static str {
        match self {
            Self::Launchd(_) => "plist",
            Self::Systemd(_) => "unit",
        }
    }

    pub(crate) fn definitions(&self, home: &Path) -> PathBuf {
        match self {
            Self::Launchd(_) => home.join("Library").join("LaunchAgents"),
            Self::Systemd(_) => home.join(".config").join("systemd").join("user"),
        }
    }

    pub(super) fn definition_file(&self, label: &str) -> String {
        match self {
            Self::Launchd(_) => format!("{label}.plist"),
            Self::Systemd(_) => systemd::unit_name(label),
        }
    }

    pub(super) fn logs(&self, home: &Path) -> PathBuf {
        match self {
            Self::Launchd(_) => home.join("Library").join("Logs").join("fleet"),
            Self::Systemd(_) => home.join(".local").join("state").join("fleet"),
        }
    }

    pub(super) fn target(&self, label: &str, uid: u32) -> String {
        match self {
            Self::Launchd(_) => format!("gui/{uid}/{label}"),
            Self::Systemd(_) => systemd::unit_name(label),
        }
    }

    async fn call(&self, call: &[&str], timeout_ms: u64) -> Result<String, String> {
        let (binary, scope) = match self {
            Self::Launchd(binary) => (binary, None),
            Self::Systemd(binary) => (binary, Some("--user")),
        };
        let args: Vec<String> = scope
            .iter()
            .chain(call)
            .map(|arg| (*arg).to_string())
            .collect();
        read_command(binary, &args, timeout_ms, None).await
    }

    /// `call`, whose failure names the command and its verb.
    async fn run(&self, call: &[&str], timeout_ms: u64) -> Result<String, String> {
        let command = match self {
            Self::Launchd(_) => "launchctl",
            Self::Systemd(_) => "systemctl",
        };
        self.call(call, timeout_ms)
            .await
            .map_err(|error| format!("{command} {}: {error}", call[0]))
    }

    pub(super) async fn state(&self, target: &str) -> Result<Loaded, String> {
        match self {
            Self::Launchd(_) => {
                launchd::state(self.run(&["print", target], COMMAND_TIMEOUT_MS).await)
            }
            Self::Systemd(_) => self.shown(target).await.map(|unit| Loaded {
                loaded: !unit.is_down(),
                pid: unit.pid,
                disabled: unit.disabled,
            }),
        }
    }

    /// Whether `label` can name a job of this manager.
    pub(super) fn check_label(&self, label: &str) -> Result<(), String> {
        if matches!(self, Self::Systemd(_)) && !systemd::is_label(label) {
            return Err(format!("{label:?} cannot name a systemd unit"));
        }
        Ok(())
    }

    /// Whether a definition can spell these paths.
    pub(super) fn check_paths(&self, paths: &[&Path]) -> Result<(), String> {
        let odd = paths.iter().find(|path| path.to_str().is_none());
        match (self, odd) {
            (Self::Systemd(_), Some(path)) => Err(format!(
                "a systemd unit cannot hold {}, which is not UTF-8",
                path.display()
            )),
            _ => Ok(()),
        }
    }

    /// Whether the jobs of this label can exist here and are Fleet's to change,
    /// before anything is written: their files, and what systemd runs under their
    /// names, which outlives a file that was moved away.
    pub(super) async fn check(&self, label: &str, home: &Path) -> Result<(), String> {
        let Self::Systemd(_) = self else {
            return Ok(());
        };
        let shown = self
            .run(&["show", "-p", "UnitPath"], COMMAND_TIMEOUT_MS)
            .await
            .map_err(|error| {
                format!("the daemon runs as a systemd user unit here, and this user's systemd does not answer: {error}")
            })?;
        let units = self.definitions(home);
        if !systemd::reads_units_from(&shown, &units) {
            return Err(format!(
                "this user's systemd does not read units from {}",
                units.display()
            ));
        }
        let own = [label.to_string(), format!("{label}{}", systemd::WATCHDOG)]
            .map(|label| systemd::unit_name(&label));
        let files = own.each_ref().map(|unit| units.join(unit));
        if let Some(link) = files.iter().find(|file| file.is_symlink()) {
            return Err(format!(
                "{} is a link; Fleet only changes a unit file of its own there, so remove the link first",
                link.display()
            ));
        }
        let shown = self
            .run(
                &["show", "-p", "FragmentPath", &own[0], &own[1]],
                COMMAND_TIMEOUT_MS,
            )
            .await?;
        if let Some(other) = systemd::other_definition(&shown, &files) {
            return Err(format!(
                "{label:?} already names the systemd unit of {other}, which Fleet did not write"
            ));
        }
        for file in &files {
            let unit = match fs::read_to_string(file) {
                Ok(unit) => unit,
                Err(error)
                    if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                {
                    continue;
                }
                Err(error) => return Err(format!("cannot read {}: {error}", file.display())),
            };
            if !unit.trim().is_empty() && !systemd::is_fleets(&unit, label) {
                return Err(format!(
                    "Fleet did not write {}; stop that service and move the file away first, or check the label {label:?}",
                    file.display()
                ));
            }
        }
        for unit in &own {
            let running = self.shown(unit).await?;
            if !running.is_down() && !running.is_fleets(label) {
                return Err(format!(
                    "{unit} runs a program Fleet did not start; stop it first, or check the label {label:?}"
                ));
            }
        }
        Ok(())
    }

    async fn shown(&self, unit: &str) -> Result<systemd::Shown, String> {
        let shown = self
            .run(
                &[
                    "show",
                    "-p",
                    "ActiveState,MainPID,UnitFileState,Environment",
                    unit,
                ],
                COMMAND_TIMEOUT_MS,
            )
            .await?;
        systemd::Shown::parse(&shown)
            .ok_or_else(|| format!("systemctl show: no state of {unit} in its answer"))
    }

    /// Starts the job its definition file describes.
    pub(super) async fn start(&self, target: &str, uid: u32, file: &Path) -> Result<(), String> {
        match self {
            Self::Launchd(_) => {
                let domain = format!("gui/{uid}");
                self.run(
                    &["bootstrap", &domain, &file.to_string_lossy()],
                    COMMAND_TIMEOUT_MS,
                )
                .await?;
            }
            Self::Systemd(_) => {
                self.run(&["start", target], COMMAND_TIMEOUT_MS).await?;
            }
        }
        Ok(())
    }

    pub(super) fn stop_verb(&self) -> &'static str {
        match self {
            Self::Launchd(_) => "bootout",
            Self::Systemd(_) => "stop",
        }
    }

    pub(super) async fn stop(&self, target: &str) -> Result<(), String> {
        self.run(&[self.stop_verb(), target], STOP_TIMEOUT_MS)
            .await
            .map(|_| ())
    }

    /// systemd reads a definition file on this call only; launchd at bootstrap.
    pub(super) async fn reload(&self) -> Result<(), String> {
        self.systemd_only(&["daemon-reload"]).await
    }

    /// Starts the job with the user's session from now on. launchd does so for
    /// every definition in its folder.
    pub(super) async fn enable(&self, target: &str) -> Result<(), String> {
        self.systemd_only(&["enable", target]).await
    }

    pub(super) async fn disable(&self, target: &str) -> Result<(), String> {
        self.systemd_only(&["disable", target]).await
    }

    async fn systemd_only(&self, call: &[&str]) -> Result<(), String> {
        if let Self::Systemd(_) = self {
            self.run(call, COMMAND_TIMEOUT_MS).await?;
        }
        Ok(())
    }
}

/// The daemon's job as the watchdog sees it: the only one it may query or restart.
pub struct WatchedJob {
    manager: Manager,
    label: String,
}

impl WatchedJob {
    pub fn launchd(launchctl: &str) -> Self {
        Self {
            manager: Manager::Launchd(launchctl.to_string()),
            label: LABEL.to_string(),
        }
    }

    pub fn systemd(systemctl: &str, label: &str) -> Self {
        Self {
            manager: Manager::Systemd(systemctl.to_string()),
            label: label.to_string(),
        }
    }

    /// The job that installed this watchdog. A launchd watchdog exists for the
    /// product label only; a systemd one is told its daemon's label.
    pub fn host() -> Self {
        let manager = Manager::host();
        let label = match manager {
            Manager::Launchd(_) => None,
            Manager::Systemd(_) => service_label(),
        };
        Self {
            manager,
            label: label.unwrap_or_else(|| LABEL.to_string()),
        }
    }

    fn target(&self) -> String {
        self.manager.target(&self.label, current_uid())
    }

    /// Whether the job runs as `pid` on these folders.
    pub(crate) async fn runs(&self, pid: i32, config: &Path, data: &Path) -> bool {
        let target = self.target();
        match &self.manager {
            Manager::Launchd(_) => {
                let printed = self.manager.call(&["print", &target], 5_000).await;
                printed.is_ok_and(|printed| {
                    let folder = |name| launchd::job_environment(&printed, name).map(Path::new);
                    launchd::printed_pid(&printed) == u64::try_from(pid).ok()
                        && folder("FLEET_CONFIG_DIR") == Some(config)
                        && folder("FLEET_DATA_DIR") == Some(data)
                })
            }
            Manager::Systemd(_) => self.manager.shown(&target).await.is_ok_and(|unit| {
                unit.pid == u64::try_from(pid).ok() && unit.uses_folders(config, data)
            }),
        }
    }

    /// Makes sure the daemon that no longer runs starts again. systemd does it
    /// itself after any exit, and a start from here could undo a stop its owner
    /// just made. `config` is `None` in a sweep without a policy file, which
    /// proves nothing about a unit.
    pub async fn start_dead(&self, config: Option<&Path>, data: &Path) -> Result<(), String> {
        let target = self.target();
        match &self.manager {
            Manager::Launchd(_) => self
                .manager
                .call(&["kickstart", &target], 15_000)
                .await
                .map(|_| ()),
            Manager::Systemd(_) => {
                let unit = self.manager.shown(&target).await?;
                if unit.is_down() {
                    return Err(format!("{target} is stopped; start it yourself"));
                }
                if unit.pid.is_some() {
                    return Err(format!("{target} already runs"));
                }
                if !config.is_some_and(|config| unit.uses_folders(config, data)) {
                    return Err(format!("{target} runs another configuration"));
                }
                Ok(())
            }
        }
    }

    /// Kills and starts the daemon again; `runs` must have been checked.
    pub(crate) async fn restart_stalled(&self) -> Result<(), String> {
        let target = self.target();
        match self.manager {
            Manager::Launchd(_) => {
                self.manager
                    .call(&["kickstart", "-k", &target], 15_000)
                    .await
            }
            Manager::Systemd(_) => {
                self.manager
                    .call(
                        &["try-restart", "--job-mode=fail", &target],
                        STOP_TIMEOUT_MS,
                    )
                    .await
            }
        }
        .map(|_| ())
    }
}

fn service_label() -> Option<String> {
    std::env::var("FLEET_SERVICE_LABEL")
        .ok()
        .filter(|label| systemd::is_label(label))
}

/// The job that started this very process, when it can start it again.
pub enum OwnJob {
    Launchd,
    Systemd { manager: Manager, unit: String },
}

impl OwnJob {
    pub fn current() -> Option<Self> {
        let env = |name: &str| std::env::var(name).ok();
        Self::of(Manager::host(), env, service_label())
    }

    fn of(
        manager: Manager,
        env: impl Fn(&str) -> Option<String>,
        label: Option<String>,
    ) -> Option<Self> {
        let is = |name: &str, value: &str| env(name).is_some_and(|found| found == value);
        match manager {
            Manager::Launchd(_) => (is("XPC_SERVICE_NAME", LABEL)
                && std::os::unix::process::parent_id() == 1)
                .then_some(Self::Launchd),
            Manager::Systemd(_) => is("SYSTEMD_EXEC_PID", &std::process::id().to_string())
                .then_some(label)
                .flatten()
                .map(|label| Self::Systemd {
                    unit: systemd::unit_name(&label),
                    manager,
                }),
        }
    }

    /// Asks for an immediate start after this process exits. launchd needs no
    /// request; systemd would wait `RestartSec`, and does if this fails. A stop
    /// its owner asks for meanwhile wins.
    pub async fn start_again(&self) -> Result<(), String> {
        let Self::Systemd { manager, unit } = self else {
            return Ok(());
        };
        manager
            .run(
                &["try-restart", "--no-block", "--job-mode=fail", unit],
                5_000,
            )
            .await
            .map(|_| ())
    }
}

/// What a restart needs, for its refusal.
pub fn own_job_name() -> String {
    if cfg!(target_os = "macos") {
        format!("launchd agent {LABEL}")
    } else {
        format!("systemd unit {}", systemd::unit_name(LABEL))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test(flavor = "current_thread")]
    async fn a_systemd_watchdog_acts_only_on_the_unit_of_its_own_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (systemctl, calls) = (dir.path().join("systemctl"), dir.path().join("calls"));
        let (config, data) = (Path::new("/c"), Path::new("/d"));
        let shows = |active: &str, pid: i32, config: &str| {
            let body = format!(
                "#!/bin/sh\nif [ \"$2\" = show ]; then\nprintf 'ActiveState={active}\\nMainPID={pid}\\nEnvironment=FLEET_CONFIG_DIR={config} FLEET_DATA_DIR=/d\\n'\nelse echo \"$*\" >> '{}'; fi\n",
                calls.display()
            );
            fs::write(&systemctl, body).unwrap();
            fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o700)).unwrap();
        };
        let job = WatchedJob::systemd(systemctl.to_str().unwrap(), "x");

        shows("active", 42, "/c");
        assert!(job.runs(42, config, data).await);
        assert!(!job.runs(43, config, data).await);
        assert!(!job.runs(42, config, Path::new("/other")).await);
        let error = job.start_dead(Some(config), data).await.unwrap_err();
        assert_eq!(error, "x.service already runs");

        for stopped in ["inactive", "failed"] {
            shows(stopped, 0, "/c");
            let error = job.start_dead(Some(config), data).await.unwrap_err();
            assert_eq!(error, "x.service is stopped; start it yourself");
        }

        shows("activating", 0, "/other");
        for own in [Some(config), None] {
            let error = job.start_dead(own, data).await.unwrap_err();
            assert_eq!(error, "x.service runs another configuration");
        }
        shows("activating", 0, "/c");
        job.start_dead(Some(config), data).await.unwrap();
        assert!(!calls.exists(), "systemd starts it again itself");

        job.restart_stalled().await.unwrap();
        assert_eq!(
            fs::read_to_string(&calls).unwrap(),
            "--user try-restart --job-mode=fail x.service\n"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_daemon_started_by_its_unit_asks_systemd_for_an_immediate_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (systemctl, calls) = (dir.path().join("systemctl"), dir.path().join("calls"));
        let body = format!("#!/bin/sh\necho \"$*\" >> '{}'\n", calls.display());
        fs::write(&systemctl, body).unwrap();
        fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o700)).unwrap();
        let own = |pid: Option<u32>, label: Option<&str>| {
            OwnJob::of(
                Manager::Systemd(systemctl.to_str().unwrap().to_string()),
                |name| {
                    (name == "SYSTEMD_EXEC_PID")
                        .then(|| pid.map(|pid| pid.to_string()))
                        .flatten()
                },
                label.map(str::to_string),
            )
        };
        let me = std::process::id();
        for (pid, label) in [
            (None, Some("x")),
            (Some(me + 1), Some("x")),
            (Some(me), None),
        ] {
            assert!(own(pid, label).is_none(), "{pid:?} {label:?}");
        }
        let job = own(Some(me), Some("x")).unwrap();
        job.start_again().await.unwrap();
        assert_eq!(
            fs::read_to_string(&calls).unwrap(),
            "--user try-restart --no-block --job-mode=fail x.service\n"
        );
    }
}
