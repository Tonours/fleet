//! Daemon-facing helpers of `test/helpers.ts`: `spawnDaemon`, `capture`,
//! `fakeGh`, the `options()` builders of the daemon tests, a request helper
//! over the blocking client, and the `LocalSet` runner every async test uses.
#![allow(dead_code)]

use super::{Fleet, FleetFixture, temp_dir, write_fleet};
use fleet::client::{ClientError, request};
use fleet::daemon::daemon::DaemonOptions;
use fleet::storage::db::StorageError;
use serde_json::Value;
use std::cell::RefCell;
use std::fs;
use std::future::Future;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Run `future` on a fresh `current_thread` runtime inside a `LocalSet`,
/// the model the daemon runs on.
pub fn run<F: Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, future)
}

/// Runs `test` again in a mount namespace of its own, where it may mount, and
/// in the others that `flags` ask `unshare` for. Whether this is already that
/// run.
#[cfg(target_os = "linux")]
pub fn in_mount_namespace(test: &str, flags: &[&str]) -> bool {
    const INSIDE: &str = "FLEET_TEST_MOUNT_NAMESPACE";
    if std::env::var_os(INSIDE).is_some() {
        return true;
    }
    let output = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount"])
        .args(flags)
        .arg(std::env::current_exe().expect("test binary"))
        .args(["--exact", test, "--nocapture"])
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
    let mut command = Command::new(binary);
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

/// `fakeGh()`: a `gh` stub steered through `gh-state.json` beside it.
pub struct FakeGh {
    pub binary: PathBuf,
    root: TempDir,
}

pub fn fake_gh() -> FakeGh {
    let root = temp_dir();
    let binary = root.path().join("gh");
    let script = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("fake-gh.cjs"),
    )
    .expect("read fake-gh fixture");
    let node = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .expect("run node");
    fs::write(
        &binary,
        format!(
            "#!{}\n{script}",
            String::from_utf8_lossy(&node.stdout).trim()
        ),
    )
    .expect("write fake gh");
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod fake gh");
    FakeGh { binary, root }
}

impl FakeGh {
    pub fn set(&self, state: &Value) {
        fs::write(self.root.path().join("gh-state.json"), state.to_string())
            .expect("write gh state");
    }

    pub fn forget_calls(&self) {
        let _ = fs::remove_file(self.root.path().join("gh-calls.jsonl"));
    }

    pub fn calls(&self) -> Vec<Value> {
        let Ok(text) = fs::read_to_string(self.root.path().join("gh-calls.jsonl")) else {
            return Vec::new();
        };
        text.split('\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

/// `rawExchange(socketPath, payload)` of `test/daemon.test.ts`: write the
/// payload, collect what comes back for 300 ms or until the peer closes.
pub async fn raw_exchange(socket: &Path, payload: String) -> String {
    let socket = socket.to_path_buf();
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut stream = std::os::unix::net::UnixStream::connect(socket).expect("connect");
        let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
        let _ = stream.write_all(payload.as_bytes());
        let deadline = Instant::now() + Duration::from_millis(300);
        let mut received = Vec::new();
        let mut chunk = [0u8; 8192];
        while Instant::now() < deadline {
            let _ = stream.set_read_timeout(Some(
                deadline
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(1)),
            ));
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => received.extend_from_slice(&chunk[..read]),
            }
        }
        String::from_utf8_lossy(&received).into_owned()
    })
    .await
    .expect("join exchange")
}
