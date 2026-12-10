//! macOS LaunchAgent setup, health checks and rollback.

use super::herdr_pack::detect;
use super::setup::{
    ActivationFiles, COMMAND_TIMEOUT_MS, Outcome, PER_SHELL, SYSTEM_PATH, ServiceError,
    ServiceOptions, agent_files, args, find, fs_fail, has_agents, is_executable, load, lock,
    refuse, serving_pid, setup_node, starter_toml, write_absent, write_text,
};
use crate::config::schema::FleetConfig;
use crate::harness::run::read_command;
use crate::json::js_number;
use crate::paths::LABEL;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::time::sleep;

const SETTLE_POLL_MS: u64 = 100;
const HEALTH_POLL_MS: u64 = 100;

fn installed_node(previous_plist: &str) -> Option<PathBuf> {
    let plist = plist::Value::from_reader_xml(previous_plist.as_bytes()).ok()?;
    let env = plist.as_dictionary()?.get("EnvironmentVariables")?;
    let path = env.as_dictionary()?.get("PATH")?.as_string()?;
    let dirs: Vec<_> = std::env::split_paths(path)
        .filter(|dir| dir.is_absolute() && !dir.to_string_lossy().contains(PER_SHELL))
        .collect();
    find("node", &dirs)
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn string(value: &str) -> String {
    format!("<string>{}</string>", xml(value))
}

pub struct PlistInput<'a> {
    pub label: &'a str,
    pub root: &'a Path,
    pub log: &'a Path,
    pub env: &'a [(String, String)],
}

/// The path the plist names as the daemon: `<root>/bin/fleet-daemon`.
fn daemon_bin(root: &Path) -> String {
    root.join("bin")
        .join("fleet-daemon")
        .to_string_lossy()
        .into_owned()
}

/// Seconds launchd waits after SIGTERM before SIGKILL. The daemon's stop gives
/// its steps 12 s, then writes the clean marker and closes storage (two SQLite
/// busy waits of 2 s at most); 20 s leaves margin so a stop that stays within
/// its steps is not killed and recorded as a crash.
const EXIT_TIMEOUT_SECS: u32 = 20;

/// `bootout` returns once the job is gone, which can take the whole
/// `ExitTimeOut`; it gets that plus a margin.
const BOOTOUT_TIMEOUT_MS: u64 = (EXIT_TIMEOUT_SECS as u64 + 10) * 1000;

pub fn render_plist(input: &PlistInput<'_>) -> String {
    let log = input.log.to_string_lossy();
    let root = input.root.to_string_lossy();
    let mut lines = vec![
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_string(),
        "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">".to_string(),
        "<plist version=\"1.0\">".to_string(),
        "<dict>".to_string(),
        format!("  <key>Label</key>{}", string(input.label)),
        "  <key>ProgramArguments</key>".to_string(),
        "  <array>".to_string(),
        format!("    {}", string(&daemon_bin(input.root))),
        "  </array>".to_string(),
        format!("  <key>WorkingDirectory</key>{}", string(&root)),
        "  <key>EnvironmentVariables</key>".to_string(),
        "  <dict>".to_string(),
    ];
    lines.extend(
        input
            .env
            .iter()
            .map(|(name, value)| format!("    <key>{}</key>{}", xml(name), string(value))),
    );
    lines.extend([
        "  </dict>".to_string(),
        "  <key>ProcessType</key><string>Interactive</string>".to_string(),
        "  <key>RunAtLoad</key><true/>".to_string(),
        "  <key>KeepAlive</key><true/>".to_string(),
        format!("  <key>ExitTimeOut</key><integer>{EXIT_TIMEOUT_SECS}</integer>"),
        format!("  <key>StandardOutPath</key>{}", string(&log)),
        format!("  <key>StandardErrorPath</key>{}", string(&log)),
        "</dict>".to_string(),
        "</plist>".to_string(),
        String::new(),
    ]);
    lines.join("\n")
}

fn agent_path(config: &FleetConfig, node: Option<&Path>) -> String {
    let mut seen = HashSet::new();
    let mut dirs: Vec<String> = Vec::new();
    let from_binaries = config.binaries.entries().into_iter().map(|(_, path)| {
        Path::new(path)
            .parent()
            .map_or_else(|| ".".to_string(), |dir| dir.to_string_lossy().into_owned())
    });
    let node_dir = node
        .and_then(Path::parent)
        .map(|dir| dir.to_string_lossy().into_owned());
    for dir in node_dir
        .into_iter()
        .chain(from_binaries)
        .chain(SYSTEM_PATH.iter().map(|dir| (*dir).to_string()))
    {
        if seen.insert(dir.clone()) {
            dirs.push(dir);
        }
    }
    dirs.join(":")
}

struct Where {
    agents: PathBuf,
    plist: PathBuf,
    logs: PathBuf,
    log: PathBuf,
    target: String,
}

/// The watchdog's log under `home`, the one its printed launchd plist writes.
pub fn watchdog_log(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Logs")
        .join("fleet")
        .join("watchdog.log")
}

/// The daemon's log under `home`, the one the launchd plist writes.
pub fn daemon_log(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Logs")
        .join("fleet")
        .join("daemon.log")
}

fn paths(options: &ServiceOptions) -> Where {
    let agents = options.home.join("Library").join("LaunchAgents");
    let logs = options.home.join("Library").join("Logs").join("fleet");
    Where {
        plist: agents.join(format!("{}.plist", options.label)),
        log: daemon_log(&options.home),
        target: format!("gui/{}/{}", options.uid, options.label),
        agents,
        logs,
    }
}

async fn launchctl(options: &ServiceOptions, call: &[&str]) -> Outcome<String> {
    let timeout_ms = if call[0] == "bootout" {
        BOOTOUT_TIMEOUT_MS
    } else {
        COMMAND_TIMEOUT_MS
    };
    read_command(&options.launchctl, &args(call), timeout_ms, None)
        .await
        .map_err(|error| {
            ServiceError::Setup(format!("fleet setup: launchctl {}: {error}", call[0]))
        })
}

struct Loaded {
    loaded: bool,
    pid: Option<u64>,
}

/// The pid of the first `\tpid = <digits>` line of `launchctl print`.
pub(crate) fn printed_pid(printed: &str) -> Option<u64> {
    printed
        .split(['\n', '\r'])
        .find_map(|line| line.strip_prefix("\tpid = "))
        .and_then(|digits| {
            (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| digits.parse().ok())
                .flatten()
        })
}

async fn loaded_pid(options: &ServiceOptions) -> Outcome<Loaded> {
    let target = paths(options).target;
    match read_command(
        &options.launchctl,
        &args(&["print", &target]),
        COMMAND_TIMEOUT_MS,
        None,
    )
    .await
    {
        Ok(printed) => Ok(Loaded {
            loaded: true,
            pid: printed_pid(&printed),
        }),
        Err(error) if error.contains("Could not find service") => Ok(Loaded {
            loaded: false,
            pid: None,
        }),
        Err(error) => refuse(format!("fleet setup: launchctl print: {error}")),
    }
}

async fn stop(options: &ServiceOptions) -> Outcome<()> {
    let target = paths(options).target;
    let failure = launchctl(options, &["bootout", &target]).await.err();
    let deadline = Instant::now() + Duration::from_millis(options.settle_ms);
    while loaded_pid(options).await?.loaded {
        if let Some(failure) = failure {
            return Err(failure);
        }
        if Instant::now() >= deadline {
            return refuse(format!(
                "fleet setup: {target} is still loaded {} ms after bootout",
                options.settle_ms
            ));
        }
        sleep(Duration::from_millis(SETTLE_POLL_MS)).await;
    }
    options.say(&format!("stopped {target}"));
    Ok(())
}

async fn stop_if_loaded(options: &ServiceOptions) -> Outcome<()> {
    if loaded_pid(options).await?.loaded {
        stop(options).await?;
    }
    Ok(())
}

/// Wait until the socket answers `status` with the LaunchAgent's PID.
async fn answers(options: &ServiceOptions, socket: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_millis(options.health_ms);
    loop {
        let reported = serving_pid(socket)
            .ok()
            .flatten()
            .and_then(|pid| pid.as_u64());
        if let Some(pid) = reported
            && loaded_pid(options)
                .await
                .is_ok_and(|service| service.pid == Some(pid))
        {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        sleep(Duration::from_millis(HEALTH_POLL_MS)).await;
    }
}

/// A missing executable would fail on restart.
fn missing_program_path(plist: &str) -> Option<String> {
    let plist = plist::Value::from_reader_xml(plist.as_bytes()).ok()?;
    let dict = plist.as_dictionary()?;
    let executable = dict
        .get("Program")
        .or_else(|| {
            dict.get("ProgramArguments")
                .and_then(plist::Value::as_array)
                .and_then(|arguments| arguments.first())
        })?
        .as_string()?;
    (executable.starts_with('/') && !Path::new(executable).exists()).then(|| executable.to_owned())
}

fn remove_plist(path: &Path) -> Outcome<()> {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != ErrorKind::NotFound
    {
        return refuse(format!(
            "fleet setup: cannot remove {}: {error}",
            path.display()
        ));
    }
    Ok(())
}

async fn remove_agent(options: &ServiceOptions) -> Outcome<()> {
    stop_if_loaded(options).await?;
    remove_plist(&paths(options).plist)
}

fn restore_plist(options: &ServiceOptions, path: &Path, previous: Option<&str>) -> Outcome<()> {
    let Some(previous) = previous else {
        return remove_plist(path);
    };
    write_text(path, previous)?;
    options.say(&format!("restored {}", path.display()));
    Ok(())
}

fn read_plist(path: &Path) -> Outcome<Option<String>> {
    match fs::read_to_string(path) {
        Ok(plist) => Ok(Some(plist)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(fs_fail(&error, "open", path)),
    }
}

fn valid_agent_plist(text: &str, label: &str) -> bool {
    // The plist value reader can finish before reading the closing XML wrapper.
    let has_closing_tag = text
        .match_indices("</plist")
        .any(|(start, prefix)| text[start + prefix.len()..].trim_start().starts_with('>'));
    if !has_closing_tag {
        return false;
    }
    let mut events = plist::stream::XmlReader::new(text.as_bytes());
    let Ok(plist::Value::Dictionary(dict)) = plist::Value::from_events(&mut events) else {
        return false;
    };
    if events.next().is_some() || dict.get("Label").and_then(plist::Value::as_string) != Some(label)
    {
        return false;
    }
    let arguments = match dict.get("ProgramArguments") {
        Some(plist::Value::Array(args)) if args.iter().all(|arg| arg.as_string().is_some()) => {
            args.first().and_then(plist::Value::as_string)
        }
        Some(_) => return false,
        None => None,
    };
    let program = match dict.get("Program") {
        Some(value) => value.as_string(),
        None => arguments,
    };
    program.is_some_and(|path| !path.is_empty())
}

fn recoverable_plist(path: &Path, label: &str, loaded: bool) -> Outcome<Option<String>> {
    let plist = read_plist(path)?;
    if loaded {
        let Some(text) = plist.as_deref().filter(|text| !text.trim().is_empty()) else {
            return refuse(format!(
                "fleet setup: cannot replace the loaded agent because there is no plist to restore at {}",
                path.display()
            ));
        };
        if !valid_agent_plist(text, label) {
            return refuse(format!(
                "fleet setup: cannot replace the loaded agent because {} is not a valid LaunchAgent plist",
                path.display()
            ));
        }
    }
    Ok(plist)
}

/// Put the previous plist back (or remove the new one) and start the
/// previous agent again when it was loaded. Returns what happened, for the
/// refusal.
async fn restore(
    options: &ServiceOptions,
    previous: Option<&str>,
    was_loaded: bool,
    rollback: Option<&mut ActivationRollback>,
) -> Outcome<String> {
    let where_ = paths(options);
    if let Some(rollback) = &rollback {
        rollback.files.restore_snapshot(options)?;
    }
    restore_plist(options, &where_.plist, previous).map_err(|error| {
        ServiceError::Other(format!("cannot restore the previous plist: {error}"))
    })?;
    let Some(previous) = previous else {
        return Ok("removed the new plist".to_string());
    };
    if !was_loaded {
        return Ok("restored the previous plist, not loaded before".to_string());
    }
    if let Some(gone) = missing_program_path(previous) {
        return Ok(format!(
            "restored the previous plist; not started: {gone} is gone"
        ));
    }
    if let Some(rollback) = rollback {
        rollback.restoring_agent = true;
        rollback.save(options)?;
    }
    let plist = where_.plist.to_string_lossy().into_owned();
    match launchctl(
        options,
        &["bootstrap", &format!("gui/{}", options.uid), &plist],
    )
    .await
    {
        Ok(_) => {
            let socket = options.data_dir.join("fleet.sock");
            if answers(options, &socket).await {
                Ok(
                    "restored the previous plist and started it again; it answers status"
                        .to_string(),
                )
            } else {
                Ok(format!(
                    "restored the previous plist and started it again, but it did not answer status within {} ms; if this version migrated the database, the previous one refuses it, and the copies from before each migration are in {} (see docs/operations.md)",
                    options.health_ms,
                    options.data_dir.join("backups").display()
                ))
            }
        }
        Err(error) => Err(ServiceError::Other(format!(
            "restored the previous plist; cannot start it again: {error}"
        ))),
    }
}

/// The installation to restore if activation is interrupted or rollback cannot finish.
#[derive(Deserialize, Serialize)]
pub(super) struct ActivationRollback {
    pub(super) files: ActivationFiles,
    label: String,
    #[serde(with = "super::setup::journal_path")]
    home: PathBuf,
    uid: u32,
    setup_due: bool,
    plist: Option<String>,
    was_loaded: bool,
    previous_pid: Option<u64>,
    launchd_started: bool,
    restoring_agent: bool,
    #[serde(default)]
    removal_requested: bool,
}

impl ActivationRollback {
    fn path(options: &ServiceOptions) -> PathBuf {
        options.data_dir.join(".activation-rollback.json")
    }

    fn belongs_to(&self, options: &ServiceOptions) -> bool {
        self.label == options.label && self.home == options.home && self.uid == options.uid
    }

    fn load(options: &ServiceOptions) -> Outcome<Option<Self>> {
        let path = Self::path(options);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| {
                ServiceError::Other(format!("cannot read {}: {error}", path.display()))
            }),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(fs_fail(&error, "open", &path)),
        }
    }

    pub(super) async fn finish_pending(options: &ServiceOptions) -> Outcome<bool> {
        let Some(mut rollback) = Self::load(options)? else {
            return Ok(false);
        };
        let retry_setup =
            rollback.setup_due && !rollback.removal_requested && rollback.belongs_to(options);
        let mut previous_options = options.clone();
        previous_options.label = rollback.label.clone();
        previous_options.home = rollback.home.clone();
        previous_options.uid = rollback.uid;
        rollback.resume(&previous_options).await?;
        Self::clear(options)?;
        Ok(retry_setup)
    }

    pub(super) async fn record(
        options: &ServiceOptions,
        files: ActivationFiles,
        setup_due: bool,
    ) -> Outcome<Self> {
        let (plist, was_loaded, previous_pid) = if setup_due {
            let service = loaded_pid(options).await?;
            (
                recoverable_plist(&paths(options).plist, &options.label, service.loaded)?,
                service.loaded,
                service.pid,
            )
        } else {
            (None, false, None)
        };
        let rollback = Self {
            files,
            label: options.label.clone(),
            home: options.home.clone(),
            uid: options.uid,
            setup_due,
            plist,
            was_loaded,
            previous_pid,
            launchd_started: false,
            restoring_agent: false,
            removal_requested: false,
        };
        rollback.save(options)?;
        Ok(rollback)
    }

    fn save(&self, options: &ServiceOptions) -> Outcome<()> {
        let path = Self::path(options);
        let temp = path.with_extension(format!("tmp-{}", std::process::id()));
        let bytes =
            serde_json::to_vec(self).map_err(|error| ServiceError::Other(error.to_string()))?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|error| fs_fail(&error, "open", &temp))?;
        let result = file
            .write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| fs_fail(&error, "write", &temp))
            .and_then(|()| {
                fs::rename(&temp, &path).map_err(|error| fs_fail(&error, "rename", &path))
            });
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    pub(super) fn begin_mod_update(&mut self, options: &ServiceOptions) -> Outcome<()> {
        self.files.mod_started = true;
        if let Err(error) = self.save(options) {
            self.files.mod_started = false;
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn clear(options: &ServiceOptions) -> Outcome<()> {
        let path = Self::path(options);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(fs_fail(&error, "unlink", &path)),
        }
    }

    async fn resume(&mut self, options: &ServiceOptions) -> Outcome<()> {
        if self.removal_requested {
            remove_agent(options).await?;
            return self.files.restore(options);
        }
        if !self.launchd_started {
            return self.files.restore(options);
        }
        let current = loaded_pid(options).await?;
        let plist = paths(options).plist;
        if self.restoring_agent && current.loaded && read_plist(&plist)? == self.plist {
            return self.files.restore(options);
        }
        if current.pid.is_some() && current.pid == self.previous_pid {
            if read_plist(&plist)? != self.plist {
                restore_plist(options, &plist, self.plist.as_deref())?;
            }
            return self.files.restore(options);
        }
        if current.loaded {
            stop(options).await?;
        }
        let previous = self.plist.clone();
        restore(options, previous.as_deref(), self.was_loaded, Some(self)).await?;
        self.files.restore(options)
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum RollbackStatus {
    Complete,
    RestorePending,
    StopPending,
}

pub(super) struct SetupFailure {
    pub(super) error: ServiceError,
    pub(super) rollback: RollbackStatus,
}

impl SetupFailure {
    fn after_restore<T>(error: ServiceError, result: Outcome<T>) -> Self {
        match result {
            Ok(_) => error.into(),
            Err(restore_error) => Self {
                error: ServiceError::Setup(format!(
                    "{error}; cannot complete rollback: {restore_error}"
                )),
                rollback: RollbackStatus::RestorePending,
            },
        }
    }
}

impl From<ServiceError> for SetupFailure {
    fn from(error: ServiceError) -> Self {
        Self {
            error,
            rollback: RollbackStatus::Complete,
        }
    }
}

pub async fn setup(options: &ServiceOptions) -> Outcome<()> {
    let _unlock = lock(&options.data_dir)?;
    ActivationRollback::finish_pending(options).await?;
    setup_agent(options, None)
        .await
        .map_err(|failure| failure.error)
}

pub(super) async fn setup_agent(
    options: &ServiceOptions,
    mut rollback: Option<&mut ActivationRollback>,
) -> Result<(), SetupFailure> {
    let where_ = paths(options);
    let socket = options.data_dir.join("fleet.sock");
    let service = loaded_pid(options).await?;
    let serving = serving_pid(&socket)?;
    if let Some(serving) = &serving
        && serving.as_f64() != service.pid.map(|pid| pid as f64)
    {
        return Err(ServiceError::Setup(format!(
            "fleet setup: a fleet daemon outside launchd already serves {} (pid {}); stop it first",
            socket.display(),
            js_number(serving.as_f64().unwrap_or(f64::NAN))
        ))
        .into());
    }
    let toml = options.config_dir.join("fleet.toml");
    if !toml.exists() {
        let binaries = detect(options)?;
        if !binaries.iter().any(|(name, _)| name == "herdr") {
            options.say("fleet setup: herdr not found; runtime = \"hc\"");
        }
        write_absent(
            &toml,
            &starter_toml(&options.timezone, &binaries, &options.env),
            options,
        )?;
    }
    let mut loaded = load(&options.config_dir)?;
    if !has_agents(&options.config_dir) {
        if loaded.binaries.claude.is_some() {
            for (file, text) in agent_files() {
                write_absent(
                    &options.config_dir.join("agents").join(file),
                    &text,
                    options,
                )?;
            }
            loaded = load(&options.config_dir)?;
        } else {
            options.say("no agent files written (claude not found)");
        }
    }
    for dir in [&where_.agents, &where_.logs] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|error| fs_fail(&error, "mkdir", dir))?;
    }
    let previous = recoverable_plist(&where_.plist, &options.label, service.loaded)?;
    let node = loaded
        .binaries
        .node
        .as_deref()
        .and_then(|legacy| {
            let path = Path::new(legacy);
            (path.is_absolute() && !legacy.contains(PER_SHELL) && is_executable(path))
                .then(|| path.to_path_buf())
        })
        .or_else(|| previous.as_deref().and_then(installed_node))
        .or_else(|| setup_node(options));
    let env = vec![
        ("PATH".to_string(), agent_path(&loaded, node.as_deref())),
        (
            "FLEET_CONFIG_DIR".to_string(),
            options.config_dir.to_string_lossy().into_owned(),
        ),
        (
            "FLEET_DATA_DIR".to_string(),
            options.data_dir.to_string_lossy().into_owned(),
        ),
    ];
    if let Some(rollback) = rollback.as_deref_mut() {
        rollback.launchd_started = true;
        rollback.plist.clone_from(&previous);
        rollback.was_loaded = service.loaded;
        rollback.previous_pid = service.pid;
        rollback.save(options)?;
    }
    if let Err(error) = write_text(
        &where_.plist,
        &render_plist(&PlistInput {
            label: &options.label,
            root: &options.root,
            log: &where_.log,
            env: &env,
        }),
    ) {
        return Err(SetupFailure::after_restore(
            error,
            restore_plist(options, &where_.plist, previous.as_deref()),
        ));
    }
    options.say(&format!("wrote {}", where_.plist.display()));
    if service.loaded
        && let Err(error) = stop(options).await
    {
        let mut failure = SetupFailure::after_restore(
            error,
            restore_plist(options, &where_.plist, previous.as_deref()),
        );
        failure.rollback = RollbackStatus::RestorePending;
        return Err(failure);
    }
    // After bootout, a reused PID must never be accepted as the previous agent.
    if let Some(journal) = rollback.as_deref_mut()
        && journal.previous_pid.take().is_some()
        && let Err(error) = journal.save(options)
    {
        return Err(SetupFailure::after_restore(
            error,
            restore(options, previous.as_deref(), service.loaded, rollback).await,
        ));
    }
    let plist = where_.plist.to_string_lossy().into_owned();
    if let Err(error) = launchctl(
        options,
        &["bootstrap", &format!("gui/{}", options.uid), &plist],
    )
    .await
    {
        if let Err(stop_error) = stop_if_loaded(options).await {
            return Err(SetupFailure {
                error: ServiceError::Setup(format!(
                    "{error}; cannot stop the new agent: {stop_error}"
                )),
                rollback: RollbackStatus::StopPending,
            });
        }
        return Err(SetupFailure::after_restore(
            error,
            restore(options, previous.as_deref(), service.loaded, rollback).await,
        ));
    }
    if !answers(options, &socket).await {
        let (outcome, rollback) = match stop(options).await {
            Ok(()) => match restore(options, previous.as_deref(), service.loaded, rollback).await {
                Ok(outcome) => (outcome, RollbackStatus::Complete),
                Err(error) => (error.to_string(), RollbackStatus::RestorePending),
            },
            Err(error) => (
                format!("cannot stop the new agent: {error}"),
                RollbackStatus::StopPending,
            ),
        };
        return Err(SetupFailure {
            error: ServiceError::Setup(format!(
                "fleet setup: the daemon did not answer status on {} within {} ms; {outcome}; see {}",
                socket.display(),
                options.health_ms,
                where_.log.display()
            )),
            rollback,
        });
    }
    options.say(&format!(
        "fleet setup: {} started; log {}",
        options.label,
        where_.log.display()
    ));
    Ok(())
}

pub(super) fn installed_plist(options: &ServiceOptions) -> String {
    fs::read_to_string(paths(options).plist).unwrap_or_default()
}

pub(super) fn uses_daemon(plist: &str, root: &Path) -> bool {
    plist.contains(&string(&daemon_bin(root)))
}

fn agent_is_healthy(options: &ServiceOptions, service: &Loaded) -> Outcome<bool> {
    let Some(pid) = service.pid else {
        return Ok(false);
    };
    let socket = options.data_dir.join("fleet.sock");
    Ok(serving_pid(&socket)?.and_then(|value| value.as_u64()) == Some(pid))
}

pub(super) async fn due(options: &ServiceOptions, real: &Path) -> Outcome<bool> {
    let plist = paths(options).plist;
    if !plist.exists() {
        return Ok(false);
    }
    let text = fs::read_to_string(&plist).map_err(|error| fs_fail(&error, "open", &plist))?;
    if !uses_daemon(&text, real) {
        return Ok(true);
    }
    Ok(!agent_is_healthy(options, &loaded_pid(options).await?)?)
}

/// The options of the watchdog job that sits beside the daemon's agent.
fn watchdog_job(options: &ServiceOptions) -> ServiceOptions {
    let mut job = options.clone();
    job.label = format!("{}.watchdog", options.label);
    job
}

/// Brings the watchdog job in line with `[superagent.watchdog] enabled`, after
/// the daemon is up. Enabled: installs it on `<root>/bin/fleet watchdog`, and
/// restarts it when its plist changed or on `force`, so a deploy never leaves
/// an old binary running. Disabled: boots the job out and removes its plist
/// (nothing is run when there is none). A failure leaves the daemon as it is;
/// the next activation retries.
pub(super) async fn sync_watchdog(
    options: &ServiceOptions,
    root: &Path,
    force: bool,
) -> Outcome<()> {
    // A rehearsal label (`FLEET_SERVICE_LABEL`) must not install a watchdog that
    // watches and restarts the real daemon.
    if options.label != LABEL || !options.config_dir.join("fleet.toml").exists() {
        return Ok(());
    }
    let job = watchdog_job(options);
    let where_ = paths(&job);
    let config = match load(&options.config_dir) {
        Ok(config) => config,
        // No usable config: the daemon cannot run either, so there is no job to manage.
        Err(error) => {
            options.say(&format!("{error}; the watchdog job was not updated"));
            return Ok(());
        }
    };
    if !config.superagent.watchdog.enabled {
        if where_.plist.exists() {
            remove_agent(&job).await?;
            options.say(&format!("fleet setup: {} removed", job.label));
        }
        return Ok(());
    }
    // After `remove` the daemon is gone and the next activation must not bring
    // the watchdog back for it.
    if !paths(options).plist.exists() {
        return Ok(());
    }
    let binary = root.join("bin").join("fleet");
    if !is_executable(&binary) {
        return refuse(format!(
            "fleet setup: the watchdog is enabled but {} is not executable",
            binary.display()
        ));
    }
    let wanted = crate::watchdog::plist(
        &job.label,
        &binary,
        &options.config_dir,
        &options.data_dir,
        &watchdog_log(&options.home),
        Some(agent_path(&config, None).as_str()),
    );
    let service = loaded_pid(&job).await?;
    // A job loaded from a plist kept elsewhere (the manual install) is taken
    // over by label: nothing at this path is a first install.
    let previous = read_plist(&where_.plist)?;
    if !force && service.loaded && previous.as_deref() == Some(wanted.as_str()) {
        return Ok(());
    }
    // Stop first: a crash after the write must still leave the old job to be replaced.
    if service.loaded {
        stop(&job).await?;
    }
    for dir in [&where_.agents, &where_.logs] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|error| fs_fail(&error, "mkdir", dir))?;
    }
    write_text(&where_.plist, &wanted)?;
    let plist = where_.plist.to_string_lossy().into_owned();
    let domain = format!("gui/{}", job.uid);
    let started = launchctl(&job, &["bootstrap", &domain, &plist]).await;
    if let Err(error) = started {
        let outcome = match stop_if_loaded(&job).await {
            Ok(()) => match restore(&job, previous.as_deref(), service.loaded, None).await {
                Ok(done) => done,
                Err(restore_error) => restore_error.to_string(),
            },
            Err(stop_error) => format!("cannot stop the new job: {stop_error}"),
        };
        let message = format!("{error}; the watchdog job did not start; {outcome}");
        return refuse(message);
    }
    options.say(&format!(
        "fleet setup: {} started; log {}",
        job.label,
        watchdog_log(&options.home).display()
    ));
    Ok(())
}

pub async fn remove(options: &ServiceOptions) -> Outcome<()> {
    let _unlock = lock(&options.data_dir)?;
    // The watchdog goes first: it must not see the daemon go and restart it.
    let job = watchdog_job(options);
    if paths(&job).plist.exists() {
        remove_agent(&job).await?;
    }
    if let Some(mut rollback) =
        ActivationRollback::load(options)?.filter(|rollback| rollback.belongs_to(options))
    {
        rollback.removal_requested = true;
        rollback.save(options)?;
        rollback.resume(options).await?;
        ActivationRollback::clear(options)?;
    } else {
        remove_agent(options).await?;
    }
    options.say(&format!("fleet setup: {} removed", options.label));
    Ok(())
}
