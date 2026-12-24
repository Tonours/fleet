#![allow(dead_code)]

use serde_json::Value;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

pub const SESSION: &str = "e2e";
pub const LAUNCHD_BYPASS: (&str, &str) = ("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0");
const READY_TIMEOUT: Duration = Duration::from_secs(10);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

pub fn hc_binary() -> Option<PathBuf> {
    match std::env::var_os("FLEET_TEST_HC") {
        Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
        _ => {
            eprintln!("SKIP hc: FLEET_TEST_HC unset (scripts/hc-e2e.sh sets it)");
            None
        }
    }
}

pub struct IsolatedHc {
    pub binary: PathBuf,
    pub root: PathBuf,
    core: Option<Child>,
    _dir: TempDir,
}

/// zsh is not installed on every Linux.
fn login_shell() -> &'static str {
    ["/bin/zsh", "/bin/bash"]
        .into_iter()
        .find(|shell| Path::new(shell).exists())
        .expect("a login shell")
}

fn short_root() -> TempDir {
    tempfile::Builder::new()
        .prefix("fh-")
        .tempdir_in("/tmp")
        .expect("create hc root")
}

impl IsolatedHc {
    pub fn start() -> Option<Self> {
        Some(Self::start_binary(hc_binary()?))
    }

    pub fn start_binary(binary: PathBuf) -> Self {
        let dir = short_root();
        let root = fs::canonicalize(dir.path()).expect("canonical hc root");
        for sub in ["home", "state", "config", "run", "bin"] {
            fs::create_dir(root.join(sub)).expect("hc root dir");
        }
        fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o700))
            .expect("chmod run");
        let mut hc = Self {
            binary,
            root,
            core: None,
            _dir: dir,
        };
        fs::write(hc.root.join("home/.zshrc"), "").expect("empty zshrc");
        fs::write(
            hc.root.join("home/.zshenv"),
            "PATH_BEFORE_PATH_HELPER=\"$PATH\"\n",
        )
        .expect("zshenv");
        fs::write(
            hc.root.join("home/.zprofile"),
            "export PATH=\"$PATH_BEFORE_PATH_HELPER\"\nunset PATH_BEFORE_PATH_HELPER\n",
        )
        .expect("zprofile");
        fs::write(
            hc.root.join("home/.bash_profile"),
            format!("export PATH='{}'\n", hc.path_env()),
        )
        .expect("bash_profile");
        hc.start_core();
        hc
    }

    fn record_core(&self, event: &str, pid: u32) {
        if let Some(path) = std::env::var_os("FLEET_HC_RESOURCE_LOG") {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path)
                .expect("hc resource ledger");
            writeln!(file, "{}", serde_json::json!({"event": event, "pid": pid, "root": self.root, "socket": self.socket()}))
                .expect("write hc resource ledger");
        }
    }

    fn start_core(&mut self) {
        let core = Command::new(&self.binary)
            .arg("serve")
            .env_clear()
            .envs(self.env())
            .env("HC_LAUNCHD_DIRECT", std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(
                fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(self.root.join("serve.log"))
                    .expect("serve log"),
            )
            .spawn()
            .expect("start hc core");
        let pid = core.id();
        self.core = Some(core);
        self.record_core("start", pid);
        let deadline = Instant::now() + READY_TIMEOUT;
        while std::os::unix::net::UnixStream::connect(self.socket()).is_err() {
            assert!(
                Instant::now() < deadline,
                "hc core not ready: {}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Crash and reap only the core this fixture owns, then start its replacement.
    pub fn restart_owned(&mut self) {
        let mut core = self.core.take().expect("owned core");
        core.kill().expect("kill owned core");
        core.wait().expect("reap owned core");
        self.record_core("reaped", core.id());
        self.start_core();
    }

    pub fn socket(&self) -> PathBuf {
        self.root
            .join("run/herdr-core")
            .join(format!("{SESSION}.sock"))
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn path_env(&self) -> String {
        format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", self.bin().display())
    }

    pub fn env(&self) -> Vec<(String, String)> {
        let at = |sub: &str| self.root.join(sub).to_string_lossy().into_owned();
        vec![
            ("HOME".into(), at("home")),
            ("XDG_STATE_HOME".into(), at("state")),
            ("XDG_CONFIG_HOME".into(), at("config")),
            ("XDG_RUNTIME_DIR".into(), at("run")),
            ("HC_SESSION".into(), SESSION.into()),
            (
                "HC_SOCKET".into(),
                self.socket().to_string_lossy().into_owned(),
            ),
            ("SHELL".into(), login_shell().into()),
            ("PATH".into(), self.path_env()),
            ("LANG".into(), "en_US.UTF-8".into()),
            (LAUNCHD_BYPASS.0.into(), LAUNCHD_BYPASS.1.into()),
        ]
    }

    pub fn cli(&self, args: &[&str]) -> Result<Value, String> {
        let output = Command::new(&self.binary)
            .args(args)
            .env_clear()
            .envs(self.env())
            .stdin(Stdio::null())
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())
    }

    pub fn get(&self, terminal: &str) -> Value {
        self.cli(&["get", "--json", terminal])
            .unwrap_or_else(|error| panic!("hc get {terminal}: {error}"))
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.root.join("serve.log")).unwrap_or_default()
    }

    pub fn install_agent(&self, name: &str) -> PathBuf {
        let path = self.bin().join(name);
        let source = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-agent-7501.cjs"),
        )
        .expect("read fake agent");
        fs::write(
            &path,
            format!("#!{}\n{source}", crate::platform::node_path().display()),
        )
        .expect("write fake agent");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod fake agent");
        path
    }

    pub fn core_pid(&self) -> Option<u32> {
        self.core.as_ref().map(Child::id)
    }

    pub fn stop(&mut self) {
        let Some(mut core) = self.core.take() else {
            return;
        };
        let asked = Command::new(&self.binary)
            .args(["server", "stop", "--json"])
            .env_clear()
            .envs(self.env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline && !matches!(core.try_wait(), Ok(Some(_))) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = core.kill();
        let _ = core.wait();
        self.record_core("reaped", core.id());
        if let Ok(mut asked) = asked {
            let _ = asked.kill();
            let _ = asked.wait();
        }
    }
}

impl Drop for IsolatedHc {
    fn drop(&mut self) {
        self.stop();
    }
}
