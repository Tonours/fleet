//! Port of the process helpers of `test/helpers.ts` used by the platform
//! tests (`fakeHerdr`, `installFakeHarness`, `isAlive`, `waitFor`, ...).
//! Loaded by `#[path = "common/platform.rs"] mod platform;` so `mod.rs`
//! stays untouched by this step.
#![allow(dead_code)]

#[path = "herdr.rs"]
mod herdr;

use crate::common::stub::Stub;
use fleet::peer::native;
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// `process.execPath`: the real `node` binary the fixtures run with (a PATH
/// shim is a shell script and cannot be a shebang interpreter). `node` is only
/// started to ask it when the first one of the PATH is such a shim.
pub fn node_path() -> PathBuf {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::var_os("PATH").expect("a PATH");
        std::env::split_paths(&path)
            .map(|folder| folder.join("node"))
            .find(|file| {
                file.metadata()
                    .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
            })
            .and_then(|file| file.canonicalize().ok())
            .filter(|file| file.ends_with("node") && !is_script(file))
            .unwrap_or_else(|| {
                let output = std::process::Command::new("node")
                    .args(["-p", "process.execPath"])
                    .output()
                    .expect("run node");
                PathBuf::from(String::from_utf8(output.stdout).expect("utf8").trim())
            })
    })
    .clone()
}

fn is_script(file: &Path) -> bool {
    let mut start = [0; 2];
    let read = fs::File::open(file).and_then(|mut file| file.read_exact(&mut start));
    read.is_err() || start == *b"#!"
}

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name);
    fs::read_to_string(path).expect("read fixture")
}

fn install(path: &Path, fixture_name: &str) {
    let node = node_path();
    crate::common::write_program(
        path,
        &format!("#!{}\n{}", node.display(), fixture(fixture_name)),
    );
}

pub fn install_fake_harness(dir: &Path) -> PathBuf {
    let path = dir.join("fake-harness");
    install(&path, "fake-harness.cjs");
    path
}

pub fn is_alive(pid: i64) -> bool {
    match native::kill(pid as i32, 0) {
        Ok(()) => true,
        Err(error) => error.raw_os_error() == Some(libc::EPERM),
    }
}

pub fn wait_for_sync(mut condition: impl FnMut() -> bool, timeout_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while !condition() {
        assert!(Instant::now() <= deadline, "condition not met in time");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub async fn wait_for(mut condition: impl FnMut() -> bool, timeout_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while !condition() {
        assert!(Instant::now() <= deadline, "condition not met in time");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub fn read_fake_log(path: &Path) -> Vec<Value> {
    match fs::read_to_string(path) {
        Ok(text) => text
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_str(line).expect("fake log line"))
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub fn logged_pids(path: &Path) -> Vec<i64> {
    let mut pids = Vec::new();
    for entry in read_fake_log(path) {
        for key in ["pid", "grandchild", "intermediate"] {
            if let Some(pid) = entry.get(key).and_then(Value::as_i64)
                && !pids.contains(&pid)
            {
                pids.push(pid);
            }
        }
    }
    pids
}

/// Kills the child when dropped (`trackChild`).
pub struct TrackedChild(pub Child);

impl Drop for TrackedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct FakeHerdr {
    pub binary: PathBuf,
    pub dir: PathBuf,
    /// The program of the agents, and of what they start.
    pub pane: PathBuf,
    _owner: FixtureOwner,
    _stub: Stub,
    _root: TempDir,
}

/// Connected fixtures observe EOF even if this test runner is killed and its
/// temporary directory survives. The connection never follows a reused PID.
struct FixtureOwner {
    stop: Arc<AtomicBool>,
    connections: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl FixtureOwner {
    fn start(dir: &Path) -> Self {
        let listener = UnixListener::bind(dir.join("owner.sock")).expect("bind fixture owner");
        listener.set_nonblocking(true).expect("nonblocking owner");
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let connections = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&connections);
        let thread = std::thread::spawn(move || {
            let mut clients: Vec<UnixStream> = Vec::new();
            while !stopping.load(Ordering::SeqCst) {
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if stream.set_nonblocking(true).is_ok() {
                                clients.push(stream);
                            }
                        }
                        Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                        // Resource pressure or an aborted connection must not
                        // disconnect fixtures that already have a live owner.
                        Err(_) => break,
                    }
                }
                // Reap closed clients during long tests instead of accumulating fds.
                clients.retain_mut(|stream| {
                    matches!(stream.read(&mut [0]), Err(error)
                        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted))
                });
                count.store(clients.len(), Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Self {
            stop,
            connections,
            thread: Some(thread),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for FixtureOwner {
    fn drop(&mut self) {
        self.stop();
    }
}

impl FakeHerdr {
    pub fn owner_connections(&self) -> usize {
        self._owner.connections.load(Ordering::SeqCst)
    }

    fn lines(&self, file: &str) -> Vec<Value> {
        read_fake_log(&self.dir.join(file))
    }

    pub fn calls(&self) -> Vec<Vec<String>> {
        self.lines("calls.jsonl")
            .iter()
            .map(|entry| {
                entry["argv"]
                    .as_array()
                    .expect("argv")
                    .iter()
                    .map(|arg| arg.as_str().expect("arg").to_string())
                    .collect()
            })
            .collect()
    }

    pub fn notifications(&self) -> Vec<Value> {
        self.lines("notifications.jsonl")
    }

    pub fn focused(&self) -> Vec<String> {
        self.lines("focus.jsonl")
            .iter()
            .map(|entry| entry["target"].as_str().expect("target").to_string())
            .collect()
    }

    pub fn metadata(&self) -> Vec<Value> {
        self.lines("metadata.jsonl")
    }

    pub fn pids(&self) -> Vec<i64> {
        self.lines("pids.jsonl")
            .iter()
            .filter_map(|entry| entry["pid"].as_i64())
            .collect()
    }

    pub fn set(&self, file: &str, value: &Value) {
        fs::write(self.dir.join(file), value.to_string()).expect("write fake state");
    }

    pub fn clear(&self, file: &str) {
        let _ = fs::remove_file(self.dir.join(file));
    }

    pub fn state(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join("state.json")).expect("state"))
            .expect("state json")
    }

    /// Whole at once: a command of the daemon can read it meanwhile.
    pub fn set_state(&self, state: &Value) {
        herdr::write_json(&self.dir.join("state.json"), state);
    }
}

impl Drop for FakeHerdr {
    fn drop(&mut self) {
        // Let agents kill their command groups before their own exit. Historical
        // PID entries are observation only, never authority to signal a process.
        self._owner.stop();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline
            && self
                .pids()
                .iter()
                .any(|pid| native::process_info(*pid as i32).is_some())
        {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn fake_herdr() -> FakeHerdr {
    let root = crate::common::temp_dir();
    let binary = root.path().join("herdr");
    let pane = root.path().join("fake-pane");
    install(&pane, "fake-pane.cjs");
    let shell = root.path().join("fake-shell");
    crate::common::write_program(&shell, herdr::SHELL);
    let dir = root.path().join("state");
    fs::create_dir(&dir).expect("state dir");
    let owner = FixtureOwner::start(&dir);
    let herdr = herdr::Herdr::new([&shell, &pane].map(|path| path.display().to_string()));
    let stub = Stub::install(&binary, move |call| herdr.answer(call));
    FakeHerdr {
        binary,
        dir,
        pane,
        _owner: owner,
        _stub: stub,
        _root: root,
    }
}
