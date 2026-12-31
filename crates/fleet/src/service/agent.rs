//! Setup, health checks and rollback of the daemon's and the watchdog's jobs.
//! `plist` names the file that defines a job, a unit under systemd.

use super::herdr_pack::detect;
use super::launchd::{self, render_plist};
use super::manager::{Definition, Loaded, Manager};
use super::setup::{
    ActivationFiles, Outcome, PER_SHELL, SYSTEM_PATH, ServiceError, ServiceOptions, agent_files,
    find, fs_fail, has_agents, is_executable, load, lock, refuse, serving_pid, setup_node,
    starter_toml, write_absent, write_text,
};
use super::systemd::{self, render_unit};
use crate::config::schema::FleetConfig;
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

/// The `node` beside which an installed definition put the daemon.
fn installed_node(options: &ServiceOptions, previous: &str) -> Option<PathBuf> {
    let path = match options.manager {
        Manager::Launchd(_) => launchd::search_path(previous),
        Manager::Systemd(_) => systemd::search_path(previous),
    }?;
    let dirs: Vec<_> = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute() && !dir.to_string_lossy().contains(PER_SHELL))
        .collect();
    find("node", &dirs)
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

pub(super) fn resolved(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if !abs
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return abs;
    }
    let mut normalized = PathBuf::new();
    for part in abs.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if let Ok(canon) = fs::canonicalize(&normalized) {
                    normalized = canon;
                }
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    normalized
}

fn job_environment(options: &ServiceOptions, path: String) -> Vec<(String, String)> {
    let mut env = vec![
        ("PATH".to_string(), path),
        (
            "FLEET_CONFIG_DIR".to_string(),
            resolved(&options.config_dir).to_string_lossy().into_owned(),
        ),
        (
            "FLEET_DATA_DIR".to_string(),
            resolved(&options.data_dir).to_string_lossy().into_owned(),
        ),
    ];
    if let Manager::Systemd(_) = options.manager {
        env.push(("FLEET_SERVICE_LABEL".to_string(), options.label.clone()));
    }
    env
}

struct Where {
    agents: PathBuf,
    plist: PathBuf,
    logs: PathBuf,
    log: PathBuf,
    target: String,
}

const DAEMON_LOG: &str = "daemon.log";
const WATCHDOG_LOG: &str = "watchdog.log";

/// The watchdog's log under `home`, the one its printed launchd plist writes.
pub fn watchdog_log(home: &Path) -> PathBuf {
    Manager::host().logs(home).join(WATCHDOG_LOG)
}

/// The daemon's log under `home`, the one its installed job writes.
pub fn daemon_log(home: &Path) -> PathBuf {
    Manager::host().logs(home).join(DAEMON_LOG)
}

fn paths(options: &ServiceOptions) -> Where {
    let manager = &options.manager;
    let agents = manager.definitions(&options.home);
    let logs = manager.logs(&options.home);
    Where {
        plist: agents.join(manager.definition_file(&options.label)),
        log: logs.join(DAEMON_LOG),
        target: manager.target(&options.label, options.uid),
        agents,
        logs,
    }
}

fn manager_fail(error: String) -> ServiceError {
    ServiceError::Setup(format!("fleet setup: {error}"))
}

async fn loaded_pid(options: &ServiceOptions) -> Outcome<Loaded> {
    options
        .manager
        .state(&paths(options).target)
        .await
        .map_err(manager_fail)
}

async fn start(options: &ServiceOptions) -> Outcome<()> {
    let where_ = paths(options);
    options
        .manager
        .start(&where_.target, options.uid, &where_.plist)
        .await
        .map_err(manager_fail)
}

async fn enable(options: &ServiceOptions) -> Outcome<()> {
    options
        .manager
        .enable(&paths(options).target)
        .await
        .map_err(manager_fail)
}

async fn stop(options: &ServiceOptions) -> Outcome<()> {
    let target = paths(options).target;
    let failure = options.manager.stop(&target).await.err();
    let deadline = Instant::now() + Duration::from_millis(options.settle_ms);
    while loaded_pid(options).await?.loaded {
        if let Some(failure) = failure {
            return Err(manager_fail(failure));
        }
        if Instant::now() >= deadline {
            return refuse(format!(
                "fleet setup: {target} is still loaded {} ms after {}",
                options.settle_ms,
                options.manager.stop_verb()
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

/// Wait until the socket answers `status` with the job's PID.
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
fn missing_program_path(options: &ServiceOptions, definition: &str) -> Option<String> {
    let executable = match options.manager {
        Manager::Launchd(_) => launchd::program(definition),
        Manager::Systemd(_) => systemd::program(definition),
    }?;
    (executable.starts_with('/') && !Path::new(&executable).exists()).then_some(executable)
}

/// Whether Fleet may change the jobs of these options, before anything is written.
pub(super) async fn check(options: &ServiceOptions) -> Result<(), String> {
    let manager = &options.manager;
    manager.check_label(&options.label)?;
    manager.check_paths(&[
        &options.root,
        &options.home,
        &options.config_dir,
        &options.data_dir,
    ])?;
    manager.check(&options.label, &options.home).await
}

/// Replaces `path` whole: a write that is cut short leaves what was there.
fn replace_file(path: &Path, bytes: &[u8], mode: u32) -> Outcome<()> {
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&temp)
        .map_err(|error| fs_fail(&error, "open", &temp))?;
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| fs_fail(&error, "write", &temp))
        .and_then(|()| fs::rename(&temp, path).map_err(|error| fs_fail(&error, "rename", path)));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// systemd's file goes in whole: one that is cut short would no longer say that
/// Fleet wrote it.
fn write_definition(options: &ServiceOptions, text: &str) -> Outcome<()> {
    let path = paths(options).plist;
    match options.manager {
        Manager::Launchd(_) => write_text(&path, text),
        Manager::Systemd(_) => replace_file(&path, text.as_bytes(), 0o666),
    }
}

async fn write_plist(options: &ServiceOptions, text: &str) -> Outcome<()> {
    write_definition(options, text)?;
    options.manager.reload().await.map_err(manager_fail)
}

async fn disable(options: &ServiceOptions) -> Outcome<()> {
    options
        .manager
        .disable(&paths(options).target)
        .await
        .map_err(manager_fail)
}

async fn remove_plist(options: &ServiceOptions) -> Outcome<()> {
    let plist = paths(options).plist;
    if let Err(error) = plist.symlink_metadata()
        && error.kind() == ErrorKind::NotFound
    {
        return Ok(());
    }
    disable(options).await?;
    delete_plist(&plist)?;
    options.manager.reload().await.map_err(manager_fail)
}

fn delete_plist(plist: &Path) -> Outcome<()> {
    if let Err(error) = fs::remove_file(plist)
        && error.kind() != ErrorKind::NotFound
    {
        return refuse(format!(
            "fleet setup: cannot remove {}: {error}",
            plist.display()
        ));
    }
    Ok(())
}

/// Under systemd the stop can kill the caller, itself a job of the daemon, so it
/// comes once nothing is left to start the daemon again. The reload comes last:
/// a unit read again without its file forgets to spare the panes.
async fn remove_agent(options: &ServiceOptions) -> Outcome<()> {
    let plist = paths(options).plist;
    if matches!(options.manager, Manager::Systemd(_)) && plist.exists() {
        disable(options).await?;
        delete_plist(&plist)?;
        stop_if_loaded(options).await?;
        return options.manager.reload().await.map_err(manager_fail);
    }
    stop_if_loaded(options).await?;
    remove_plist(options).await
}

/// Whether there was one to remove. Nothing starts a watchdog again but its
/// unit: with the file deleted last, a removal that was cut short is found and
/// finished by the next one.
async fn remove_watchdog(job: &ServiceOptions) -> Outcome<bool> {
    let plist = paths(job).plist;
    if !plist.exists() {
        return Ok(false);
    }
    stop_if_loaded(job).await?;
    remove_plist(job).await?;
    Ok(true)
}

async fn restore_plist(options: &ServiceOptions, previous: Option<&str>) -> Outcome<()> {
    let Some(previous) = previous else {
        return remove_plist(options).await;
    };
    write_plist(options, previous).await?;
    options.say(&format!("restored {}", paths(options).plist.display()));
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

fn recoverable_plist(options: &ServiceOptions, loaded: bool) -> Outcome<Option<String>> {
    let path = paths(options).plist;
    let plist = read_plist(&path)?;
    if loaded {
        let Some(text) = plist.as_deref().filter(|text| !text.trim().is_empty()) else {
            return refuse(format!(
                "fleet setup: cannot replace the loaded agent because there is no {} to restore at {}",
                options.manager.noun(),
                path.display()
            ));
        };
        let (valid, wanted) = match options.manager {
            Manager::Launchd(_) => (
                launchd::valid_agent_plist(text, &options.label),
                "LaunchAgent plist",
            ),
            Manager::Systemd(_) => (systemd::is_valid(text), "systemd unit"),
        };
        if !valid {
            return refuse(format!(
                "fleet setup: cannot replace the loaded agent because {} is not a valid {wanted}",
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
    was: &Loaded,
    rollback: Option<&mut ActivationRollback>,
) -> Outcome<String> {
    let noun = options.manager.noun();
    if let Some(rollback) = &rollback {
        rollback.files.restore_snapshot(options)?;
    }
    restore_plist(options, previous).await.map_err(|error| {
        ServiceError::Other(format!("cannot restore the previous {noun}: {error}"))
    })?;
    let Some(previous) = previous else {
        return Ok(format!("removed the new {noun}"));
    };
    if was.disabled {
        disable(options).await?;
    }
    if !was.loaded {
        return Ok(format!("restored the previous {noun}, not loaded before"));
    }
    if let Some(gone) = missing_program_path(options, previous) {
        return Ok(format!(
            "restored the previous {noun}; not started: {gone} is gone"
        ));
    }
    if let Some(rollback) = rollback {
        rollback.restoring_agent = true;
        rollback.save(options)?;
    }
    match start(options).await {
        Ok(()) => {
            let socket = options.data_dir.join("fleet.sock");
            if answers(options, &socket).await {
                Ok(format!(
                    "restored the previous {noun} and started it again; it answers status"
                ))
            } else {
                Ok(format!(
                    "restored the previous {noun} and started it again, but it did not answer status within {} ms; if this version migrated the database, the previous one refuses it, and the copies from before each migration are in {} (see docs/operations.md)",
                    options.health_ms,
                    options.data_dir.join("backups").display()
                ))
            }
        }
        Err(error) => Err(ServiceError::Other(format!(
            "restored the previous {noun}; cannot start it again: {error}"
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
    #[serde(default)]
    was_disabled: bool,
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
        if rollback.removal_requested || rollback.launchd_started || retry_setup {
            check(&previous_options).await.map_err(manager_fail)?;
        }
        rollback.resume(&previous_options).await?;
        Self::clear(options)?;
        Ok(retry_setup)
    }

    pub(super) async fn record(
        options: &ServiceOptions,
        files: ActivationFiles,
        setup_due: bool,
    ) -> Outcome<Self> {
        let (plist, was) = if setup_due {
            let service = loaded_pid(options).await?;
            (recoverable_plist(options, service.loaded)?, service)
        } else {
            (None, Loaded::default())
        };
        let rollback = Self {
            files,
            label: options.label.clone(),
            home: options.home.clone(),
            uid: options.uid,
            setup_due,
            plist,
            was_loaded: was.loaded,
            was_disabled: was.disabled,
            previous_pid: was.pid,
            launchd_started: false,
            restoring_agent: false,
            removal_requested: false,
        };
        rollback.save(options)?;
        Ok(rollback)
    }

    fn save(&self, options: &ServiceOptions) -> Outcome<()> {
        let bytes =
            serde_json::to_vec(self).map_err(|error| ServiceError::Other(error.to_string()))?;
        replace_file(&Self::path(options), &bytes, 0o600)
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
                restore_plist(options, self.plist.as_deref()).await?;
            }
            return self.files.restore(options);
        }
        if current.loaded {
            stop(options).await?;
        }
        let previous = self.plist.clone();
        let was = Loaded {
            loaded: self.was_loaded,
            pid: None,
            disabled: self.was_disabled,
        };
        restore(options, previous.as_deref(), &was, Some(self)).await?;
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
            "fleet setup: a fleet daemon outside {} already serves {} (pid {}); stop it first",
            options.manager.name(),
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
    let working_dir = resolved(&options.data_dir);
    for dir in [&where_.agents, &where_.logs, &working_dir] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|error| fs_fail(&error, "mkdir", dir))?;
    }
    let previous = recoverable_plist(options, service.loaded)?;
    let node = loaded
        .binaries
        .node
        .as_deref()
        .and_then(|legacy| {
            let path = Path::new(legacy);
            (path.is_absolute() && !legacy.contains(PER_SHELL) && is_executable(path))
                .then(|| path.to_path_buf())
        })
        .or_else(|| {
            previous
                .as_deref()
                .and_then(|previous| installed_node(options, previous))
        })
        .or_else(|| setup_node(options));
    let env = job_environment(options, agent_path(&loaded, node.as_deref()));
    let input = Definition {
        label: &options.label,
        root: &options.root,
        working_dir: &working_dir,
        log: &where_.log,
        env: &env,
    };
    let definition = match options.manager {
        Manager::Launchd(_) => render_plist(&input),
        Manager::Systemd(_) => render_unit(&input).map_err(manager_fail)?,
    };
    if let Some(rollback) = rollback.as_deref_mut() {
        rollback.launchd_started = true;
        rollback.plist.clone_from(&previous);
        rollback.was_loaded = service.loaded;
        rollback.was_disabled = service.disabled;
        rollback.previous_pid = service.pid;
        rollback.save(options)?;
    }
    if let Err(error) = write_plist(options, &definition).await {
        return Err(SetupFailure::after_restore(
            error,
            restore_plist(options, previous.as_deref()).await,
        ));
    }
    options.say(&format!("wrote {}", where_.plist.display()));
    if service.loaded
        && let Err(error) = stop(options).await
    {
        let mut failure =
            SetupFailure::after_restore(error, restore_plist(options, previous.as_deref()).await);
        failure.rollback = RollbackStatus::RestorePending;
        return Err(failure);
    }
    if let Some(journal) = rollback.as_deref_mut()
        && journal.previous_pid.take().is_some()
        && let Err(error) = journal.save(options)
    {
        return Err(SetupFailure::after_restore(
            error,
            restore(options, previous.as_deref(), &service, rollback).await,
        ));
    }
    if let Err(error) = start(options).await {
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
            restore(options, previous.as_deref(), &service, rollback).await,
        ));
    }
    let failure = if answers(options, &socket).await {
        enable(options).await.err().map(|error| error.to_string())
    } else {
        Some(format!(
            "fleet setup: the daemon did not answer status on {} within {} ms",
            socket.display(),
            options.health_ms
        ))
    };
    if let Some(failure) = failure {
        let (outcome, rollback) = match stop(options).await {
            Ok(()) => match restore(options, previous.as_deref(), &service, rollback).await {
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
                "{failure}; {outcome}; see {}",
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

/// Whether a definition is there, even one that cannot be read or is empty.
/// Whether anything is at the place of either definition, a link to nowhere included.
pub(super) fn is_installed(options: &ServiceOptions) -> bool {
    [options, &watchdog_job(options)]
        .map(|job| paths(job).plist.symlink_metadata())
        .iter()
        .any(|found| {
            !found.as_ref().is_err_and(|error| {
                matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
            })
        })
}

pub(super) fn uses_daemon(options: &ServiceOptions, definition: &str, root: &Path) -> bool {
    match options.manager {
        Manager::Launchd(_) => launchd::uses_daemon(definition, root),
        Manager::Systemd(_) => systemd::uses_daemon(definition, root),
    }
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
    if !uses_daemon(options, &text, real) {
        return Ok(true);
    }
    Ok(!agent_is_healthy(options, &loaded_pid(options).await?)?)
}

/// The options of the watchdog job that sits beside the daemon's agent.
fn watchdog_job(options: &ServiceOptions) -> ServiceOptions {
    let mut job = options.clone();
    job.label = format!("{}{}", options.label, systemd::WATCHDOG);
    job
}

/// Brings the watchdog job in line with `[superagent.watchdog] enabled`, after
/// the daemon is up. Enabled: installs it on `<root>/bin/fleet watchdog`, and
/// restarts it when its plist changed or on `force`, so a deploy never leaves
/// an old binary running. Disabled: boots the job out and removes its plist
/// (nothing is run when there is none). A failure leaves the daemon as it is;
/// the next activation retries. Under launchd a rehearsal label installs none: it
/// would watch and restart the real daemon.
pub(super) async fn sync_watchdog(
    options: &ServiceOptions,
    root: &Path,
    force: bool,
) -> Outcome<()> {
    let rehearsal = options.label != LABEL && matches!(options.manager, Manager::Launchd(_));
    if rehearsal || !options.config_dir.join("fleet.toml").exists() {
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
        if remove_watchdog(&job).await? {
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
    let log = where_.logs.join(WATCHDOG_LOG);
    let path = agent_path(&config, None);
    let wanted = match options.manager {
        Manager::Launchd(_) => crate::watchdog::plist(
            &job.label,
            &binary,
            &options.config_dir,
            &options.data_dir,
            &log,
            Some(path.as_str()),
        ),
        Manager::Systemd(_) => systemd::render_service(&systemd::Service {
            description: "Fleet watchdog",
            binary: &binary.to_string_lossy(),
            argument: Some("watchdog"),
            extra: "",
            log: &log,
            env: &job_environment(options, path),
        })
        .map_err(manager_fail)?,
    };
    let service = loaded_pid(&job).await?;
    // A job loaded from a plist kept elsewhere (the manual install) is taken
    // over by label: nothing at this path is a first install.
    let previous = read_plist(&where_.plist)?;
    if !force && service.loaded && !service.disabled && previous.as_deref() == Some(wanted.as_str())
    {
        return Ok(());
    }
    // Stop first: a crash after the write must still leave the old job to be replaced.
    if service.loaded {
        stop(&job).await?;
    }
    let working_dir = resolved(&options.data_dir);
    for dir in [&where_.agents, &where_.logs, &working_dir] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|error| fs_fail(&error, "mkdir", dir))?;
    }
    write_definition(&job, &wanted)?;
    let started = async {
        job.manager.reload().await.map_err(manager_fail)?;
        enable(&job).await?;
        start(&job).await
    };
    if let Err(error) = started.await {
        let outcome = match stop_if_loaded(&job).await {
            Ok(()) => match restore(&job, previous.as_deref(), &service, None).await {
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
        log.display()
    ));
    Ok(())
}

pub async fn remove(options: &ServiceOptions) -> Outcome<()> {
    let _unlock = lock(&options.data_dir)?;
    // The watchdog goes first: it must not see the daemon go and restart it.
    remove_watchdog(&watchdog_job(options)).await?;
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
