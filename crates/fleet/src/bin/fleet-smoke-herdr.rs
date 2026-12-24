//! Smoke the daemon against a real herdr session, through eight scenarios.

use fleet::args::parse_string_options;
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{Daemon, DaemonOptions, start_daemon};
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus};
use fleet::peer::native::{ProcessTable, load_native};
use fleet::platform::notify::LEGACY_NOTIFIER;
use fleet::runtime::hc::{HcOptions, create_hc};
use fleet::runtime::herdr::{HerdrOptions, create_herdr};
use fleet::runtime::{MetadataReport, PaneRuntime};
use fleet::storage::db::Storage;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::rc::Rc;
use std::time::{Duration, Instant};

const PROMPT_TIMEOUT_MS: i64 = 180_000;
const WORK_PROMPT: &str = "Count slowly from 1 to 300, one number per line, and say nothing else.";

struct HcTarget {
    binary: PathBuf,
    app: Option<PathBuf>,
}

const KINDS: [(&str, HarnessKind); 3] = [
    ("claude", HarnessKind::Claude),
    ("codex", HarnessKind::Codex),
    ("pi", HarnessKind::Pi),
];

fn usage(message: &str) -> ! {
    eprint!(
        "{message}\nusage: smoke-herdr --session <name> [--kind claude|codex|pi] [--cwd <dir>] [--herdr <path> | --hc <path> [--herdr-app <path>]]\n"
    );
    exit(2);
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|candidate| fleet::peer::native::access_x_ok(candidate))
}

/// `path.resolve`: absolute, lexically normalized.
fn resolve(path: &str) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::ParentDir => {
                resolved.pop();
            }
            std::path::Component::CurDir => {}
            other => resolved.push(other),
        }
    }
    resolved
}

type Outcome = Result<(), String>;

fn is_alive(pid: i64) -> bool {
    match fleet::peer::native::kill(pid as i32, 0) {
        Ok(()) => true,
        Err(error) => error.raw_os_error() == Some(libc::EPERM),
    }
}

fn check(condition: bool, message: impl FnOnce() -> String) -> Outcome {
    if condition { Ok(()) } else { Err(message()) }
}

struct Smoke {
    name: String,
    kind: HarnessKind,
    cwd: PathBuf,
    data_dir: PathBuf,
    on_hc: bool,
    app: Option<PathBuf>,
    herdr: Rc<dyn PaneRuntime>,
    daemon: Rc<Daemon>,
    seen: RefCell<HashSet<i64>>,
    failed: std::cell::Cell<bool>,
    ended: std::cell::Cell<bool>,
    shell_pid: std::cell::Cell<i64>,
    session_id: RefCell<Option<String>>,
    pane_id: RefCell<Option<String>>,
    workspace_id: RefCell<Option<String>>,
}

impl Smoke {
    fn id(&self) -> String {
        self.session_id.borrow().clone().unwrap_or_default()
    }

    async fn scenario<F: Future<Output = Outcome>>(&self, label: &str, body: F) {
        if self.failed.get() {
            println!("FAIL {label}: skipped after an earlier failure");
            return;
        }
        match body.await {
            Ok(()) => println!("PASS {label}"),
            Err(message) => {
                self.failed.set(true);
                println!("FAIL {label}: {message}");
            }
        }
    }

    fn descends(&self, pid: i64, ancestor: i64) -> bool {
        let table = load_native();
        let mut current = pid;
        for _ in 0..256 {
            if current <= 1 {
                break;
            }
            if current == ancestor {
                return true;
            }
            match table.process_info(current as i32) {
                Some(info) => current = i64::from(info.ppid),
                None => break,
            }
        }
        false
    }

    /// The stored row of the smoke session; remembers its pids and ids.
    fn registered(&self) -> Option<fleet::storage::db::SessionRecord> {
        let storage = Storage::open(self.data_dir.join("fleet.sqlite")).ok()?;
        let row = storage.session(&self.id()).ok().flatten();
        let _ = storage.close();
        if let Some(pid) = row.as_ref().and_then(|row| row.pid) {
            self.seen.borrow_mut().insert(pid);
            if let Ok(pids) = load_native().list_pids() {
                for candidate in pids {
                    if self.descends(i64::from(candidate), pid) {
                        self.seen.borrow_mut().insert(i64::from(candidate));
                    }
                }
            }
        }
        if let Some(row) = &row {
            if self.pane_id.borrow().is_none() {
                self.pane_id.borrow_mut().clone_from(&row.pane_id);
            }
            if self.workspace_id.borrow().is_none() {
                self.workspace_id.borrow_mut().clone_from(&row.workspace_id);
            }
        }
        row
    }

    async fn wait_for_state(&self, id: &str, wanted: &[&str]) -> Result<&'static str, String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            let state = match self.daemon.pane_session_state(id).await {
                Ok(PaneStatus::Agent(status)) => status.as_str(),
                Ok(PaneStatus::Gone) => "gone",
                Err(error) => return Err(error.message().to_string()),
            };
            if wanted.contains(&state) {
                return Ok(state);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(format!("state never became {}", wanted.join(" or ")))
    }

    /// `request(socketPath, body)` as the JSON text the TS compares.
    async fn socket_text(&self, body: Value) -> Result<String, String> {
        let socket = self.daemon.socket_path.clone();
        let answer = tokio::task::spawn_blocking(move || {
            fleet::client::request(&socket, &body, fleet::client::DEFAULT_TIMEOUT_MS)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
        Ok(answer.to_string())
    }

    async fn start(&self) -> Outcome {
        let result = self
            .daemon
            .start_pane_session(PaneRequest {
                label: Default::default(),
                name: self.name.clone(),
                harness: HarnessProfile {
                    kind: self.kind,
                    model: None,
                    args: None,
                    context_limit: None,
                },
                cwd: self.cwd.to_string_lossy().into_owned(),
                timeout_ms: None,
                agent: None,
                thread: None,
            })
            .await
            .map_err(|error| error.message().to_string())?;
        match result {
            PaneStartResult::Started { session_id } => {
                *self.session_id.borrow_mut() = Some(session_id);
                Ok(())
            }
            PaneStartResult::Blocked { session_id } => {
                *self.session_id.borrow_mut() = Some(session_id);
                Err("the agent shows a dialog; pass a --cwd the harness already trusts".into())
            }
            PaneStartResult::Paused => Err(json!({"outcome": "paused"}).to_string()),
            PaneStartResult::Failed { error } => {
                Err(json!({"outcome": "failed", "error": error}).to_string())
            }
        }
    }

    async fn descends_from_shell(&self) -> Outcome {
        let row = self.registered();
        let (Some(pid), Some(pane)) = (
            row.as_ref().and_then(|row| row.pid),
            row.as_ref().and_then(|row| row.pane_id.clone()),
        ) else {
            return Err("no registered shell".into());
        };
        self.shell_pid.set(pid);
        let info = self
            .herdr
            .pane_process_info(&pane)
            .await
            .map_err(|error| error.message)?;
        let Some(agent) = info.foreground_process_group_id else {
            return Err("the pane reports no foreground process".into());
        };
        self.seen.borrow_mut().insert(agent);
        check(self.descends(agent, pid), || {
            format!("agent {agent} does not descend from shell {pid}")
        })
    }

    fn shell_environment(&self) -> Outcome {
        let command = environment_of(self.shell_pid.get())?;
        let id = self.id();
        check(command.contains(&format!("FLEET_SESSION_ID={id}")), || {
            "FLEET_SESSION_ID is missing".into()
        })?;
        let socket = self.daemon.socket_path.display();
        check(command.contains(&format!("FLEET_SOCKET={socket}")), || {
            "FLEET_SOCKET is missing".into()
        })
    }

    async fn prompt(&self) -> Outcome {
        let result = self
            .daemon
            .prompt_pane_session(
                &self.id(),
                "Reply with the single word pong.",
                PROMPT_TIMEOUT_MS,
                true,
            )
            .await
            .map_err(|error| error.message().to_string())?;
        check(matches!(result, PanePromptResult::Settled { .. }), || {
            describe_prompt(&result)
        })
    }

    async fn read(&self) -> Outcome {
        let text = self
            .daemon
            .read_pane_session(&self.id(), "recent", 200)
            .await
            .map_err(|error| error.message().to_string())?;
        check(text.to_lowercase().contains("pong"), || {
            "pong not found in the pane".into()
        })
    }

    async fn pause_and_resume(&self) -> Outcome {
        let id = self.id();
        let daemon = Rc::clone(&self.daemon);
        let working = tokio::task::spawn_local({
            let id = id.clone();
            async move {
                daemon
                    .prompt_pane_session(&id, WORK_PROMPT, PROMPT_TIMEOUT_MS, true)
                    .await
            }
        });
        self.wait_for_state(&id, &["working"]).await?;
        let paused = self.socket_text(json!({"method": "pause"})).await?;
        check(paused == r#"{"ok":true,"result":{"paused":true}}"#, || {
            format!("pause answered {paused}")
        })?;
        let settled = working
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.message().to_string())?;
        check(matches!(settled, PanePromptResult::Settled { .. }), || {
            describe_prompt(&settled)
        })?;
        let state = self
            .wait_for_state(&id, &["idle", "done", "blocked"])
            .await?;
        check(state != "blocked", || {
            "the agent is blocked after esc".into()
        })?;
        let resumed = self.socket_text(json!({"method": "resume"})).await?;
        check(
            resumed == r#"{"ok":true,"result":{"paused":false}}"#,
            || format!("resume answered {resumed}"),
        )
    }

    async fn sidebar_and_focus(&self) -> Outcome {
        let pane = self.pane_id.borrow().clone().unwrap_or_default();
        let tokens = [("fleet_thread".to_string(), self.name.clone())];
        self.herdr
            .pane_report_metadata(
                &pane,
                MetadataReport {
                    source: "fleet",
                    seq: fleet::time::now_ms(),
                    ttl_ms: 60_000,
                    agent: self.kind.as_str(),
                    display_agent: &self.name,
                    tokens: &tokens,
                },
            )
            .await
            .map_err(|error| error.message)?;
        let id = self.id();
        let jumped = self
            .socket_text(json!({"method": "jump", "params": {"session": id}}))
            .await?;
        let wanted = json!({"ok": true, "result": {"session": id, "name": self.name}}).to_string();
        check(jumped == wanted, || format!("jump answered {jumped}"))?;
        match &self.app {
            Some(app) => self.shown_in_app(app, &pane).await,
            None => Ok(()),
        }
    }

    async fn shown_in_app(&self, app: &Path, pane: &str) -> Outcome {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let output = Command::new(app)
                .arg("ls")
                .output()
                .map_err(|error| format!("{} ls: {error}", app.display()))?;
            let listed: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
            let mut terminals = listed["spaces"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|space| space["tabs"].as_array().into_iter().flatten())
                .flat_map(|tab| tab["terminals"].as_array().into_iter().flatten());
            if terminals.any(|terminal| terminal["terminal"] == pane) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "the herdr app does not show {pane}: {} ls exited {}: {}",
                    app.display(),
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn end(&self) -> Outcome {
        self.registered();
        let ended = self
            .daemon
            .end_pane_session(&self.id())
            .await
            .map_err(|error| error.message().to_string())?;
        check(ended == "ended", || {
            "the session did not end cleanly".into()
        })?;
        self.ended.set(true);
        let pane = self.pane_id.borrow().clone().unwrap_or_default();
        match self.herdr.pane_process_info(&pane).await {
            Ok(_) => return Err(format!("pane {pane} still exists")),
            Err(error) if error.code == "pane_not_found" => {}
            Err(error) => return Err(error.message),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        let alive: Vec<String> = self
            .seen
            .borrow()
            .iter()
            .filter(|pid| is_alive(**pid))
            .map(i64::to_string)
            .collect();
        check(alive.is_empty(), || {
            format!("still alive: {}", alive.join(" "))
        })?;
        match self.herdr.server_running().await {
            Ok(true) => Ok(()),
            _ => Err("the herdr server stopped answering".into()),
        }
    }

    async fn scenarios(&self) {
        self.scenario("start", self.start()).await;
        self.scenario(
            "agent descends from the registered shell",
            self.descends_from_shell(),
        )
        .await;
        if self.on_hc && !cfg!(target_os = "linux") {
            println!(
                "SKIP pane shell environment: macOS hides the environment of hc terminal processes from ps (hc_e2e checks it)"
            );
        } else {
            self.scenario("pane shell environment", async { self.shell_environment() })
                .await;
        }
        self.scenario("prompt", self.prompt()).await;
        self.scenario("read", self.read()).await;
        self.scenario("pause and resume while working", self.pause_and_resume())
            .await;
        self.scenario("sidebar tokens and focus", self.sidebar_and_focus())
            .await;
        self.scenario("end", self.end()).await;
    }

    /// The `finally` of the TS `main`: end what is left, stop the daemon and
    /// report leftovers. An error is the daemon failing to stop.
    async fn cleanup(&self, daemon_log: &RefCell<Vec<String>>) -> Result<(), String> {
        let has_session = self.session_id.borrow().is_some();
        if has_session {
            self.registered();
        }
        if has_session && !self.ended.get() {
            let ended = self.daemon.end_pane_session(&self.id()).await;
            if ended.is_err() {
                let workspace = self.workspace_id.borrow().clone();
                if let Some(workspace) = workspace {
                    let _ = self.herdr.workspace_close(&workspace).await;
                }
            }
        }
        self.daemon
            .stop()
            .await
            .map_err(|error| error.message().to_string())?;
        let leftovers: Vec<String> = self
            .seen
            .borrow()
            .iter()
            .filter(|pid| is_alive(**pid))
            .map(i64::to_string)
            .collect();
        if !leftovers.is_empty() {
            println!("LEFTOVER pids {}", leftovers.join(" "));
        }
        let pane = self.pane_id.borrow().clone();
        if let Some(pane) = pane {
            let left = self.herdr.pane_process_info(&pane).await.is_ok();
            if left {
                let workspace = self.workspace_id.borrow().clone();
                println!("LEFTOVER workspace {}", workspace.unwrap_or(pane));
            }
        }
        if self.failed.get() {
            for line in daemon_log.borrow().iter() {
                println!("daemon: {line}");
            }
        }
        Ok(())
    }
}

fn describe_prompt(result: &PanePromptResult) -> String {
    match result {
        PanePromptResult::Settled { status } => {
            json!({"outcome": "settled", "status": status.as_str()}).to_string()
        }
        PanePromptResult::Paused => json!({"outcome": "paused"}).to_string(),
        PanePromptResult::RuntimeError { code, message } => {
            json!({"outcome": "herdr-error", "code": code, "message": message}).to_string()
        }
    }
}

/// The smoke scenarios; true when none failed.
async fn run_scenarios(
    session: &str,
    kind: HarnessKind,
    binary: &Path,
    cwd: &Path,
    root: &Path,
    hc: Option<&HcTarget>,
) -> Result<bool, String> {
    let config_dir = root.join("config");
    let data_dir = root.join("data");
    let daemon_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let on_fatal_root = root.to_path_buf();
    let mut options = DaemonOptions::new(
        &config_dir,
        &data_dir,
        Rc::new(move |error| {
            println!("FAIL smoke: {}", error.message());
            let _ = fs::remove_dir_all(&on_fatal_root);
            exit(1);
        }),
    );
    options.runtime.herdr_session = Some(session.to_string());
    let hc_session = vec![("HC_SESSION".to_string(), session.to_string())];
    if hc.is_some() {
        options.runtime.hc_env = hc_session.clone();
    }
    let sink = Rc::clone(&daemon_log);
    options.log = Some(Rc::new(move |line| {
        sink.borrow_mut().push(line.to_string())
    }));
    let daemon = Rc::new(
        start_daemon(options)
            .await
            .map_err(|error| error.to_string())?,
    );
    let smoke = Smoke {
        name: format!("smoke-{}", std::process::id()),
        kind,
        cwd: cwd.to_path_buf(),
        data_dir,
        on_hc: hc.is_some(),
        app: hc.and_then(|target| target.app.clone()),
        herdr: match hc {
            Some(target) => Rc::new(create_hc(HcOptions {
                health: None,
                binary: target.binary.to_string_lossy().into_owned(),
                env: hc_session,
                notifier: LEGACY_NOTIFIER.to_string(),
                app: target
                    .app
                    .as_ref()
                    .map(|app| app.to_string_lossy().into_owned()),
            })),
            None => Rc::new(create_herdr(HerdrOptions {
                binary: binary.to_string_lossy().into_owned(),
                session: Some(session.to_string()),
                env: Vec::new(),
            })),
        },
        daemon,
        seen: RefCell::new(HashSet::new()),
        failed: std::cell::Cell::new(false),
        ended: std::cell::Cell::new(false),
        shell_pid: std::cell::Cell::new(0),
        session_id: RefCell::new(None),
        pane_id: RefCell::new(None),
        workspace_id: RefCell::new(None),
    };
    smoke.scenarios().await;
    smoke.cleanup(&daemon_log).await?;
    Ok(!smoke.failed.get())
}

/// The environment of a process, as text to search in.
#[cfg(target_os = "linux")]
fn environment_of(pid: i64) -> Result<String, String> {
    let path = format!("/proc/{pid}/environ");
    let bytes = std::fs::read(&path).map_err(|error| format!("{path}: {error}"))?;
    Ok(String::from_utf8_lossy(&bytes).replace('\0', "\n"))
}

#[cfg(not(target_os = "linux"))]
fn environment_of(pid: i64) -> Result<String, String> {
    let output = Command::new("ps")
        .args(["-E", "-p", &pid.to_string(), "-o", "command="])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("Command failed: ps -E -p {pid} -o command="));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let values = match parse_string_options(
        &argv,
        &["session", "kind", "cwd", "herdr", "hc", "herdr-app"],
    ) {
        Ok(values) => values,
        Err(message) => {
            eprintln!("TypeError [ERR_PARSE_ARGS_INVALID]: {message}");
            exit(1);
        }
    };
    let session = match values.get("session") {
        Some(session) if !session.is_empty() => session.as_str(),
        _ => usage("--session is required"),
    };
    if session == "default" {
        usage("refusing to smoke the default herdr session");
    }
    let hc = values
        .get("hc")
        .filter(|hc| !hc.is_empty())
        .map(|hc| HcTarget {
            binary: resolve(hc),
            app: values
                .get("herdr-app")
                .filter(|app| !app.is_empty())
                .map(|app| resolve(app)),
        });
    let kind_text = values.get("kind").map_or("claude", String::as_str);
    let Some(kind) = KINDS
        .iter()
        .find(|(name, _)| *name == kind_text)
        .map(|(_, kind)| *kind)
    else {
        usage(&format!("unknown --kind {kind_text}"));
    };
    let binary = match (&hc, values.get("herdr").filter(|herdr| !herdr.is_empty())) {
        (Some(target), _) => Some(target.binary.clone()),
        (None, Some(herdr)) => Some(resolve(herdr)),
        (None, None) => on_path("herdr"),
    };
    let Some(binary) = binary.filter(|binary| binary.is_absolute()) else {
        usage("herdr is not on PATH; pass --herdr");
    };
    let cwd = match values.get("cwd") {
        Some(cwd) => resolve(cwd),
        None => std::env::current_dir().unwrap_or_default(),
    };

    let root = std::env::temp_dir().join(format!("fleet-smoke-{}", std::process::id()));
    let config_dir = root.join("config");
    let setup = fs::create_dir_all(&config_dir).and_then(|()| {
        let node = std::env::current_exe().unwrap_or_default();
        fs::write(
            config_dir.join("fleet.toml"),
            match &hc {
                Some(target) => format!(
                    "timezone = \"Europe/Paris\"\nruntime = \"hc\"\n[binaries]\nnode = \"{}\"\nherdr = \"/usr/bin/false\"\nhc = \"{}\"\n{}",
                    node.display(),
                    target.binary.display(),
                    target.app.as_ref().map_or(String::new(), |app| format!(
                        "herdr-app = \"{}\"\n",
                        app.display()
                    ))
                ),
                None => format!(
                    "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\n",
                    node.display(),
                    binary.display()
                ),
            },
        )
    });
    if let Err(error) = setup {
        println!("FAIL smoke: {error}");
        let _ = fs::remove_dir_all(&root);
        exit(1);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let local = tokio::task::LocalSet::new();
    let outcome = local.block_on(
        &runtime,
        run_scenarios(session, kind, &binary, &cwd, &root, hc.as_ref()),
    );
    let _ = fs::remove_dir_all(&root);
    match outcome {
        Ok(passed) => exit(i32::from(!passed)),
        Err(message) => {
            println!("FAIL smoke: {message}");
            exit(1);
        }
    }
}
