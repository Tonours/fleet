//! Daemon-facing helpers of `test/helpers.ts`: `spawnDaemon`, `capture`,
//! `fakeGh`, the `options()` builders of the daemon tests, a request helper
//! over the blocking client, and the `LocalSet` runner every async test uses.
#![allow(dead_code)]

use super::database::place_database;
use super::{Fleet, FleetFixture, temp_dir, write_fleet};
use fleet::client::{ClientError, request};
use fleet::daemon::daemon::DaemonOptions;
use fleet::storage::db::StorageError;
use serde_json::Value;
use std::cell::RefCell;
use std::fs;
use std::future::Future;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Run `future` on a fresh `current_thread` runtime inside a `LocalSet`,
/// the model the daemon runs on. Boxed at once: some tests filled the 2 MiB
/// stack of their thread with copies of it.
pub fn run<F: Future>(future: F) -> F::Output {
    let future = Box::pin(future);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, future)
}

/// Runs the `test` of `module` again in a mount namespace of its own, where it
/// may mount, and in the others that `flags` ask `unshare` for. Whether this is
/// already that run.
#[cfg(target_os = "linux")]
pub fn in_mount_namespace(module: &str, test: &str, flags: &[&str]) -> bool {
    const INSIDE: &str = "FLEET_TEST_MOUNT_NAMESPACE";
    if std::env::var_os(INSIDE).is_some() {
        return true;
    }
    let output = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount"])
        .args(flags)
        .arg(std::env::current_exe().expect("test binary"))
        .args(super::again::only(module, test))
        .arg("--nocapture")
        .env(INSIDE, "1")
        .output()
        .expect("unshare");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

/// Shows the files of `from` at `at` too.
#[cfg(target_os = "linux")]
pub fn bind_mount(from: &Path, at: &Path) {
    let mounted = Command::new("mount")
        .arg("--bind")
        .args([from, at])
        .status();
    assert!(mounted.expect("mount").success());
}

/// `request(socketPath, body)` of `src/client.ts`, off the runtime thread.
pub async fn try_call(socket: &Path, body: Value) -> Result<Value, ClientError> {
    let socket = socket.to_path_buf();
    tokio::task::spawn_blocking(move || request(&socket, &body, 5000))
        .await
        .expect("join request")
}

pub async fn call(socket: &Path, body: Value) -> Value {
    try_call(socket, body).await.expect("request")
}

pub fn panic_on_fatal() -> Rc<dyn Fn(&StorageError)> {
    Rc::new(|error| panic!("fatal: {}", error.message()))
}

/// The config and data directories of one daemon test, removed on drop.
pub struct Setup {
    pub fleet: Fleet,
    root: TempDir,
    daemon_log: Rc<RefCell<Vec<String>>>,
}

/// Prints the daemon log lines captured through [`Setup::options`] when the
/// test panics, so a failure in CI shows what the daemon did. A test that
/// replaces `options.log` keeps its own capture and prints nothing here.
impl Drop for Setup {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let lines = self.daemon_log.borrow();
        if lines.is_empty() {
            return;
        }
        eprintln!("---- daemon log ({} lines) ----", lines.len());
        for line in lines.iter() {
            eprintln!("{line}");
        }
        eprintln!("---- end daemon log ----");
    }
}

impl Setup {
    pub fn new() -> Self {
        Self::with_fleet(write_fleet(FleetFixture::default()))
    }

    pub fn with_fleet(fleet: Fleet) -> Self {
        let setup = Self::first_start(fleet);
        fs::create_dir(setup.data_dir()).expect("create the data directory");
        place_database(&setup.data_dir().join("fleet.sqlite"));
        setup
    }

    /// Without a data directory: the daemon creates it and its database.
    pub fn first_start(fleet: Fleet) -> Self {
        Self {
            fleet,
            root: temp_dir(),
            daemon_log: Rc::default(),
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        self.fleet.config_dir()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.root.path().join("data")
    }

    pub fn socket(&self) -> PathBuf {
        self.data_dir().join("fleet.sock")
    }

    pub fn options(&self) -> DaemonOptions {
        let mut options = DaemonOptions::new(self.config_dir(), self.data_dir(), panic_on_fatal());
        options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
        options.log = Some(self.log_sink(|_| {}));
        options
    }

    /// A daemon log sink that keeps every line for the panic print of
    /// [`Setup`] and passes it on to `also`. A test that reads the daemon log
    /// builds its `options.log` from this instead of a bare closure.
    pub fn log_sink(&self, also: impl Fn(&str) + 'static) -> Rc<dyn Fn(&str)> {
        let log = Rc::clone(&self.daemon_log);
        Rc::new(move |line: &str| {
            log.borrow_mut().push(line.to_string());
            also(line);
        })
    }
}

impl Default for Setup {
    fn default() -> Self {
        Self::new()
    }
}

pub fn sqlite_read<T>(
    data_dir: &Path,
    sql: &str,
    read: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> T {
    let db = rusqlite::Connection::open_with_flags(
        data_dir.join("fleet.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("open database");
    db.query_row(sql, [], read).expect("query database")
}

/// Every table that holds `word`.
pub fn tables_with(db: &rusqlite::Connection, word: &str) -> Vec<String> {
    let names: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .expect("tables")
        .query_map([], |row| row.get(0))
        .expect("tables")
        .collect::<Result<_, _>>()
        .expect("names");
    assert!(names.len() > 20, "{names:?}");
    names
        .into_iter()
        .filter(|name| {
            let mut read = db
                .prepare(&format!("SELECT * FROM \"{name}\""))
                .expect("table");
            let columns = read.column_count();
            let mut rows = read.query([]).expect("rows");
            while let Some(row) = rows.next().expect("row") {
                for column in 0..columns {
                    use rusqlite::types::ValueRef::{Blob, Text};
                    if let Text(bytes) | Blob(bytes) = row.get_ref(column).expect("value")
                        && String::from_utf8_lossy(bytes).contains(word)
                    {
                        return true;
                    }
                }
            }
            false
        })
        .collect()
}

pub struct SpawnedDaemon {
    child: Child,
    output: Arc<Mutex<String>>,
    reader: Option<JoinHandle<()>>,
}

pub fn spawn_daemon(config_dir: &Path, data_dir: &Path, env: &[(&str, &str)]) -> SpawnedDaemon {
    spawn_daemon_with(
        Path::new(env!("CARGO_BIN_EXE_fleet-daemon")),
        config_dir,
        data_dir,
        env,
    )
}

pub fn spawn_daemon_with(
    binary: &Path,
    config_dir: &Path,
    data_dir: &Path,
    env: &[(&str, &str)],
) -> SpawnedDaemon {
    spawn_daemon_command(Command::new(binary), config_dir, data_dir, env)
}

pub fn spawn_daemon_command(
    mut command: Command,
    config_dir: &Path,
    data_dir: &Path,
    env: &[(&str, &str)],
) -> SpawnedDaemon {
    command
        .envs(env.iter().copied())
        .env("FLEET_CONFIG_DIR", config_dir)
        .env("FLEET_DATA_DIR", data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn daemon");
    let output = Arc::new(Mutex::new(String::new()));
    let mut stderr = child.stderr.take().expect("daemon stderr");
    let sink = Arc::clone(&output);
    let reader = std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(read) = stderr.read(&mut chunk) {
            if read == 0 {
                break;
            }
            sink.lock()
                .expect("lock output")
                .push_str(&String::from_utf8_lossy(&chunk[..read]));
        }
    });
    SpawnedDaemon {
        child,
        output,
        reader: Some(reader),
    }
}

impl SpawnedDaemon {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn stderr(&self) -> String {
        self.output.lock().expect("lock output").clone()
    }

    pub fn signal(&self, signal: i32) {
        let _ = fleet::peer::native::kill(self.child.id() as i32, signal);
    }

    pub async fn ready(&mut self) -> Result<(), String> {
        loop {
            if self.stderr().contains("daemon ready") {
                return Ok(());
            }
            if let Some(status) = self.child.try_wait().expect("poll daemon") {
                self.join_reader();
                return Err(format!(
                    "daemon exited with {:?}:\n{}",
                    status.code(),
                    self.stderr()
                ));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn join_reader(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }

    pub async fn exit(&mut self) -> Option<i32> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.try_wait().expect("poll daemon") {
                self.join_reader();
                return status.code();
            }
            assert!(Instant::now() < deadline, "daemon did not exit in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for SpawnedDaemon {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub struct Captured {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// `capture(command, args, env)`: the environment is exactly `env`.
pub fn capture(command: &Path, args: &[&str], env: &[(String, String)]) -> Captured {
    let output = Command::new(command)
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(key, value)| (key, value)))
        .output()
        .expect("run command");
    Captured {
        status: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// `rawExchange(socketPath, payload)` of `test/daemon.test.ts`: write the
/// payload, close the writing side, collect what comes back until the peer
/// closes too.
pub async fn raw_exchange(socket: &Path, payload: String) -> String {
    let socket = socket.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let limit = Some(Duration::from_secs(10));
        let mut stream = UnixStream::connect(socket).expect("connect");
        stream.set_write_timeout(limit).expect("write timeout");
        stream.set_read_timeout(limit).expect("read timeout");
        let _ = stream.write_all(payload.as_bytes());
        let _ = stream.shutdown(Shutdown::Write);
        let mut received = Vec::new();
        let _ = stream.read_to_end(&mut received);
        String::from_utf8_lossy(&received).into_owned()
    })
    .await
    .expect("join exchange")
}

/// Takes the turn of a repository's worktrees over and over, and has its `git`
/// write down the commands that change them and run meanwhile.
pub struct Turns {
    folder: PathBuf,
}

impl Turns {
    /// Puts that `git` in `folder`.
    pub fn new(folder: &Path) -> Self {
        let text = format!(
            r#"#!/bin/sh
case " $* " in
*" worktree add "* | *" worktree remove "* | *" worktree prune "* | *" branch -D "*)
	echo "$*" >> '{folder}/ran'
	for look in 1 2 3; do
		sleep 0.01
		[ -e '{folder}/taken' ] && echo "$*" >> '{folder}/beside' && break
	done
	;;
esac
exec '{git}' "$@"
"#,
            folder = folder.display(),
            git = super::git_path()
        );
        let git = folder.join("git");
        fs::write(&git, text).expect("write git");
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        fs::set_permissions(&git, mode).expect("make git executable");
        Self {
            folder: folder.to_path_buf(),
        }
    }

    pub fn git(&self) -> String {
        self.folder.join("git").display().to_string()
    }

    /// Runs `work` while the turn of `repo` is taken and given back.
    pub async fn during<T>(&self, repo: &str, work: impl Future<Output = T>) -> T {
        let taken = self.folder.join("taken");
        let taking = async {
            loop {
                let turn = fleet::daemon::git_turns::worktrees(repo).await;
                fs::write(&taken, "").expect("take the turn");
                tokio::time::sleep(Duration::from_millis(20)).await;
                fs::remove_file(&taken).expect("give the turn back");
                drop(turn);
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            done = work => done,
            () = taking => unreachable!(),
        }
    }

    /// Checks that each of these commands ran, and none beside another turn.
    pub fn assert_alone(&self, commands: &[&str]) {
        let beside = fs::read_to_string(self.folder.join("beside")).unwrap_or_default();
        assert_eq!(beside, "", "beside another turn");
        let ran = fs::read_to_string(self.folder.join("ran")).expect("git ran");
        for command in commands {
            assert!(ran.contains(command), "{command} not in {ran}");
        }
    }
}
