//! The session helpers the CLI-driven tests share: `session` runs `fleet`
//! commands inside a one-shot harness session, `owner` runs the CLI as the
//! owner. Loaded by `#[path = "common/sessions.rs"] mod sessions;`.
#![allow(dead_code)]

use fleet::cli::run::{Output, run as fleet_run};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{Daemon, DaemonOneShotResult, OneShotRequest};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// One command the fake harness ran: `Captured` of the TS helpers.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub status: i64,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    /// `json(ran)`: the stdout of a command that exited 0.
    pub fn json(&self) -> Value {
        assert_eq!(self.status, 0, "command failed: {self:?}");
        serde_json::from_str(&self.stdout).expect("json stdout")
    }

    pub fn err(&self) -> &str {
        self.stderr.trim()
    }
}

pub fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_string()).collect()
}

/// `file(content)`: input files that live as long as this value.
pub struct Files(TempDir);

impl Files {
    pub fn new() -> Self {
        Self(crate::common::temp_dir())
    }

    pub fn file(&self, content: &str) -> String {
        let dir = tempfile::Builder::new()
            .tempdir_in(self.0.path())
            .expect("input dir");
        let path = dir.keep().join("input");
        fs::write(&path, content).expect("write input");
        path.to_string_lossy().into_owned()
    }
}

impl Default for Files {
    fn default() -> Self {
        Self::new()
    }
}

/// `session(daemon, agent, commands, cwd)` through `runOneShot`.
pub async fn session_in(
    daemon: &Daemon,
    agent: Option<&str>,
    commands: &[Vec<String>],
    cwd: &Path,
) -> (Vec<Ran>, String) {
    let result = daemon
        .run_one_shot(OneShotRequest {
            label: Default::default(),
            ask: None,
            harness: HarnessProfile {
                kind: HarnessKind::Claude,
                model: None,
                args: None,
                context_limit: None,
            },
            prompt: format!("run {}", serde_json::to_string(commands).expect("json")),
            cwd: cwd.to_string_lossy().into_owned(),
            timeout_ms: 60_000,
            agent: agent.map(str::to_string),
            chain: None,
            stack: None,
        })
        .await
        .expect("run one shot");
    let DaemonOneShotResult::Done { result, session_id } = result else {
        panic!("session paused");
    };
    let text = match (&result.outcome, &result.text) {
        (fleet::harness::run::OneShotOutcome::Ok, Some(text)) if !text.is_empty() => text.clone(),
        _ => panic!("session failed: {result:?}"),
    };
    let entries: Vec<Value> = serde_json::from_str(&text).expect("ran json");
    let ran = entries
        .iter()
        .map(|entry| Ran {
            status: entry["status"].as_i64().unwrap_or(-1),
            stdout: entry["stdout"].as_str().unwrap_or("").to_string(),
            stderr: entry["stderr"].as_str().unwrap_or("").to_string(),
        })
        .collect();
    (ran, session_id.unwrap_or_default())
}

pub async fn session(
    daemon: &Daemon,
    agent: Option<&str>,
    commands: &[Vec<String>],
) -> (Vec<Ran>, String) {
    let cwd = crate::common::temp_dir();
    session_in(daemon, agent, commands, cwd.path()).await
}

#[derive(Default)]
struct Sink {
    stdout: String,
    stderr: String,
}

impl Output for Sink {
    fn stdout(&mut self, text: &str) {
        self.stdout.push_str(text);
    }

    fn stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }
}

/// `owner(socketPath, args)`: the CLI as the owner, off the runtime thread.
pub async fn owner(socket: &Path, args: &[&str]) -> Ran {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    let env: HashMap<String, String> = HashMap::from([(
        "FLEET_SOCKET".to_string(),
        socket.to_string_lossy().into_owned(),
    )]);
    tokio::task::spawn_blocking(move || {
        let mut sink = Sink::default();
        let status = fleet_run(&args, &|name| env.get(name).cloned(), &mut sink);
        Ran {
            status: i64::from(status),
            stdout: sink.stdout,
            stderr: sink.stderr,
        }
    })
    .await
    .expect("join owner")
}
