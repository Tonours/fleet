use super::asks::thread_of_ref;
use super::socket::{CallError, CallResult};
use super::tasks::{Done, spawn_tracked};
use super::threads::ID_CHARS;
pub(crate) use crate::config::schema::valid_resource;
use crate::ids::random_bytes;
use crate::peer::marks::JOB_MARK;
use crate::peer::native::{ProcessInfo, kill};
use crate::storage::db::{NewWake, Storage, StorageError, ThreadState, WakeRuleName};
use crate::time::{iso_string, now_ms};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

pub const MAX_JOB_MS: u64 = 3 * 60 * 60 * 1000;
const TAIL_LINES: usize = 10;
const TAIL_CHARS: usize = 160;
const TAIL_BYTES: u64 = 64 * 1024;
const GROUP_WAIT_MS: u64 = 5000;
const GROUP_POLL_MS: u64 = 10;
/// Until the first cache move, unwind only a marker this attempt created.
pub(super) struct PurgeMarker(Option<(PathBuf, fs::File)>);

impl PurgeMarker {
    pub(super) fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for PurgeMarker {
    fn drop(&mut self) {
        use std::os::unix::fs::MetadataExt;
        if let Some((path, file)) = &self.0
            && let (Ok(saved), Ok(current)) = (file.metadata(), fs::symlink_metadata(path))
            && (saved.dev(), saved.ino()) == (current.dev(), current.ino())
        {
            let _ = fs::remove_file(path);
        }
    }
}

pub struct JobsOptions {
    pub storage: Rc<Storage>,
    pub data_dir: PathBuf,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub wake: Rc<dyn Fn(&str)>,
    pub process_info: Rc<dyn Fn(i32) -> Option<ProcessInfo>>,
    pub max_ms: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    Resolve,
    Stop,
    Killed,
}

enum End {
    Exit(Option<ExitStatus>),
    Timeout,
    Cut(Cut),
}

struct Job {
    id: String,
    thread: String,
    resource: Option<String>,
    command: Vec<String>,
    pid: i32,
    started: Option<f64>,
    started_at_ms: i64,
    log: PathBuf,
    cwd: PathBuf,
    sharing_cache: RefCell<Option<PathBuf>>,
    sharing_active: Cell<bool>,
    sharing_canceled: Arc<AtomicBool>,
    cut: Cell<Option<Cut>>,
    cancel: Notify,
    ended: Done,
}

/// A resource job waiting for the one before it (ADR 0024 benches).
struct Queued {
    id: String,
    thread: String,
    resource: String,
    command: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    queued_at_ms: i64,
}

pub struct Jobs {
    storage: Rc<Storage>,
    jobs_dir: PathBuf,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    wake: Rc<dyn Fn(&str)>,
    process_info: Rc<dyn Fn(i32) -> Option<ProcessInfo>>,
    max_ms: u64,
    running: RefCell<HashMap<String, Rc<Job>>>,
    queued: RefCell<Vec<Queued>>,
    ending: RefCell<Vec<Rc<Job>>>,
    recovered: RefCell<Vec<(PathBuf, i32, Option<PathBuf>)>>,
    rebuilding: RefCell<HashMap<String, String>>,
    /// The resources of jobs that left `running` and whose group is not gone yet.
    closing: RefCell<Vec<String>>,
    stopped: Cell<bool>,
}

pub fn create_jobs(options: JobsOptions) -> Rc<Jobs> {
    Rc::new(Jobs {
        storage: options.storage,
        jobs_dir: options.data_dir.join("jobs"),
        log: options.log,
        on_fatal: options.on_fatal,
        wake: options.wake,
        process_info: options.process_info,
        max_ms: options.max_ms.unwrap_or(MAX_JOB_MS),
        running: RefCell::new(HashMap::new()),
        queued: RefCell::new(Vec::new()),
        ending: RefCell::new(Vec::new()),
        recovered: RefCell::new(Vec::new()),
        rebuilding: RefCell::new(HashMap::new()),
        closing: RefCell::new(Vec::new()),
        stopped: Cell::new(false),
    })
}

fn job_id() -> String {
    let mut id = String::from("j");
    for byte in random_bytes().iter().take(9) {
        id.push(ID_CHARS[usize::from(byte % 32)] as char);
    }
    id
}

fn cut(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn shown(command: &[String]) -> String {
    cut(&command.join(" ").replace('\n', " "), TAIL_CHARS)
}

fn exit_text(status: Option<ExitStatus>) -> String {
    match status {
        Some(status) => match (status.code(), status.signal()) {
            (Some(code), _) => code.to_string(),
            (None, Some(signal)) => format!("signal {signal}"),
            (None, None) => "unknown".to_string(),
        },
        None => "unknown".to_string(),
    }
}

fn limit_text(ms: u64) -> String {
    if ms.is_multiple_of(3_600_000) {
        format!("{} h", ms / 3_600_000)
    } else {
        format!("{} s", ms / 1000)
    }
}

fn group_alive(pid: i32) -> bool {
    !kill(-pid, 0).is_err_and(|error| error.raw_os_error() == Some(libc::ESRCH))
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

fn tail(path: &Path) -> Vec<String> {
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
        return Vec::new();
    };
    let start = length.saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.take(TAIL_BYTES).read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .trim_end()
        .lines()
        .skip(usize::from(start > 0))
        .collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..]
        .iter()
        .map(|line| cut(line, TAIL_CHARS))
        .collect()
}

fn text_list(value: Option<&Value>, what: &str) -> CallResult<Vec<String>> {
    let Some(Value::Array(items)) = value else {
        return Err(CallError::range(format!(
            "{what} must be an array of strings"
        )));
    };
    items
        .iter()
        .map(|item| match item {
            Value::String(text) => Ok(text.clone()),
            _ => Err(CallError::range(format!(
                "{what} must be an array of strings"
            ))),
        })
        .collect()
}

fn open_error(error: &std::io::Error) -> CallError {
    CallError::other(format!("run failed: cannot open the log: {error}"))
}

impl Jobs {
    pub fn run(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        if self.stopped.get() {
            return Err(CallError::refused("run refused: the daemon is stopping"));
        }
        let empty = Map::new();
        let input = match params {
            Some(Value::Object(input)) => input,
            None => &empty,
            Some(_) => return Err(CallError::range("run params must be an object")),
        };
        let Some(Value::String(reference)) = input.get("thread") else {
            return Err(CallError::range("thread must be a string"));
        };
        let thread = thread_of_ref(&self.storage, reference)?;
        if !matches!(
            thread.state,
            ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
        ) {
            return Err(CallError::refused(format!(
                "run refused: thread {} is {}",
                thread.id, thread.state
            )));
        }
        if self.storage.paused()? {
            return Err(CallError::other("the fleet is paused"));
        }
        let command = text_list(input.get("command"), "command")?;
        if command.first().is_none_or(String::is_empty) {
            return Err(CallError::refused("run refused: the command is empty"));
        }
        let resource = match input.get("resource") {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) if valid_resource(name) => Some(name.clone()),
            Some(Value::String(name)) => {
                return Err(CallError::refused(format!(
                    "run refused: invalid resource {name}"
                )));
            }
            Some(_) => return Err(CallError::range("resource must be a string")),
        };
        let Some(Value::String(cwd)) = input.get("cwd") else {
            return Err(CallError::range("cwd must be a string"));
        };
        let Some(Value::Object(sent)) = input.get("env") else {
            return Err(CallError::range("env must be an object of strings"));
        };
        let mut env = Vec::new();
        for (key, value) in sent {
            let Value::String(value) = value else {
                return Err(CallError::range("env must be an object of strings"));
            };
            env.push((key.clone(), value.clone()));
        }
        let folder = fs::canonicalize(&thread.dir).map_err(|error| {
            CallError::refused(format!(
                "run refused: cannot read thread {}'s folder {}: {error}",
                thread.id, thread.dir
            ))
        })?;
        let there = fs::canonicalize(cwd).map_err(|error| {
            CallError::refused(format!("run refused: cannot read {cwd}: {error}"))
        })?;
        if !there.starts_with(&folder) {
            return Err(CallError::refused(format!(
                "run refused: {cwd} is outside thread {}'s folder {}",
                thread.id, thread.dir
            )));
        }
        self.check_sharing(&there)?;
        let Some(resource) = resource else {
            return self.spawn(job_id(), &thread.id, None, command, &there, env);
        };
        let ahead = self.ahead(&resource);
        if ahead == 0 {
            let mut started =
                self.spawn(job_id(), &thread.id, Some(resource), command, &there, env)?;
            started["queued"] = json!(0);
            return Ok(started);
        }
        let id = job_id();
        (self.log)(&format!(
            "job {id} of thread {}: {} queued for {resource}",
            thread.id,
            shown(&command)
        ));
        let recorded = private_dir(&self.jobs_dir).and_then(|()| {
            fs::write(
                self.waiting_record(&id),
                format!("{} {resource}", thread.id),
            )
        });
        if let Err(error) = recorded {
            return Err(CallError::refused(format!(
                "run refused: cannot record job {id}: {error}"
            )));
        }
        self.queued.borrow_mut().push(Queued {
            id: id.clone(),
            thread: thread.id.clone(),
            resource,
            command,
            cwd: there,
            env,
            queued_at_ms: now_ms(),
        });
        Ok(json!({
            "job": id,
            "log": self.jobs_dir.join(format!("{id}.log")).to_string_lossy(),
            "queued": ahead,
        }))
    }

    /// The jobs of `resource` running or waiting.
    fn ahead(&self, resource: &str) -> usize {
        let running = self
            .running
            .borrow()
            .values()
            .filter(|job| job.resource.as_deref() == Some(resource))
            .count();
        let closing = self
            .closing
            .borrow()
            .iter()
            .filter(|name| *name == resource)
            .count();
        let waiting = self
            .queued
            .borrow()
            .iter()
            .filter(|job| job.resource == resource)
            .count();
        running + closing + waiting
    }

    /// Starts, for each resource with no job running, the first job waiting
    /// for it. A paused fleet holds them until `fleet resume`.
    pub fn dispatch(self: &Rc<Self>) {
        loop {
            if self.stopped.get() {
                return;
            }
            match self.storage.paused() {
                Ok(false) => {}
                Ok(true) => return,
                Err(error) => return (self.on_fatal)(&error),
            }
            let next = {
                let running = self.running.borrow();
                let closing = self.closing.borrow();
                let mut queued = self.queued.borrow_mut();
                let free = queued.iter().position(|job| {
                    !closing.contains(&job.resource)
                        && !running
                            .values()
                            .any(|other| other.resource.as_deref() == Some(job.resource.as_str()))
                });
                free.map(|at| queued.remove(at))
            };
            let Some(job) = next else {
                return;
            };
            if let Err(error) = self.start_queued(job) {
                return (self.on_fatal)(&error);
            }
        }
    }

    fn start_queued(self: &Rc<Self>, job: Queued) -> Result<(), StorageError> {
        let live = self.storage.thread(&job.thread)?.is_some_and(|thread| {
            matches!(
                thread.state,
                ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
            )
        });
        if !live {
            let _ = fs::remove_file(self.waiting_record(&job.id));
            (self.log)(&format!(
                "job {} of thread {}: dropped, its thread no longer runs",
                job.id, job.thread
            ));
            return Ok(());
        }
        let command = shown(&job.command);
        let record = self.waiting_record(&job.id);
        let started = match self.spawn(
            job.id.clone(),
            &job.thread,
            Some(job.resource),
            job.command,
            &job.cwd,
            job.env,
        ) {
            Ok(_) => Ok(()),
            Err(error) => self.record_done(
                &job.thread,
                &job.id,
                format!(
                    "job {} (`{command}`) could not start: {}",
                    job.id,
                    error.message()
                ),
            ),
        };
        let _ = fs::remove_file(record);
        started
    }

    pub fn start(
        self: &Rc<Self>,
        thread: &str,
        command: Vec<String>,
        cwd: &Path,
        env: Vec<(String, String)>,
    ) -> CallResult<Value> {
        if self.stopped.get() {
            return Err(CallError::refused("run refused: the daemon is stopping"));
        }
        self.spawn(job_id(), thread, None, command, cwd, env)
    }

    fn spawn(
        self: &Rc<Self>,
        id: String,
        thread: &str,
        resource: Option<String>,
        command: Vec<String>,
        there: &Path,
        env: Vec<(String, String)>,
    ) -> CallResult<Value> {
        let cwd = fs::canonicalize(there).unwrap_or_else(|_| there.to_path_buf());
        self.check_sharing(&cwd)?;
        private_dir(&self.jobs_dir).map_err(|error| {
            CallError::other(format!(
                "run failed: cannot create the jobs folder: {error}"
            ))
        })?;
        let log = self.jobs_dir.join(format!("{id}.log"));
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&log)
            .map_err(|error| open_error(&error))?;
        let errors = file.try_clone().map_err(|error| open_error(&error))?;
        let mut process = tokio::process::Command::new(&command[0]);
        process
            .args(&command[1..])
            .current_dir(there)
            .env_clear()
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::from(file))
            .stderr(Stdio::from(errors))
            .process_group(0);
        if cfg!(target_os = "linux") {
            process.env(JOB_MARK, &id);
        }
        let child = process.spawn().map_err(|error| {
            CallError::refused(format!("run refused: cannot start {}: {error}", command[0]))
        })?;
        let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) else {
            return Err(CallError::other("run failed: the command ended at once"));
        };
        let job = Rc::new(Job {
            id: id.clone(),
            thread: thread.to_string(),
            resource,
            command,
            pid,
            started: (self.process_info)(pid).map(|info| info.started_at_ms),
            started_at_ms: now_ms(),
            log: log.clone(),
            cwd,
            sharing_cache: RefCell::new(None),
            sharing_active: Cell::new(false),
            sharing_canceled: Arc::new(AtomicBool::new(false)),
            cut: Cell::new(None),
            cancel: Notify::new(),
            ended: Done::new(),
        });
        if let Some(started) = job.started {
            let _ = fs::write(self.record(&id), format!("{pid} {started} {}", job.thread));
        }
        self.running
            .borrow_mut()
            .insert(id.clone(), Rc::clone(&job));
        (self.log)(&format!(
            "job {id} of thread {}: {} started in {}",
            thread,
            shown(&job.command),
            there.to_string_lossy()
        ));
        let this = Rc::clone(self);
        spawn_tracked(async move { this.watch(job, child).await });
        Ok(json!({ "job": id, "log": log.to_string_lossy() }))
    }

    fn record(&self, id: &str) -> PathBuf {
        self.jobs_dir.join(format!("{id}.pid"))
    }

    fn waiting_record(&self, id: &str) -> PathBuf {
        self.jobs_dir.join(format!("{id}.waiting"))
    }

    /// Removes the waiting jobs `drop` selects, with their records.
    fn drop_waiting(&self, drop: impl Fn(&Queued) -> bool) -> Vec<Queued> {
        let (dropped, kept) = self.queued.take().into_iter().partition(drop);
        *self.queued.borrow_mut() = kept;
        for job in &dropped {
            let _ = fs::remove_file(self.waiting_record(&job.id));
        }
        dropped
    }

    fn setup_mark(&self, thread: &str) -> PathBuf {
        self.jobs_dir.join(format!("{thread}.setup"))
    }

    pub fn mark_setup(&self, thread: &str) {
        let marked =
            private_dir(&self.jobs_dir).and_then(|()| fs::write(self.setup_mark(thread), ""));
        if let Err(error) = marked {
            (self.log)(&format!(
                "thread {thread}: cannot record that its setup ran: {error}"
            ));
        }
    }

    pub fn set_up(&self, thread: &str) -> bool {
        self.setup_mark(thread).exists()
    }

    fn cache_purge_mark(&self, thread: &str) -> PathBuf {
        self.jobs_dir.join(format!("{thread}.cache-purged"))
    }

    pub(super) async fn mark_cache_purged(&self, thread: &str) -> std::io::Result<PurgeMarker> {
        let dir = self.jobs_dir.clone();
        let marker = self.cache_purge_mark(thread);
        tokio::task::spawn_blocking(move || {
            private_dir(&dir)?;
            let mut options = fs::OpenOptions::new();
            options
                .write(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let mut guard = PurgeMarker(None);
            let existing;
            let file = match options.create_new(true).open(&marker) {
                Ok(file) => &guard.0.insert((marker, file)).1,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    existing = options.create_new(false).open(marker)?;
                    &existing
                }
                Err(error) => return Err(error),
            };
            if !file.metadata()?.is_file() {
                return Err(std::io::Error::other("invalid cache purge marker"));
            }
            file.sync_all()?;
            fs::File::open(dir)?.sync_all()?;
            Ok(guard)
        })
        .await
        .map_err(std::io::Error::other)?
    }

    pub(super) fn needs_cache_setup(&self, thread: &str) -> bool {
        fs::symlink_metadata(self.cache_purge_mark(thread)).is_ok_and(|metadata| metadata.is_file())
    }

    pub(super) fn clear_cache_purge(&self, thread: &str) {
        let _ = fs::remove_file(self.cache_purge_mark(thread));
    }

    pub(super) fn setup_started(&self, thread: &str, result: &Value, cache: Option<PathBuf>) {
        let Some(id) = result["job"].as_str() else {
            return;
        };
        if let Some(job) = self.running.borrow().get(id) {
            *job.sharing_cache.borrow_mut() = cache;
        }
        if self.needs_cache_setup(thread) {
            self.rebuilding
                .borrow_mut()
                .insert(thread.to_string(), id.to_string());
        }
    }

    pub(super) fn cache_setup_running(&self, thread: &str) -> bool {
        self.rebuilding.borrow().contains_key(thread)
    }

    pub(super) fn busy_in(&self, thread: &str, root: &Path) -> bool {
        self.busy_except(thread, root, None)
    }

    fn check_sharing(&self, cwd: &Path) -> CallResult<()> {
        if self.ending.borrow().iter().any(|job| {
            job.sharing_active.get() && (cwd.starts_with(&job.cwd) || job.cwd.starts_with(cwd))
        }) {
            return Err(CallError::refused(
                "run refused: dependency setup is still finishing in this worktree",
            ));
        }
        Ok(())
    }

    fn busy_except(&self, thread: &str, root: &Path, excluded: Option<&str>) -> bool {
        let belongs = |owner: &str, cwd: &Path| {
            owner == thread
                || cwd.starts_with(root)
                || (excluded.is_some() && root.starts_with(cwd))
        };
        let mut ending = self.ending.borrow_mut();
        ending.retain(|job| {
            let live = !job.ended.is_done() || group_alive(job.pid);
            if !live {
                let _ = fs::remove_file(self.record(&job.id));
            }
            live
        });
        let mut recovered = self.recovered.borrow_mut();
        recovered.retain(|(path, pid, _)| {
            let live = group_alive(*pid);
            if !live {
                let _ = fs::remove_file(path);
            }
            live
        });
        self.running
            .borrow()
            .values()
            .chain(ending.iter())
            .any(|job| Some(job.id.as_str()) != excluded && belongs(&job.thread, &job.cwd))
            || self
                .queued
                .borrow()
                .iter()
                .any(|job| Some(job.id.as_str()) != excluded && belongs(&job.thread, &job.cwd))
            || recovered.iter().any(|(_, _, cwd)| {
                cwd.as_ref()
                    .is_none_or(|cwd| cwd.starts_with(root) || root.starts_with(cwd))
            })
    }

    pub fn sweep(self: &Rc<Self>) {
        let Ok(entries) = fs::read_dir(&self.jobs_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "waiting")
            {
                self.sweep_waiting(&path);
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "pid") {
                continue;
            }
            let id = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let leftover = fs::read_to_string(&path).ok().and_then(|text| {
                let mut fields = text.split(' ');
                let pid = fields.next()?.parse::<i32>().ok()?;
                let started = fields.next()?.parse::<f64>().ok()?;
                Some((pid, started, fields.next().map(str::to_string)))
            });
            let mut gone = true;
            if let Some((pid, started, thread)) = leftover {
                let ours = match (self.process_info)(pid) {
                    Some(info) => info.started_at_ms == started,
                    None => kill(-pid, 0).is_ok(),
                };
                if pid > 1 && ours {
                    let _ = kill(-pid, libc::SIGKILL);
                    let _ = kill(pid, libc::SIGKILL);
                    gone = !group_alive(pid);
                    if !gone {
                        let cwd = thread
                            .as_deref()
                            .and_then(|owner| self.storage.thread(owner).ok().flatten())
                            .and_then(|thread| fs::canonicalize(thread.dir).ok());
                        self.recovered.borrow_mut().push((path.clone(), pid, cwd));
                        let path = path.clone();
                        let jobs = Rc::clone(self);
                        spawn_tracked(async move {
                            jobs.group_gone(pid).await;
                            if !group_alive(pid) {
                                jobs.recovered
                                    .borrow_mut()
                                    .retain(|(entry, _, _)| entry != &path);
                                let _ = fs::remove_file(path);
                            }
                        });
                    }
                    (self.log)(&format!(
                        "job {id} outlived its daemon; its processes were killed"
                    ));
                }
                if let Some(thread) = thread {
                    let event = format!(
                        "job {id} ended with the daemon, its result unknown; run it again; log {}",
                        self.jobs_dir.join(format!("{id}.log")).to_string_lossy()
                    );
                    if let Err(error) = self.record_done(&thread, &id, event) {
                        (self.on_fatal)(&error);
                    }
                }
            }
            if gone {
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Wakes the thread of a job that was waiting when the daemon ended.
    fn sweep_waiting(&self, path: &Path) {
        let id = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(path).unwrap_or_default();
        if let Some((thread, resource)) = text.split_once(' ') {
            let event = format!(
                "job {id} waiting for {resource} ended with the daemon before it started; run it again"
            );
            if let Err(error) = self.record_done(thread, &id, event) {
                (self.on_fatal)(&error);
            }
        }
        let _ = fs::remove_file(path);
    }

    pub fn listed(&self, thread: &str) -> Vec<Value> {
        let mut jobs: Vec<(i64, Value)> = self
            .running
            .borrow()
            .values()
            .filter(|job| job.thread == thread)
            .map(|job| {
                let mut listed = json!({
                    "job": job.id,
                    "command": shown(&job.command),
                    "startedAt": iso_string(job.started_at_ms),
                    "log": job.log.to_string_lossy(),
                });
                if let Some(resource) = &job.resource {
                    listed["resource"] = json!(resource);
                }
                (job.started_at_ms, listed)
            })
            .collect();
        jobs.extend(
            self.queued
                .borrow()
                .iter()
                .filter(|job| job.thread == thread)
                .map(|job| {
                    (
                        job.queued_at_ms,
                        json!({
                            "job": job.id,
                            "command": shown(&job.command),
                            "resource": job.resource,
                            "queuedAt": iso_string(job.queued_at_ms),
                            "log": self.jobs_dir.join(format!("{}.log", job.id)).to_string_lossy(),
                        }),
                    )
                }),
        );
        jobs.sort_by_key(|(at, _)| *at);
        jobs.into_iter().map(|(_, job)| job).collect()
    }

    pub fn find(&self, pid: i32, started: f64) -> Option<String> {
        self.running
            .borrow()
            .values()
            .find(|job| job.pid == pid && job.started.is_none_or(|known| known == started))
            .map(|job| job.id.clone())
    }

    pub fn group(&self, group: i32) -> Option<String> {
        self.running
            .borrow()
            .values()
            .find(|job| job.pid == group)
            .map(|job| job.id.clone())
    }

    /// Running, or cut with processes left to kill.
    pub fn is_live(&self, id: &str) -> bool {
        self.running.borrow().contains_key(id)
            || self
                .ending
                .borrow()
                .iter()
                .any(|job| job.id == id && !job.ended.is_done())
    }

    pub async fn stop_job(
        &self,
        caller: &crate::peer::caller::Caller,
        id: &str,
    ) -> CallResult<Value> {
        let waiting = self
            .queued
            .borrow()
            .iter()
            .find(|job| job.id == id)
            .map(|job| (job.thread.clone(), shown(&job.command)));
        if let Some((owner, command)) = waiting {
            let thread = self
                .storage
                .thread(&owner)?
                .ok_or_else(|| CallError::range("job thread is gone"))?;
            super::routing::controls_thread(&self.storage, caller, &thread)?;
            self.drop_waiting(|job| job.id == id);
            self.record_done(
                &owner,
                id,
                format!("job {id} (`{command}`) stopped by request before it started"),
            )?;
            return Ok(json!({ "job": id, "stopped": true }));
        }
        let ending = || {
            self.ending
                .borrow()
                .iter()
                .find(|job| job.id == id && !job.ended.is_done())
                .cloned()
        };
        let job = self
            .running
            .borrow()
            .get(id)
            .cloned()
            .or_else(ending)
            .ok_or_else(|| CallError::range(format!("unknown running job {id}")))?;
        let thread = self
            .storage
            .thread(&job.thread)?
            .ok_or_else(|| CallError::range("job thread is gone"))?;
        super::routing::controls_thread(&self.storage, caller, &thread)?;
        job.sharing_canceled.store(true, Ordering::Relaxed);
        if job.cut.get().is_none() {
            job.cut.set(Some(Cut::Killed));
            job.cancel.notify_one();
        }
        job.ended.wait().await;
        Ok(json!({ "job": id, "stopped": true }))
    }

    pub async fn kill_thread(&self, thread: &str) {
        let _ = fs::remove_file(self.setup_mark(thread));
        self.drop_waiting(|job| job.thread == thread);
        let jobs: Vec<Rc<Job>> = self
            .running
            .borrow()
            .values()
            .filter(|job| job.thread == thread)
            .cloned()
            .collect();
        for job in &jobs {
            job.sharing_canceled.store(true, Ordering::Relaxed);
            job.cut.set(Some(Cut::Resolve));
            job.cancel.notify_one();
        }
        let mut waits: Vec<Done> = jobs.iter().map(|job| job.ended.clone()).collect();
        waits.extend(
            self.ending
                .borrow()
                .iter()
                .filter(|job| job.thread == thread)
                .map(|job| {
                    job.sharing_canceled.store(true, Ordering::Relaxed);
                    job.ended.clone()
                }),
        );
        for done in waits {
            done.wait().await;
        }
    }

    pub async fn stop(&self) {
        self.stopped.set(true);
        for job in self.drop_waiting(|_| true) {
            let event = format!(
                "job {} (`{}`) ended: the daemon stopped; run it again",
                job.id,
                shown(&job.command)
            );
            if let Err(error) = self.record_done(&job.thread, &job.id, event) {
                (self.on_fatal)(&error);
            }
        }
        let jobs: Vec<Rc<Job>> = self.running.borrow().values().cloned().collect();
        for job in &jobs {
            job.sharing_canceled.store(true, Ordering::Relaxed);
            if job.cut.get().is_none() {
                job.cut.set(Some(Cut::Stop));
            }
            job.cancel.notify_one();
        }
        let mut waits: Vec<Done> = jobs.iter().map(|job| job.ended.clone()).collect();
        waits.extend(self.ending.borrow().iter().map(|job| {
            job.sharing_canceled.store(true, Ordering::Relaxed);
            job.ended.clone()
        }));
        for done in waits {
            done.wait().await;
        }
    }

    async fn watch(self: Rc<Self>, job: Rc<Job>, mut child: tokio::process::Child) {
        let mut reaped = false;
        let mut first = tokio::select! {
            biased;
            status = child.wait() => {
                reaped = true;
                End::Exit(status.ok())
            }
            () = tokio::time::sleep(Duration::from_millis(self.max_ms)) => End::Timeout,
            () = job.cancel.notified() => End::Cut(Cut::Resolve),
        };
        if cfg!(target_os = "linux")
            && !reaped
            && matches!(job.cut.get(), Some(Cut::Stop))
            && let Ok(Some(status)) = child.try_wait()
        {
            reaped = true;
            first = End::Exit(Some(status));
        }
        let end = match (first, job.cut.get()) {
            (End::Exit(status), Some(Cut::Stop) | None) => End::Exit(status),
            (_, Some(cut)) => End::Cut(cut),
            (first, None) => first,
        };
        self.running.borrow_mut().remove(&job.id);
        if let Some(resource) = &job.resource {
            self.closing.borrow_mut().push(resource.clone());
        }
        {
            let mut ending = self.ending.borrow_mut();
            ending.retain(|job| !job.ended.is_done() || group_alive(job.pid));
            ending.push(Rc::clone(&job));
        }
        let _ = kill(-job.pid, libc::SIGKILL);
        if !reaped {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        self.group_gone(job.pid).await;
        let gone = !group_alive(job.pid);
        if gone {
            let _ = fs::remove_file(self.record(&job.id));
        }
        let succeeded = gone && matches!(&end, End::Exit(Some(status)) if status.success());
        if succeeded && !self.stopped.get() && !job.sharing_canceled.load(Ordering::Relaxed) {
            let cache = job.sharing_cache.take();
            if let Some(cache) = cache
                && !self.busy_except(&job.thread, &job.cwd, Some(&job.id))
            {
                job.sharing_active.set(true);
                self.share_yarn(&job, cache).await;
                job.sharing_active.set(false);
            }
        }
        if self.rebuilding.borrow().get(&job.thread) == Some(&job.id) {
            self.rebuilding.borrow_mut().remove(&job.thread);
            if succeeded {
                self.clear_cache_purge(&job.thread);
            }
        }
        if let Err(error) = self.settle(&job, &end) {
            (self.on_fatal)(&error);
        }
        job.ended.finish();
        if let Some(resource) = &job.resource {
            let mut closing = self.closing.borrow_mut();
            if let Some(at) = closing.iter().position(|name| name == resource) {
                closing.remove(at);
            }
            drop(closing);
            self.dispatch();
        }
    }

    async fn share_yarn(&self, job: &Job, cache: PathBuf) {
        let worktree = job.cwd.clone();
        let canceled = Arc::clone(&job.sharing_canceled);
        (self.log)(&format!(
            "job {}: inspecting Yarn cache for APFS sharing",
            job.id
        ));
        let result = tokio::task::spawn_blocking(move || {
            super::threads::yarn::share(&worktree, &cache, &canceled)
        })
        .await;
        if let Ok(result) = result {
            if result.files > 0 {
                (self.log)(&format!(
                    "job {}: shared {} Yarn files covering {} bytes",
                    job.id, result.files, result.bytes
                ));
            }
            if let Some(path) = result.recovery {
                (self.log)(&format!(
                    "job {}: preserved a displaced dependency for recovery at {}",
                    job.id,
                    path.display()
                ));
            }
        }
    }

    async fn group_gone(&self, group: i32) {
        let mut waited = 0;
        while waited < GROUP_WAIT_MS && group_alive(group) {
            tokio::time::sleep(Duration::from_millis(GROUP_POLL_MS)).await;
            waited += GROUP_POLL_MS;
        }
    }

    fn settle(&self, job: &Job, end: &End) -> Result<(), StorageError> {
        let command = shown(&job.command);
        let path = job.log.to_string_lossy();
        let (head, with_log) = match end {
            End::Cut(Cut::Resolve) => return Ok(()),
            End::Cut(Cut::Killed) => (
                format!(
                    "job {} (`{command}`) stopped by request; log {path}",
                    job.id
                ),
                true,
            ),
            End::Cut(Cut::Stop) => (
                format!(
                    "job {} (`{command}`) ended: the daemon stopped; run it again",
                    job.id
                ),
                false,
            ),
            End::Timeout => (
                format!(
                    "job {} (`{command}`) killed after {}; log {path}",
                    job.id,
                    limit_text(self.max_ms)
                ),
                true,
            ),
            End::Exit(status) => (
                format!(
                    "job {} (`{command}`) exited {} after {} min; log {path}",
                    job.id,
                    exit_text(*status),
                    (now_ms() - job.started_at_ms).max(0) / 60_000
                ),
                true,
            ),
        };
        let mut event = head;
        if with_log {
            for line in tail(&job.log) {
                event.push('\n');
                event.push_str(&line);
            }
        }
        self.record_done(&job.thread, &job.id, event)
    }

    fn record_done(&self, thread: &str, job: &str, event: String) -> Result<(), StorageError> {
        let Some(thread) = self.storage.thread(thread)?.filter(|thread| {
            matches!(
                thread.state,
                ThreadState::Starting
                    | ThreadState::Working
                    | ThreadState::Blocked
                    | ThreadState::Sleeping
                    | ThreadState::Failed
            )
        }) else {
            return Ok(());
        };
        let session = match &thread.session_id {
            Some(id) => self
                .storage
                .session(id)?
                .filter(|session| session.ended_at.is_none())
                .map(|session| session.id),
            None => None,
        };
        self.storage.record_wakes(
            &thread.id,
            &[NewWake {
                head: None,
                key: format!("{}:job:{job}", thread.id),
                rule: WakeRuleName::JobDone,
                event,
                cause: None,
                question_id: None,
                session_id: session,
            }],
        )?;
        (self.wake)(&thread.id);
        Ok(())
    }
}
