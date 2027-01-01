//! Port of `test/pane.test.ts`. The TS exports `FAKE_HERDR_DIR` for the
//! whole process; here the daemon runs a wrapper that sets it. `setState`
//! writes the fake's `state.json`.

mod common;
#[path = "common/fake_runtime.rs"]
mod fake_runtime;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{FleetFixture, temp_dir, write_fleet};
use fixtures::{bound_herdr, raw_rows};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{
    Daemon, DaemonOneShotResult, DaemonOptions, OneShotRequest, start_daemon,
};
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus, pane_args};
use fleet::daemon::socket::CallError;
use fleet::peer::native::{self, LibcNative, Native, NativeError, ProcessInfo, ProcessTable};
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewThread, SessionLabel, SessionStage, Storage, ThreadFields, ThreadState,
};
use platform::{FakeHerdr, fake_herdr, install_fake_harness, is_alive, node_path, wait_for};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Rig {
    fake: FakeHerdr,
    setup: Setup,
    lines: Rc<RefCell<Vec<String>>>,
    _harness: TempDir,
}

fn rig_with(agents: Option<Vec<(String, String)>>) -> Rig {
    let fake = fake_herdr();
    let harness_dir = temp_dir();
    let harness = install_fake_harness(harness_dir.path());
    let herdr = bound_herdr(&fake.binary, &fake.dir);
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node_path().display(),
            herdr.display(),
            harness.display()
        )),
        agents,
        projects: None,
    });
    Rig {
        fake,
        setup: Setup::with_fleet(fleet),
        lines: Rc::default(),
        _harness: harness_dir,
    }
}

fn rig() -> Rig {
    rig_with(None)
}

impl Rig {
    fn options(&self) -> DaemonOptions {
        let mut options = self.setup.options();
        let sink = Rc::clone(&self.lines);
        options.log = Some(
            self.setup
                .log_sink(move |line: &str| sink.borrow_mut().push(line.to_string())),
        );
        options
    }

    fn data(&self) -> PathBuf {
        self.setup.data_dir()
    }

    fn has_line(&self, line: &str) -> bool {
        self.lines.borrow().iter().any(|entry| entry == line)
    }

    fn any_line(&self, part: &str) -> bool {
        self.lines.borrow().iter().any(|entry| entry.contains(part))
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.fake.calls()
    }

    fn closes(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| call.join(" ").starts_with("workspace close"))
            .count()
    }

    fn state(&self) -> Value {
        self.fake.state()
    }

    fn set_state(&self, state: &Value) {
        self.fake.set_state(state);
    }

    fn shell_of(&self, workspace: &str) -> i32 {
        self.state()["workspaces"][workspace]["shellPid"]
            .as_i64()
            .unwrap_or(0) as i32
    }

    fn agent_pid(&self, workspace: &str) -> i32 {
        let shell = self.shell_of(workspace);
        native::list_pids()
            .expect("pids")
            .into_iter()
            .find(|pid| native::process_info(*pid).is_some_and(|info| info.ppid == shell))
            .unwrap_or(0)
    }

    fn row(&self, id: &str) -> Option<Map<String, Value>> {
        raw_rows(&self.data(), "SELECT * FROM sessions WHERE id = ?", &[&id])
            .into_iter()
            .next()
    }

    fn outcomes(&self) -> Vec<Value> {
        raw_rows(
            &self.data(),
            "SELECT outcome FROM sessions ORDER BY started_at",
            &[],
        )
        .into_iter()
        .map(|row| row["outcome"].clone())
        .collect()
    }

    fn outcome_of(&self, id: &str) -> Option<String> {
        self.row(id)
            .and_then(|row| row["outcome"].as_str().map(str::to_string))
    }

    fn session_count(&self) -> i64 {
        raw_rows(&self.data(), "SELECT count(*) AS n FROM sessions", &[])[0]["n"]
            .as_i64()
            .expect("count")
    }

    async fn owner(&self, method: &str) -> Value {
        call(&self.setup.socket(), json!({ "method": method })).await
    }

    fn kill(&self, pid: i32) {
        let _ = native::kill(pid, libc::SIGKILL);
    }
}

fn pane(cwd: &Path, name: &str) -> PaneRequest {
    PaneRequest {
        label: Default::default(),
        name: name.into(),
        harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: Some("m1".into()),
            args: Some(vec!["--x".into()]),
            context_limit: None,
        },
        cwd: cwd.to_string_lossy().into_owned(),
        timeout_ms: None,
        agent: None,
        thread: None,
    }
}

fn session_id(result: &PaneStartResult) -> String {
    match result {
        PaneStartResult::Started { session_id } | PaneStartResult::Blocked { session_id } => {
            session_id.clone()
        }
        other => panic!("no session: {other:?}"),
    }
}

async fn start(daemon: &Daemon, cwd: &Path, name: &str) -> String {
    session_id(
        &daemon
            .start_pane_session(pane(cwd, name))
            .await
            .expect("start"),
    )
}

/// A killed orphan keeps its process id until init reaps it.
async fn alive_gone(condition: impl FnMut() -> bool) {
    wait_for(condition, 1000).await;
}

fn refusal(id: &str) -> String {
    format!(
        r#"{{"ok":false,"code":"forbidden","error":"owner action refused: caller descends from fleet session {id}; run it from a terminal outside fleet panes"}}"#
    )
}

fn prompt_idle() -> PanePromptResult {
    PanePromptResult::Settled {
        status: AgentStatus::Idle,
    }
}

async fn read1(daemon: &Daemon, id: &str) -> String {
    daemon
        .read_pane_session(id, "recent", 1)
        .await
        .expect("read")
}

fn is_range(error: &CallError) -> bool {
    matches!(error, CallError::Range(_))
}

fn failed(error: &str) -> PaneStartResult {
    PaneStartResult::Failed {
        error: error.into(),
    }
}

async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

fn row_args(rig: &Rig, id: &str) -> Value {
    let row = rig.row(id).expect("row");
    serde_json::from_str(row["args"].as_str().expect("args")).expect("json")
}

// it: names a Claude Code pane for Remote Control unless its profile names it, and leaves other harnesses alone
#[test]
fn names_a_claude_code_pane_for_remote_control_unless_its_profile_names_it() {
    let profile = |kind: HarnessKind, args: &[&str]| HarnessProfile {
        kind,
        model: None,
        args: Some(args.iter().map(|arg| (*arg).to_string()).collect()),
        context_limit: None,
    };
    assert_eq!(
        pane_args(&profile(HarnessKind::Claude, &["--x"]), "fleet:a"),
        ["--x", "--name", "fleet:a"]
    );
    for named in [&["-n", "mine"][..], &["--name", "mine"], &["--name=mine"]] {
        assert_eq!(
            pane_args(&profile(HarnessKind::Claude, named), "fleet:a"),
            named
        );
    }
    assert_eq!(
        pane_args(&profile(HarnessKind::Codex, &[]), "fleet:a"),
        ["-c", "check_for_update_on_startup=false"]
    );
    assert_eq!(
        pane_args(&profile(HarnessKind::Pi, &[]), "fleet:a"),
        Vec::<String>::new()
    );
}
// it: starts an agent in a new workspace, registers the shell and ends it
#[test]
fn starts_an_agent_in_a_new_workspace_registers_the_shell_and_ends_it() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let result = daemon
            .start_pane_session(pane(cwd.path(), "a"))
            .await
            .expect("start");
        let id = session_id(&result);
        assert!(matches!(result, PaneStartResult::Started { .. }));
        let calls = rig.calls();
        assert_eq!(
            calls[..3],
            [vec!["--version"], vec!["status"], vec!["agent", "get", "a"]]
        );
        let path = std::env::var("PATH").unwrap_or_default();
        let expected: Vec<String> = [
            "workspace".to_string(),
            "create".into(),
            "--cwd".into(),
            cwd.path().to_string_lossy().into_owned(),
            "--label".into(),
            "fleet:a".into(),
            "--env".into(),
            format!("PATH={}:{path}", rig.data().join("bin").display()),
            "--env".into(),
            format!("FLEET_SESSION_ID={id}"),
            "--env".into(),
            format!("FLEET_SOCKET={}", daemon.socket_path.display()),
            "--no-focus".into(),
        ]
        .into();
        assert_eq!(calls[3], expected);
        assert_eq!(calls[4], ["pane", "process-info", "--pane", "w1:p1"]);
        assert_eq!(
            calls[5],
            [
                "agent",
                "start",
                "a",
                "--kind",
                "claude",
                "--pane",
                "w1:p1",
                "--timeout",
                "30000",
                "--",
                "--model",
                "m1",
                "--x",
                "--name",
                "fleet:a"
            ]
        );
        assert_eq!(
            row_args(&rig, &id),
            json!(["--model", "m1", "--x", "--name", "fleet:a"])
        );
        let shell = rig.shell_of("w1");
        let row = rig.row(&id).expect("row");
        assert_eq!(row["kind"], "pane");
        assert_eq!(row["harness"], "claude");
        assert_eq!(row["agent_name"], "a");
        assert_eq!(row["cwd"], json!(cwd.path().to_string_lossy()));
        assert_eq!(row["workspace_id"], "w1");
        assert_eq!(row["pane_id"], "w1:p1");
        assert_eq!(row["pid"], json!(shell));
        assert_eq!(
            row["pid_started_at_ms"].as_f64(),
            native::process_info(shell).map(|info| info.started_at_ms)
        );
        assert!(row["ended_at"].is_null());
        let agent = rig.agent_pid("w1");
        assert!(agent > 0);
        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "ended");
        assert_eq!(
            rig.calls().last().expect("call"),
            &["workspace", "close", "w1"]
        );
        alive_gone(|| !is_alive(shell.into()) && !is_alive(agent.into())).await;
        assert_eq!(rig.row(&id).expect("row")["outcome"], "ended");
        assert!(is_range(
            &daemon.end_pane_session(&id).await.expect_err("range")
        ));
        daemon.stop().await.expect("stop");
    });
}

// it: retries the agent start while the new pane's shell is not at its prompt yet
#[test]
fn retries_the_agent_start_while_the_new_panes_shell_is_not_at_its_prompt_yet() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        rig.fake.set("start-busy.json", &json!({ "remaining": 2 }));
        let cwd = temp_dir();
        let result = daemon
            .start_pane_session(pane(cwd.path(), "a"))
            .await
            .expect("start");
        assert!(matches!(result, PaneStartResult::Started { .. }));
        let starts: Vec<String> = rig
            .calls()
            .iter()
            .filter(|call| call[0] == "agent" && call[1] == "start")
            .map(|call| call.join(" "))
            .collect();
        assert_eq!(starts.len(), 3);
        assert_eq!(
            starts
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            1
        );
        assert_eq!(
            daemon
                .end_pane_session(&session_id(&result))
                .await
                .expect("end"),
            "ended"
        );
        daemon.stop().await.expect("stop");
    });
}

// it: gives the pane the harness homes set in [homes] and reads its context size from the transcript
#[test]
fn gives_the_pane_the_harness_homes_set_in_homes_and_reads_its_context_size_from_the_transcript() {
    run(async {
        let rig = rig();
        let home = temp_dir().path().join("claude-home");
        let toml = rig.setup.config_dir().join("fleet.toml");
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(toml)
            .expect("toml");
        write!(file, "[homes]\nclaude = \"{}\"\n", home.display()).expect("append");
        let path = std::env::var("PATH").unwrap_or_default();
        let supplied_home = rig.data().join("isolated-home");
        let supplied_codex = rig.data().join("isolated-codex");
        let mut options = rig.options();
        options.environment = Some(vec![
            ("PATH".into(), path.clone()),
            ("HOME".into(), supplied_home.display().to_string()),
            ("CODEX_HOME".into(), supplied_codex.display().to_string()),
            (
                "CLAUDE_CONFIG_DIR".into(),
                supplied_home.join("claude").display().to_string(),
            ),
        ]);
        let daemon = start_daemon(options).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let calls = rig.calls();
        let create = calls
            .iter()
            .find(|call| call.join(" ").starts_with("workspace create"))
            .expect("create");
        let envs: Vec<String> = create
            .iter()
            .enumerate()
            .filter(|(index, _)| *index > 0 && create[index - 1] == "--env")
            .map(|(_, arg)| arg.clone())
            .collect();
        assert_eq!(
            envs,
            [
                format!("PATH={}:{path}", rig.data().join("bin").display()),
                format!("HOME={}", supplied_home.display()),
                format!("CLAUDE_CONFIG_DIR={}", home.display()),
                format!("CODEX_HOME={}", supplied_codex.display()),
                format!("FLEET_SESSION_ID={id}"),
                format!("FLEET_SOCKET={}", daemon.socket_path.display()),
            ]
        );
        assert_eq!(daemon.pane_context_size(&id).await.expect("size"), None);
        let real = std::fs::canonicalize(cwd.path()).expect("real");
        let slug: String = real
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let dir = home.join("projects").join(slug);
        std::fs::create_dir_all(&dir).expect("dir");
        let transcript = dir.join("s.jsonl");
        std::fs::write(
            &transcript,
            format!(
                "{}\n",
                json!({"type":"assistant","cwd":real.to_string_lossy(),"message":{"usage":{"input_tokens":4,"cache_creation_input_tokens":1000,"cache_read_input_tokens":9000,"output_tokens":6}}})
            ),
        )
        .expect("transcript");
        let size = daemon
            .pane_context_size(&id)
            .await
            .expect("size")
            .expect("some");
        assert_eq!(size.tokens, 10010);
        assert_eq!(size.transcript, transcript.to_string_lossy());
        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "ended");
        assert_eq!(
            daemon
                .pane_context_size(&id)
                .await
                .expect("size")
                .expect("some")
                .tokens,
            10010
        );
        let error = daemon.pane_context_size("nope").await.expect_err("unknown");
        assert_eq!(error.message(), "unknown pane session nope");
        let shot = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: HarnessProfile {
                    kind: HarnessKind::Claude,
                    model: None,
                    args: None,
                    context_limit: None,
                },
                prompt: "reply done".into(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 60_000,
                agent: None,
                chain: None,
                stack: None,
            })
            .await
            .expect("shot");
        let DaemonOneShotResult::Done {
            session_id: Some(one),
            ..
        } = shot
        else {
            panic!("no one-shot session: {shot:?}");
        };
        let error = daemon.pane_context_size(&one).await.expect_err("unknown");
        assert_eq!(error.message(), format!("unknown pane session {one}"));
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn reads_codex_transcripts_from_the_environment_supplied_to_the_pane() {
    run(async {
        for explicit in [false, true] {
            let rig = rig();
            let home = rig.data().join("isolated-home");
            let path = std::env::var("PATH").unwrap_or_default();
            let mut env = vec![
                ("PATH".into(), path),
                ("HOME".into(), home.display().to_string()),
            ];
            let codex = if explicit {
                let codex = rig.data().join("isolated-codex");
                env.push(("CODEX_HOME".into(), codex.display().to_string()));
                codex
            } else {
                home.join(".codex")
            };
            let mut options = rig.options();
            options.environment = Some(env);
            let daemon = start_daemon(options).await.expect("start");
            let cwd = temp_dir();
            let mut request = pane(cwd.path(), "a");
            request.harness.kind = HarnessKind::Codex;
            let id = session_id(&daemon.start_pane_session(request).await.expect("pane"));
            assert!(daemon.pane_context_size(&id).await.unwrap().is_none());

            let date = jiff::Timestamp::now()
                .to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y/%m/%d")
                .to_string();
            let folder = codex.join("sessions").join(date);
            std::fs::create_dir_all(&folder).unwrap();
            let transcript = folder.join("rollout-test.jsonl");
            let header = json!({"type":"session_meta","payload":{"cwd":cwd.path()}});
            let usage = json!({"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":42}}}});
            std::fs::write(&transcript, format!("{header}\n{usage}\n")).unwrap();
            let size = daemon
                .pane_context_size(&id)
                .await
                .unwrap()
                .expect("transcript");
            assert_eq!(size.tokens, 42);
            assert_eq!(size.transcript, transcript.to_string_lossy());
            daemon.stop().await.expect("stop");
        }
    });
}

// it: rejects bad requests and refuses before any row
#[test]
fn rejects_bad_requests_and_refuses_before_any_row() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let mut bads = Vec::new();
        for mutate in [0, 1, 2, 3] {
            let mut bad = pane(cwd.path(), "a");
            match mutate {
                0 => bad.name = "A".into(),
                1 => bad.name = format!("a{}", "b".repeat(32)),
                2 => bad.timeout_ms = Some(0),
                _ => bad.timeout_ms = Some(300_001),
            }
            bads.push(bad);
        }
        for bad in bads {
            assert!(is_range(
                &daemon.start_pane_session(bad).await.expect_err("range")
            ));
        }
        assert!(rig.calls().is_empty());
        let relative = daemon
            .start_pane_session(pane(Path::new("relative/dir"), "a"))
            .await
            .expect("start");
        match relative {
            PaneStartResult::Failed { error } => assert!(error.contains("absolute directory")),
            other => panic!("{other:?}"),
        }
        let missing = temp_dir().path().join("missing");
        assert!(matches!(
            daemon
                .start_pane_session(pane(&missing, "a"))
                .await
                .expect("start"),
            PaneStartResult::Failed { .. }
        ));
        rig.owner("pause").await;
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            PaneStartResult::Paused
        );
        assert!(rig.calls().is_empty());
        rig.owner("resume").await;
        rig.fake.set("server-down", &json!(""));
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed("herdr server is not running")
        );
        rig.fake.clear("server-down");
        let first = daemon
            .start_pane_session(pane(cwd.path(), "a"))
            .await
            .expect("start");
        assert!(matches!(first, PaneStartResult::Started { .. }));
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed("agent name in use: a")
        );
        assert_eq!(rig.session_count(), 1);
        daemon
            .end_pane_session(&session_id(&first))
            .await
            .expect("end");
        daemon.stop().await.expect("stop");
    });
}

// it: refuses an unreadable or untested herdr version, and a start once stop() began
#[test]
fn refuses_an_unreadable_or_untested_herdr_version_and_a_start_once_stop_began() {
    run(async {
        let rig = rig();
        rig.fake
            .set("version.json", &json!({ "version": "unknown" }));
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed("unexpected herdr output: version")
        );
        rig.fake
            .set("version.json", &json!({ "version": "0.10.0" }));
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed("herdr 0.10.0 is outside the tested 0.9 series")
        );
        let stopper = Rc::clone(&daemon);
        let stopping = tokio::task::spawn_local(async move { stopper.stop().await });
        tokio::task::yield_now().await;
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed("daemon stopped")
        );
        stopping.await.expect("join").expect("stop");
        assert_eq!(rig.session_count(), 0);
    });
}

// it: reports an agent behind a dialog as blocked and keeps the session
#[test]
fn reports_an_agent_behind_a_dialog_as_blocked_and_keeps_the_session() {
    run(async {
        let rig = rig();
        rig.fake
            .set("start-mode.json", &json!({ "mode": "blocked" }));
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let result = daemon
            .start_pane_session(pane(cwd.path(), "a"))
            .await
            .expect("start");
        assert!(matches!(result, PaneStartResult::Blocked { .. }));
        let id = session_id(&result);
        assert!(rig.row(&id).expect("row")["ended_at"].is_null());
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Blocked)
        );
        assert!(
            !rig.calls()
                .iter()
                .any(|call| call.iter().any(|arg| arg == "send-keys"))
        );
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn holds_a_start_stopped_on_the_folder_trust_dialog_as_blocked_until_the_agent_reports() {
    run(async {
        let rig = rig();
        rig.fake.set(
            "start-mode.json",
            &json!({
                "delayMs": 2000,
                "screen": "Do you trust the files in this folder?\n❯ No, exit\n  Yes, I trust this folder\nEnter to confirm · Esc to cancel\n"
            }),
        );
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let mut quick = pane(cwd.path(), "a");
        quick.timeout_ms = Some(50);
        let result = daemon.start_pane_session(quick).await.expect("start");
        assert!(matches!(result, PaneStartResult::Blocked { .. }));
        let id = session_id(&result);
        assert!(rig.row(&id).expect("row")["ended_at"].is_null());
        assert_eq!(rig.closes(), 0);
        assert!(rig.any_line(&format!("pane session {id}: the agent shows a dialog")));
        rig.fake.set(
            "pane-report.json",
            &json!({ "foreground": std::process::id() }),
        );
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Blocked)
        );
        rig.fake.clear("pane-report.json");
        let deadline = Instant::now() + Duration::from_secs(5);
        while daemon.pane_session_state(&id).await.expect("state")
            != PaneStatus::Agent(AgentStatus::Idle)
        {
            assert!(
                Instant::now() <= deadline,
                "the agent's own status never won"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn fails_a_start_whose_screen_only_prints_the_trust_phrase() {
    run(async {
        let rig = rig();
        for screen in [
            "Yes, I trust this folder\n",
            "❯ No, exit\n  Yes, I trust this folder\nEnter to confirm · Esc to cancel\nstill loading\n",
            "Default: No, exit\nConfigured: Yes, I trust this folder\nEnter to confirm setup\n",
            "❯ No, exit\nnote\n  Yes, I trust this folder\nEnter to confirm · Esc to cancel\n",
        ] {
            rig.fake.set(
                "start-mode.json",
                &json!({ "delayMs": 10000, "screen": screen }),
            );
            let daemon = start_daemon(rig.options()).await.expect("start");
            let cwd = temp_dir();
            let mut quick = pane(cwd.path(), "a");
            quick.timeout_ms = Some(50);
            let result = daemon.start_pane_session(quick).await.expect("start");
            assert!(
                matches!(result, PaneStartResult::Failed { .. }),
                "{screen:?}: {result:?}"
            );
            daemon.stop().await.expect("stop");
        }
    });
}

#[test]
fn reads_a_dialog_pane_as_gone_once_the_shell_is_back_in_front() {
    run(async {
        let rig = rig();
        rig.fake.set(
            "start-mode.json",
            &json!({ "delayMs": 10000, "screen": "Do you trust the files in this folder?\n❯ No, exit\n  Yes, I trust this folder\nEnter to confirm · Esc to cancel\n" }),
        );
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let mut quick = pane(cwd.path(), "a");
        quick.timeout_ms = Some(50);
        let result = daemon.start_pane_session(quick).await.expect("start");
        assert!(matches!(result, PaneStartResult::Blocked { .. }));
        let id = session_id(&result);
        rig.fake
            .set("pane-report.json", &json!({ "foreground": null }));
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Blocked)
        );
        rig.fake
            .set("pane-report.json", &json!({ "foreground": "shell" }));
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Gone
        );
        rig.fake.set(
            "pane-report.json",
            &json!({ "foreground": std::process::id() }),
        );
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Gone
        );
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

// it: fails and cleans up when the pane shell does not lead its own group and session
#[test]
fn fails_and_cleans_up_when_the_pane_shell_does_not_lead_its_own_group_and_session() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let me = std::process::id();
        rig.fake.set("pane-report.json", &json!({ "shellPid": me }));
        let cwd = temp_dir();
        let mut request = pane(cwd.path(), "a");
        request.label = SessionLabel {
            profile: Some("fable".into()),
            stage: Some(SessionStage::Plan),
            follow_up: false,
            launch: None,
        };
        assert_eq!(
            daemon.start_pane_session(request).await.expect("start"),
            failed(&format!(
                "the pane shell {me} does not lead its own process group and session"
            ))
        );
        assert_eq!(rig.outcomes(), [json!("spawn-failed")]);
        let labels = raw_rows(&rig.data(), "SELECT profile, stage FROM sessions", &[]);
        assert_eq!(labels[0]["profile"], json!("fable"));
        assert_eq!(labels[0]["stage"], json!("plan"));
        assert_eq!(
            rig.calls().last().expect("call"),
            &["workspace", "close", "w1"]
        );
        assert!(is_alive(me.into()));
        daemon.stop().await.expect("stop");
    });
}

struct Skewed {
    pid: i32,
    skew: Rc<Cell<i64>>,
}

impl ProcessTable for Skewed {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        let info = native::process_info(pid)?;
        if pid != self.pid {
            return Some(info);
        }
        self.skew.set(self.skew.get() + 1);
        Some(ProcessInfo {
            started_at_ms: info.started_at_ms + self.skew.get() as f64,
            ..info
        })
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        native::list_pids()
    }
}

impl Native for Skewed {
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
        LibcNative.peer_pid(fd)
    }
}

// it: fails a pane shell that predates the workspace or changes while registering
#[test]
fn fails_a_pane_shell_that_predates_the_workspace_or_changes_while_registering() {
    run(async {
        let mut command = std::process::Command::new(node_path());
        command
            .args(["-e", "setInterval(() => {}, 1000)"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        native::detach_session(&mut command);
        let other = platform::TrackedChild(command.spawn().expect("spawn"));
        let pid = other.0.id() as i32;
        wait_for(
            || native::process_info(pid).is_some_and(|info| info.sid == pid),
            10_000,
        )
        .await;
        let skew = Rc::new(Cell::new(-5000));
        let rig = rig();
        let mut options = rig.options();
        {
            let skew = Rc::clone(&skew);
            options.native = Some(Rc::new(move || {
                Ok(Rc::new(Skewed {
                    pid,
                    skew: Rc::clone(&skew),
                }) as Rc<dyn Native>)
            }));
        }
        let daemon = start_daemon(options).await.expect("start");
        rig.fake
            .set("pane-report.json", &json!({ "shellPid": pid }));
        let cwd = temp_dir();
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed(&format!("the pane shell {pid} predates the workspace"))
        );
        skew.set(60_000);
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed(&format!("the pane shell {pid} changed while registering"))
        );
        assert_eq!(
            rig.outcomes(),
            [json!("spawn-failed"), json!("spawn-failed")]
        );
        assert_eq!(rig.closes(), 2);
        daemon.stop().await.expect("stop");
        assert!(is_alive(pid.into()));
    });
}

// it: fails a start whose shell dies while the agent starts, with or without a dialog
#[test]
fn fails_a_start_whose_shell_dies_while_the_agent_starts_with_or_without_a_dialog() {
    run(async {
        let rig = rig();
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let mut agents = Vec::new();
        for (workspace, mode) in [
            ("w1", json!({ "delayMs": 800 })),
            ("w2", json!({ "mode": "blocked", "delayMs": 800 })),
        ] {
            rig.fake.set("start-mode.json", &mode);
            let cwd = temp_dir();
            let runner = Rc::clone(&daemon);
            let path = cwd.path().to_path_buf();
            let pending = tokio::task::spawn_local(async move {
                runner.start_pane_session(pane(&path, "a")).await
            });
            let needle = format!("{workspace}:p1");
            wait_for(
                || {
                    rig.calls()
                        .iter()
                        .any(|call| call.iter().any(|arg| arg.contains(&needle)))
                },
                10_000,
            )
            .await;
            wait_for(|| rig.agent_pid(workspace) > 0, 10_000).await;
            agents.push(rig.agent_pid(workspace));
            sleep(250).await;
            rig.kill(rig.shell_of(workspace));
            assert_eq!(
                pending.await.expect("join").expect("start"),
                failed("the pane shell exited")
            );
        }
        assert_eq!(
            rig.outcomes(),
            [json!("spawn-failed"), json!("spawn-failed")]
        );
        assert_eq!(rig.closes(), 2);
        alive_gone(|| agents.iter().all(|agent| !is_alive((*agent).into()))).await;
        daemon.stop().await.expect("stop");
    });
}

// it: reads the herdr version once, and fails a pane whose shell or agent cannot be proven
#[test]
fn reads_the_herdr_version_once_and_fails_a_pane_whose_shell_or_agent_cannot_be_proven() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        rig.fake
            .set("pane-report.json", &json!({ "shellPid": null }));
        assert_eq!(
            daemon
                .start_pane_session(pane(cwd.path(), "a"))
                .await
                .expect("start"),
            failed("the pane reports no shell pid")
        );
        assert_eq!(rig.closes(), 1);
        for foreground in [json!("shell"), json!(std::process::id())] {
            rig.fake
                .set("pane-report.json", &json!({ "foreground": foreground }));
            assert_eq!(
                daemon
                    .start_pane_session(pane(cwd.path(), "a"))
                    .await
                    .expect("start"),
                failed("the agent does not run inside the pane shell")
            );
        }
        assert_eq!(rig.closes(), 3);
        rig.fake.clear("pane-report.json");
        rig.fake.set("start-mode.json", &json!({ "delayMs": 1000 }));
        let mut quick = pane(cwd.path(), "a");
        quick.timeout_ms = Some(50);
        assert_eq!(
            daemon.start_pane_session(quick).await.expect("start"),
            failed("agent a did not start")
        );
        assert_eq!(rig.closes(), 4);
        rig.fake.set(
            "start-mode.json",
            &json!({
                "delayMs": 1000,
                "screen": "$ pi --model glm-5.3\n\nModel \"glm-5.3\" is ambiguous\n  pick zai/glm-5.3\n"
            }),
        );
        let mut quick = pane(cwd.path(), "a");
        quick.timeout_ms = Some(50);
        let shown = "agent a did not start; the pane shows: $ pi --model glm-5.3 / Model \"glm-5.3\" is ambiguous / pick zai/glm-5.3";
        assert_eq!(
            daemon.start_pane_session(quick).await.expect("start"),
            failed(shown)
        );
        assert!(rig.any_line(&format!("failed to start: {shown}")));
        assert_eq!(rig.closes(), 5);
        let long = "é".repeat(600);
        rig.fake.set(
            "start-mode.json",
            &json!({ "delayMs": 1000, "screen": long }),
        );
        let mut quick = pane(cwd.path(), "a");
        quick.timeout_ms = Some(50);
        assert_eq!(
            daemon.start_pane_session(quick).await.expect("start"),
            failed(&format!(
                "agent a did not start; the pane shows: {}",
                "é".repeat(500)
            ))
        );
        rig.fake.set(
            "start-mode.json",
            &json!({
                "delayMs": 1000,
                "screen": format!("$ claude {}\ngeder: E_PREFLIGHT: sp2\n", "x".repeat(600))
            }),
        );
        let mut quick = pane(cwd.path(), "a");
        quick.timeout_ms = Some(50);
        let reason = "x / geder: E_PREFLIGHT: sp2";
        let tail = format!("{}{reason}", "x".repeat(500 - reason.chars().count()));
        assert_eq!(
            daemon.start_pane_session(quick).await.expect("start"),
            failed(&format!("agent a did not start; the pane shows: {tail}"))
        );
        assert_eq!(rig.outcomes(), vec![json!("spawn-failed"); 7]);
        assert_eq!(
            rig.calls()
                .iter()
                .filter(|call| call[0] == "--version")
                .count(),
            1
        );
        assert!(is_alive(std::process::id().into()));
        daemon.stop().await.expect("stop");
    });
}

// it: names the error above a stack, once, then counts the same failure
#[test]
fn names_the_error_above_a_stack_once_then_counts_the_same_failure() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let start = async |timeout_ms| {
            let mut request = pane(cwd.path(), "a");
            request.timeout_ms = timeout_ms;
            daemon.start_pane_session(request).await.expect("start")
        };
        let dies = async |error: &str| {
            let frames = "    at Module._compile (node:internal/modules/cjs/loader:1872:14)\n";
            rig.fake.set(
                "start-mode.json",
                &json!({
                    "delayMs": 1000,
                    "screen": format!("$ claude\n{error}\n{}\nNode.js v24.19.0\n$ ", frames.repeat(1_000))
                }),
            );
            let shown = format!(
                "agent a did not start; the pane shows: $ claude / {error} / Node.js v24.19.0 / $"
            );
            assert_eq!(start(Some(50)).await, failed(&shown));
            shown
        };
        let config = dies("Error: no config").await;
        for _ in 0..3 {
            dies("Error: no config").await;
        }
        let module = dies("Error: no module").await;
        rig.fake.clear("start-mode.json");
        let id = session_id(&start(None).await);
        daemon.end_pane_session(&id).await.expect("end");
        dies("Error: no module").await;
        daemon.stop().await.expect("stop");
        let lines = rig.lines.borrow();
        let told: Vec<&str> = lines
            .iter()
            .filter_map(|line| Some(line.split_once(" for agent a failed to start: ")?.1))
            .collect();
        assert_eq!(
            told,
            [
                &config,
                "the same error 2 times in a row",
                "the same error 4 times in a row",
                &module,
                &module
            ]
        );
    });
}

// it: ends a session started while a pause landed
#[test]
fn ends_a_session_started_while_a_pause_landed() {
    run(async {
        let rig = rig();
        rig.fake.set("start-mode.json", &json!({ "delayMs": 400 }));
        rig.fake.set("close-delay.json", &json!({ "ms": 300 }));
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        let runner = Rc::clone(&daemon);
        let path = cwd.path().to_path_buf();
        let pending =
            tokio::task::spawn_local(
                async move { runner.start_pane_session(pane(&path, "a")).await },
            );
        wait_for(
            || {
                rig.calls()
                    .iter()
                    .any(|call| call.get(1).map(String::as_str) == Some("start"))
            },
            10_000,
        )
        .await;
        rig.owner("pause").await;
        assert_eq!(
            pending.await.expect("join").expect("start"),
            PaneStartResult::Paused
        );
        assert_eq!(rig.outcomes(), [json!("interrupted")]);
        assert_eq!(
            rig.calls().last().expect("call"),
            &["workspace", "close", "w1"]
        );
        rig.owner("resume").await;
        rig.fake.set(
            "start-mode.json",
            &json!({ "mode": "blocked", "delayMs": 400 }),
        );
        let runner = Rc::clone(&daemon);
        let path = cwd.path().to_path_buf();
        let blocked =
            tokio::task::spawn_local(
                async move { runner.start_pane_session(pane(&path, "a")).await },
            );
        wait_for(
            || {
                rig.calls()
                    .iter()
                    .any(|call| call.iter().any(|arg| arg.contains("w2:p1")))
            },
            10_000,
        )
        .await;
        rig.owner("pause").await;
        assert_eq!(
            blocked.await.expect("join").expect("start"),
            PaneStartResult::Paused
        );
        assert_eq!(rig.outcomes(), [json!("interrupted"), json!("interrupted")]);
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn refuses_thread_steer_from_a_worker_pane_at_the_owner_gate_and_lets_a_coordinator_reach_the_handler()
 {
    run(worker_refused_and_coordinator_reaches_handler(
        "owner thread-steer",
    ));
}

#[test]
fn refuses_thread_sleep_from_a_worker_pane_and_lets_a_coordinator_that_is_not_the_exchange_reach_the_handler()
 {
    run(worker_refused_and_coordinator_reaches_handler(
        "owner thread-sleep",
    ));
}

async fn worker_refused_and_coordinator_reaches_handler(prompt: &'static str) {
    {
        let rig = rig();
        std::fs::create_dir_all(rig.data()).expect("data dir");
        let storage = open_storage(rig.data().join("fleet.sqlite")).expect("open");
        let dirs = [("coord", None), ("worker", Some("coord"))].map(|(id, parent)| {
            let dir = temp_dir();
            storage
                .record_thread(&NewThread {
                    id: id.into(),
                    project: "p1".into(),
                    slug: id.into(),
                    repo: None,
                    dir: dir.path().to_string_lossy().into_owned(),
                    task: "Fix the login.".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: parent.map(str::to_string),
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .expect("thread");
            (id, dir)
        });
        storage.close().expect("close");
        let daemon = start_daemon(rig.options()).await.expect("start");
        let mut sessions = Vec::new();
        for (id, dir) in &dirs {
            let mut request = pane(dir.path(), id);
            request.thread = Some((*id).into());
            sessions.push(session_id(
                &daemon.start_pane_session(request).await.expect("start"),
            ));
        }
        let writer = Storage::open(rig.data().join("fleet.sqlite")).expect("writer");
        for ((id, _), session) in dirs.iter().zip(&sessions) {
            writer
                .set_thread_state(
                    id,
                    ThreadState::Working,
                    &ThreadFields {
                        session_id: Some(session.clone()),
                        error: None,
                    },
                )
                .expect("working");
        }
        let steer = |id: String| {
            let daemon = &daemon;
            async move {
                daemon
                    .prompt_pane_session(&id, prompt, 10_000, true)
                    .await
                    .expect("prompt");
                read1(daemon, &id).await
            }
        };
        let [coordinator, worker] = [sessions[0].clone(), sessions[1].clone()];
        assert_eq!(steer(worker.clone()).await, refusal(&worker));
        assert!(!steer(coordinator).await.contains("owner action refused"));
        daemon.stop().await.expect("stop");
    }
}

// it: refuses owner actions from the agent, its child and its orphan, not status
#[test]
fn refuses_owner_actions_from_the_agent_its_child_and_its_orphan_not_status() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let ask = |prompt: &'static str| {
            let daemon = &daemon;
            let id = id.clone();
            async move {
                assert_eq!(
                    daemon
                        .prompt_pane_session(&id, prompt, 10_000, true)
                        .await
                        .expect("prompt"),
                    prompt_idle()
                );
                read1(daemon, &id).await
            }
        };
        assert_eq!(ask("owner pause").await, refusal(&id));
        assert_eq!(ask("owner-child pause").await, refusal(&id));
        let orphan = ask("orphan pause").await;
        let prefix = orphan.split(' ').next().unwrap_or("");
        let orphan_pid: i32 = orphan
            .split(' ')
            .nth(1)
            .and_then(|pid| pid.parse().ok())
            .expect("pid");
        assert_eq!(prefix, "orphan");
        assert_eq!(orphan, format!("orphan {orphan_pid} {}", refusal(&id)));
        let status: Value = serde_json::from_str(&ask("owner status").await).expect("json");
        assert_eq!(status["ok"], true);
        assert_eq!(status["result"]["paused"], false);
        assert_eq!(
            rig.lines
                .borrow()
                .iter()
                .filter(|line| line.contains("refused"))
                .count(),
            3
        );
        assert_eq!(
            rig.owner("pause").await,
            json!({ "ok": true, "result": { "paused": true } })
        );
        daemon.end_pane_session(&id).await.expect("end");
        alive_gone(|| !is_alive(orphan_pid.into())).await;
        daemon.stop().await.expect("stop");
    });
}

// it: prompts, reads and reports the state, with bounds
#[test]
fn prompts_reads_and_reports_the_state_with_bounds() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Agent(AgentStatus::Idle)
        );
        assert_eq!(
            daemon
                .prompt_pane_session(&id, "reply one", 5000, true)
                .await
                .expect("p"),
            prompt_idle()
        );
        daemon
            .prompt_pane_session(&id, "reply two", 5000, true)
            .await
            .expect("p");
        let rule = "─".repeat(20);
        assert_eq!(
            daemon
                .read_pane_session(&id, "visible", 5)
                .await
                .expect("read"),
            format!("one\ntwo\n{rule}\n❯\n{rule}")
        );
        for text in ["x".repeat(256 * 1024 + 1), "--wait".into(), "-x".into()] {
            assert!(is_range(
                &daemon
                    .prompt_pane_session(&id, &text, 5000, true)
                    .await
                    .expect_err("range")
            ));
        }
        for timeout in [0, 3_600_001] {
            assert!(is_range(
                &daemon
                    .prompt_pane_session(&id, "reply x", timeout, true)
                    .await
                    .expect_err("range")
            ));
        }
        for (source, lines) in [("detection", 1), ("visible", 0), ("visible", 10_001)] {
            assert!(is_range(
                &daemon
                    .read_pane_session(&id, source, lines)
                    .await
                    .expect_err("range")
            ));
        }
        assert!(is_range(
            &daemon.pane_session_state("nope").await.expect_err("range")
        ));
        assert_eq!(
            daemon
                .prompt_pane_session(&id, "block", 5000, true)
                .await
                .expect("p"),
            PanePromptResult::Settled {
                status: AgentStatus::Blocked
            }
        );
        match daemon
            .prompt_pane_session(&id, "reply x", 5000, true)
            .await
            .expect("p")
        {
            PanePromptResult::RuntimeError { code, .. } => assert_eq!(code, "agent_blocked"),
            other => panic!("{other:?}"),
        }
        rig.owner("pause").await;
        assert_eq!(
            daemon
                .prompt_pane_session(&id, "reply x", 5000, true)
                .await
                .expect("p"),
            PanePromptResult::Paused
        );
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

// it: does nothing in herdr when the pane now belongs to another shell
#[test]
fn does_nothing_in_herdr_when_the_pane_now_belongs_to_another_shell() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let shell = rig.shell_of("w1");
        let mut state = rig.state();
        state["workspaces"]["w1"]["reportedShellPid"] = json!(std::process::id());
        rig.set_state(&state);
        let before = rig.calls().len();
        assert_eq!(
            daemon.pane_session_state(&id).await.expect("state"),
            PaneStatus::Gone
        );
        let error = daemon
            .prompt_pane_session(&id, "reply x", 5000, true)
            .await
            .expect_err("gone");
        assert_eq!(error.message(), format!("pane session {id} is gone"));
        let error = daemon
            .read_pane_session(&id, "visible", 1)
            .await
            .expect_err("gone");
        assert!(error.message().contains("is gone"));
        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "gone");
        assert!(rig.calls()[before..].iter().all(|call| call[0] == "pane"));
        assert_eq!(rig.row(&id).expect("row")["outcome"], "gone");
        alive_gone(|| !is_alive(shell.into())).await;
        assert!(is_alive(std::process::id().into()));
        daemon.stop().await.expect("stop");
    });
}

// it: closes the idle shell tabs of a live fleet workspace, never its session's pane, an agent's, a busy shell's, a shell with a suspended job or that ran exec, such as a leftover board, or a tab outside fleet
#[test]
fn closes_the_idle_shell_tabs_of_a_live_fleet_workspace_never_its_sessions_pane_an_agents_a_busy_shells_a_shell_with_a_suspended_job_or_that_ran_exec_such_as_a_leftover_board_or_a_tab_outside_fleet()
 {
    run(async {
        let job = platform::TrackedChild(
            std::process::Command::new("sleep")
                .arg("30")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("sleep"),
        );
        let rig = rig();
        let mut options = rig.options();
        options.reap_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let cwd = temp_dir();
        start(&daemon, cwd.path(), "a").await;
        let mut state = rig.state();
        state["workspaces"]["w1"]["tabs"] = json!([
            { "tabId": "w1:t2", "paneId": "w1:p2", "idle": true },
            { "tabId": "w1:t3", "paneId": "w1:p3", "idle": false },
            { "tabId": "w1:t4", "paneId": "w1:p4", "idle": true, "agent": "claude" },
            { "tabId": "w1:t5", "paneId": "w1:p5", "idle": true, "shellPid": std::process::id() },
            { "tabId": "w1:t6", "paneId": "w1:p6", "idle": true, "process": "fleet-board" },
            { "tabId": "w1:t7", "paneId": "w1:p7", "idle": true, "process": "vim" },
        ]);
        state["workspaces"]["w5"] = json!({
            "workspaceId": "w5", "paneId": "w5:p1", "tabId": "w5:t1", "label": "mine",
            "tabs": [{ "tabId": "w5:t2", "paneId": "w5:p2", "idle": true }],
        });
        rig.set_state(&state);
        wait_for(
            || rig.has_line("pane sessions: closed idle shell tab w1:t2 in w1"),
            10_000,
        )
        .await;
        sleep(200).await;
        daemon.stop().await.expect("stop");
        drop(job);
        let tabs: Vec<Vec<String>> = rig
            .calls()
            .into_iter()
            .filter(|call| call[0] == "tab")
            .collect();
        assert_eq!(tabs, [["tab", "close", "w1:t2"]]);
        let left: Vec<Value> = rig.state()["workspaces"]["w1"]["tabs"]
            .as_array()
            .expect("tabs")
            .iter()
            .map(|tab| tab["tabId"].clone())
            .collect();
        assert_eq!(
            left,
            [
                json!("w1:t3"),
                json!("w1:t4"),
                json!("w1:t5"),
                json!("w1:t6"),
                json!("w1:t7")
            ]
        );
    });
}

// it: closes only a fleet workspace whose last session ended, such as one herdr restored after a reboot
#[test]
fn closes_only_a_fleet_workspace_whose_last_session_ended_such_as_one_herdr_restored_after_a_reboot()
 {
    run(async {
        let rig = rig();
        let mut options = rig.options();
        options.reap_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let cwd = temp_dir();
        let gone = start(&daemon, cwd.path(), "a").await;
        start(&daemon, cwd.path(), "b").await;
        daemon.stop().await.expect("stop");
        let shell = rig.shell_of("w1");
        rig.kill(shell);
        alive_gone(|| !is_alive(shell.into())).await;
        let mut state = rig.state();
        state["workspaces"]["w8"] =
            json!({ "workspaceId": "w8", "paneId": "w8:p1", "label": "fleet:zz" });
        state["workspaces"]["w9"] =
            json!({ "workspaceId": "w9", "paneId": "w9:p1", "label": "fleet:a" });
        state["workspaces"]["w7"] =
            json!({ "workspaceId": "w7", "paneId": "w7:p1", "label": "mine" });
        rig.set_state(&state);
        let mut options = rig.options();
        options.reap_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let line = format!(
            "pane session {gone}: closed workspace w1, which herdr kept or restored after the session ended"
        );
        wait_for(|| rig.has_line(&line), 10_000).await;
        sleep(200).await;
        daemon.stop().await.expect("stop");
        assert!(rig.has_line(&format!("pane session {gone} ended while no daemon ran")));
        let closes: Vec<Vec<String>> = rig
            .calls()
            .into_iter()
            .filter(|call| call[0] == "workspace" && call[1] == "close")
            .collect();
        assert_eq!(closes, [["workspace", "close", "w1"]]);
        let mut names: Vec<String> = rig.state()["workspaces"]
            .as_object()
            .expect("ws")
            .keys()
            .cloned()
            .collect();
        names.sort();
        assert_eq!(names, ["w2", "w7", "w8", "w9"]);
    });
}

// it: leaves a fleet workspace that holds another pane than idle shells to it, closing only the session's pane
#[test]
fn leaves_a_fleet_workspace_that_holds_another_pane_than_idle_shells_to_it_closing_only_the_sessions_pane()
 {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let ended = start(&daemon, cwd.path(), "a").await;
        let gone = start(&daemon, cwd.path(), "b").await;
        let mut state = rig.state();
        for workspace in ["w1", "w2"] {
            state["workspaces"][workspace]["tabs"] = json!([
                { "tabId": format!("{workspace}:t2"), "paneId": format!("{workspace}:p2"), "idle": false },
                { "tabId": format!("{workspace}:t3"), "paneId": format!("{workspace}:p3"), "idle": true },
            ]);
        }
        rig.set_state(&state);
        assert_eq!(daemon.end_pane_session(&ended).await.expect("end"), "ended");
        assert!(rig.has_line(&format!(
            "pane session {ended}: closed its pane w1:p1, leaving workspace w1 to its other panes"
        )));
        daemon.stop().await.expect("stop");
        let shell = rig.shell_of("w2");
        rig.kill(shell);
        alive_gone(|| !is_alive(shell.into())).await;
        let mut options = rig.options();
        options.reap_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        wait_for(
            || rig.has_line(&format!("pane session {gone} ended while no daemon ran")),
            10_000,
        )
        .await;
        sleep(300).await;
        let closes = || -> Vec<Vec<String>> {
            rig.calls()
                .into_iter()
                .filter(|call| call.get(1).is_some_and(|verb| verb == "close"))
                .collect()
        };
        assert_eq!(closes(), [["pane", "close", "w1:p1"]]);
        let mut state = rig.state();
        state["workspaces"]["w2"]["tabs"][0]["idle"] = json!(true);
        rig.set_state(&state);
        wait_for(
            || {
                rig.has_line(&format!(
                    "pane session {gone}: closed workspace w2, which herdr kept or restored after the session ended"
                ))
            },
            10_000,
        )
        .await;
        daemon.stop().await.expect("stop");
        assert_eq!(
            rig.state()["workspaces"]["w1"]["tabs"][0]["paneId"],
            "w1:p2"
        );
    });
}

// it: labels a thread's workspace with its project and slug, and closes it, or one with the former thread id label, once its session ended
#[test]
fn labels_a_threads_workspace_with_its_project_and_slug_and_closes_it_or_one_with_the_former_thread_id_label_once_its_session_ended()
 {
    run(async {
        let rig = rig();
        std::fs::create_dir_all(rig.data()).expect("data dir");
        let storage = open_storage(rig.data().join("fleet.sqlite")).expect("open");
        let dirs = [("t1", temp_dir()), ("t2", temp_dir())];
        for (id, dir) in &dirs {
            storage
                .record_thread(&NewThread {
                    id: (*id).into(),
                    project: "p1".into(),
                    slug: format!("fix-{id}"),
                    repo: None,
                    dir: dir.path().to_string_lossy().into_owned(),
                    task: "Fix the login.".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .expect("thread");
        }
        storage.close().expect("close");
        let mut options = rig.options();
        options.reap_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let mut gone = Vec::new();
        for (id, dir) in &dirs {
            let mut request = pane(dir.path(), id);
            request.thread = Some((*id).into());
            gone.push(session_id(
                &daemon.start_pane_session(request).await.expect("start"),
            ));
        }
        daemon.stop().await.expect("stop");
        let labels: Vec<String> = rig
            .calls()
            .iter()
            .filter(|call| call[0] == "workspace" && call[1] == "create")
            .map(|call| call[5].clone())
            .collect();
        assert_eq!(labels, ["fleet:p1/fix-t1", "fleet:p1/fix-t2"]);
        let mut state = rig.state();
        state["workspaces"]["w2"]["label"] = json!("fleet:t2");
        rig.set_state(&state);
        for workspace in ["w1", "w2"] {
            let shell = rig.shell_of(workspace);
            rig.kill(shell);
            alive_gone(|| !is_alive(shell.into())).await;
        }
        let mut options = rig.options();
        options.reap_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        wait_for(
            || {
                gone.iter().enumerate().all(|(index, id)| {
                    rig.has_line(&format!(
                        "pane session {id}: closed workspace w{}, which herdr kept or restored after the session ended",
                        index + 1
                    ))
                })
            },
            10_000,
        )
        .await;
        daemon.stop().await.expect("stop");
    });
}

// it: logs once in a row that it cannot list herdr workspaces
#[test]
fn logs_once_in_a_row_that_it_cannot_list_herdr_workspaces() {
    run(async {
        let rig = rig();
        let mut options = rig.options();
        options.reap_ms = Some(30);
        rig.fake.set("server-down", &json!({}));
        let daemon = start_daemon(options).await.expect("start");
        wait_for(
            || {
                rig.calls()
                    .iter()
                    .filter(|call| call.join(" ") == "workspace list")
                    .count()
                    >= 3
            },
            10_000,
        )
        .await;
        daemon.stop().await.expect("stop");
        let logged = rig
            .lines
            .borrow()
            .iter()
            .filter(|line| line.starts_with("pane sessions: cannot list herdr workspaces: "))
            .count();
        assert_eq!(logged, 1);
    });
}

// it: ends with a herdr that cannot answer, and closes a session whose shell died
#[test]
fn ends_with_a_herdr_that_cannot_answer_and_closes_a_session_whose_shell_died() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let first = start(&daemon, cwd.path(), "a").await;
        let second = start(&daemon, cwd.path(), "b").await;
        rig.fake.set(
            "process-info-error.json",
            &json!({ "code": "server_not_running" }),
        );
        let error = daemon.pane_session_state(&first).await.expect_err("down");
        assert!(error.message().contains("server_not_running"));
        assert_eq!(daemon.end_pane_session(&first).await.expect("end"), "ended");
        assert_eq!(rig.row(&first).expect("row")["outcome"], "ended");
        rig.fake.clear("process-info-error.json");
        let agent = rig.agent_pid("w2");
        rig.kill(rig.shell_of("w2"));
        wait_for(
            || rig.outcome_of(&second).as_deref() == Some("ended"),
            10_000,
        )
        .await;
        alive_gone(|| !is_alive(agent.into())).await;
        wait_for(
            || {
                rig.calls()
                    .iter()
                    .any(|call| call.join(" ") == "workspace close w2")
            },
            10_000,
        )
        .await;
        assert!(rig.any_line("exited"));
        daemon.stop().await.expect("stop");
    });
}

// it: reports a prompt timeout and an exited agent, and ends when herdr cannot close
#[test]
fn reports_a_prompt_timeout_and_an_exited_agent_and_ends_when_herdr_cannot_close() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let shell = rig.shell_of("w1");
        match daemon
            .prompt_pane_session(&id, "work 5000", 200, true)
            .await
            .expect("p")
        {
            PanePromptResult::RuntimeError { code, .. } => assert_eq!(code, "timeout"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            daemon
                .prompt_pane_session(&id, "exit", 5000, true)
                .await
                .expect("p"),
            PanePromptResult::Settled {
                status: AgentStatus::Done
            }
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while daemon.pane_session_state(&id).await.expect("state") != PaneStatus::Gone {
            assert!(Instant::now() < deadline, "the agent never left");
            sleep(20).await;
        }
        rig.fake.set("close-error", &json!(""));
        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "ended");
        assert_eq!(rig.row(&id).expect("row")["outcome"], "ended");
        assert!(rig.any_line("cannot close workspace w1"));
        alive_gone(|| !is_alive(shell.into())).await;
        daemon.stop().await.expect("stop");
    });
}

// it: leaves herdr alone when the pane of a dead shell is gone or runs another shell
#[test]
fn leaves_herdr_alone_when_the_pane_of_a_dead_shell_is_gone_or_runs_another_shell() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let other = start(&daemon, cwd.path(), "b").await;
        let mut state = rig.state();
        state["workspaces"]["w1"]["reportedShellPid"] = json!(std::process::id());
        rig.set_state(&state);
        rig.kill(rig.shell_of("w1"));
        wait_for(
            || rig.outcome_of(&other).as_deref() == Some("ended"),
            10_000,
        )
        .await;
        wait_for(
            || rig.any_line(&format!("{other}: its pane runs another shell, left open")),
            10_000,
        )
        .await;
        let id = start(&daemon, cwd.path(), "a").await;
        let info_calls = || {
            rig.calls()
                .iter()
                .filter(|call| call.get(1).map(String::as_str) == Some("process-info"))
                .count()
        };
        let before = info_calls();
        rig.fake.set(
            "process-info-error.json",
            &json!({ "code": "pane_not_found" }),
        );
        rig.kill(rig.shell_of("w2"));
        wait_for(|| rig.outcome_of(&id).as_deref() == Some("ended"), 10_000).await;
        wait_for(|| info_calls() > before, 10_000).await;
        sleep(200).await;
        assert_eq!(rig.closes(), 0);
        assert!(is_alive(std::process::id().into()));
        daemon.stop().await.expect("stop");
    });
}

// it: interrupts a working agent on pause and sends nothing to a blocked one
#[test]
fn interrupts_a_working_agent_on_pause_and_sends_nothing_to_a_blocked_one() {
    run(async {
        let rig = rig();
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        let working = start(&daemon, cwd.path(), "a").await;
        let blocked = start(&daemon, cwd.path(), "b").await;
        daemon
            .prompt_pane_session(&blocked, "block", 5000, true)
            .await
            .expect("p");
        let runner = Rc::clone(&daemon);
        let target = working.clone();
        let pending = tokio::task::spawn_local(async move {
            runner
                .prompt_pane_session(&target, "work 10000", 20_000, true)
                .await
        });
        wait_for(
            || {
                rig.calls()
                    .iter()
                    .any(|call| call.iter().any(|arg| arg.contains("work 10000")))
            },
            10_000,
        )
        .await;
        sleep(100).await;
        rig.owner("pause").await;
        assert_eq!(pending.await.expect("join").expect("p"), prompt_idle());
        assert_eq!(read1(&daemon, &working).await, "interrupted");
        rig.owner("resume").await;
        let keys: Vec<Vec<String>> = rig
            .calls()
            .into_iter()
            .filter(|call| call.get(1).map(String::as_str) == Some("send-keys"))
            .collect();
        assert_eq!(keys, [["agent", "send-keys", "w1:p1", "esc"]]);
        daemon.end_pane_session(&working).await.expect("end");
        daemon.end_pane_session(&blocked).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

// it: keeps interrupting after a pane fails, and warns when esc leaves a dialog
#[test]
fn keeps_interrupting_after_a_pane_fails_and_warns_when_esc_leaves_a_dialog() {
    run(async {
        let rig = rig();
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        let mut ids = Vec::new();
        for name in ["a", "b", "c"] {
            ids.push(start(&daemon, cwd.path(), name).await);
        }
        let (failing, working, dialog) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
        let spawn = |id: String, text: &'static str| {
            let runner = Rc::clone(&daemon);
            tokio::task::spawn_local(async move {
                runner.prompt_pane_session(&id, text, 20_000, true).await
            })
        };
        let first = spawn(working.clone(), "work 10000");
        let second = spawn(dialog.clone(), "dialog 10000");
        wait_for(
            || {
                rig.calls()
                    .iter()
                    .filter(|call| call.get(1).map(String::as_str) == Some("prompt"))
                    .count()
                    == 2
            },
            10_000,
        )
        .await;
        sleep(100).await;
        rig.fake.set(
            "process-info-error.json",
            &json!({ "code": "weird", "pane": "w1:p1" }),
        );
        rig.owner("pause").await;
        assert_eq!(first.await.expect("join").expect("p"), prompt_idle());
        assert_eq!(
            second.await.expect("join").expect("p"),
            PanePromptResult::Settled {
                status: AgentStatus::Blocked
            }
        );
        wait_for(
            || rig.any_line(&format!("pane session {dialog}: blocked right after esc")),
            10_000,
        )
        .await;
        assert!(rig.any_line(&format!("pane session {failing}: cannot interrupt")));
        let keys: Vec<Vec<String>> = rig
            .calls()
            .into_iter()
            .filter(|call| call.get(1).map(String::as_str) == Some("send-keys"))
            .collect();
        assert_eq!(
            keys,
            [
                ["agent", "send-keys", "w2:p1", "esc"],
                ["agent", "send-keys", "w3:p1", "esc"]
            ]
        );
        rig.fake.clear("process-info-error.json");
        for id in &ids {
            daemon.end_pane_session(id).await.expect("end");
        }
        daemon.stop().await.expect("stop");
    });
}

// it: refuses a second end while closing, and stop() waits for the end in flight
#[test]
fn refuses_a_second_end_while_closing_and_stop_waits_for_the_end_in_flight() {
    run(async {
        let rig = rig();
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        rig.fake.set("close-delay.json", &json!({ "ms": 300 }));
        let runner = Rc::clone(&daemon);
        let target = id.clone();
        let ending =
            tokio::task::spawn_local(async move { runner.end_pane_session(&target).await });
        wait_for(|| rig.closes() == 1, 10_000).await;
        let error = daemon.end_pane_session(&id).await.expect_err("closing");
        assert_eq!(
            error.message(),
            format!("pane session {id} is already closing")
        );
        daemon.stop().await.expect("stop");
        assert_eq!(ending.await.expect("join").expect("end"), "ended");
        assert_eq!(rig.row(&id).expect("row")["outcome"], "ended");
        assert_eq!(rig.closes(), 1);
    });
}

// it: kills an agent that has not reported yet when its workspace closes
#[test]
fn kills_an_agent_that_has_not_reported_yet_when_its_workspace_closes() {
    run(async {
        let rig = rig();
        let herdr = |args: &[&str]| {
            std::process::Command::new(&rig.fake.binary)
                .args(args)
                .env("FAKE_HERDR_DIR", &rig.fake.dir)
                .output()
                .expect("run herdr")
        };
        let cwd = temp_dir();
        assert!(
            herdr(&[
                "workspace",
                "create",
                "--cwd",
                &cwd.path().to_string_lossy()
            ])
            .status
            .success()
        );
        rig.fake
            .set("start-mode.json", &json!({ "delayMs": 10_000 }));
        let started = herdr(&[
            "agent",
            "start",
            "a",
            "--kind",
            "claude",
            "--pane",
            "w1:p1",
            "--timeout",
            "50",
        ]);
        assert_eq!(started.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&started.stderr).contains(r#""code":"timeout""#));
        wait_for(
            || {
                rig.fake.dir.join("w1_p1").join("agent-pid.json").exists()
                    && rig.fake.pids().len() == 2
            },
            5000,
        )
        .await;
        assert!(!rig.fake.dir.join("w1_p1").join("agent.json").exists());
        assert_eq!(rig.fake.pids().len(), 2);
        assert!(herdr(&["workspace", "close", "w1"]).status.success());
        wait_for(|| rig.fake.pids().iter().all(|pid| !is_alive(*pid)), 1000).await;
    });
}

// it: refuses a start whose session was ended by its row id while agent start ran
#[test]
fn refuses_a_start_whose_session_was_ended_by_its_row_id_while_agent_start_ran() {
    run(async {
        let rig = rig();
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        rig.fake
            .set("start-mode.json", &json!({ "mode": "blocked" }));
        rig.fake
            .set("start-reply-delay.json", &json!({ "hold": true }));
        let cwd = temp_dir();
        let runner = Rc::clone(&daemon);
        let path = cwd.path().to_path_buf();
        let starting =
            tokio::task::spawn_local(
                async move { runner.start_pane_session(pane(&path, "a")).await },
            );
        let tracked = || {
            raw_rows(
                &rig.data(),
                "SELECT id FROM sessions WHERE pid IS NOT NULL",
                &[],
            )
            .first()
            .and_then(|row| row["id"].as_str().map(str::to_string))
        };
        wait_for(
            || tracked().is_some() && rig.fake.dir.join("w1_p1").join("agent.json").exists(),
            10_000,
        )
        .await;
        let id = tracked().unwrap_or_default();
        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "ended");
        rig.fake.clear("start-reply-delay.json");
        assert_eq!(
            starting.await.expect("join").expect("start"),
            failed("the session ended while starting")
        );
        assert_eq!(rig.row(&id).expect("row")["outcome"], "ended");
        assert!(rig.any_line(&format!(
            "pane session {id} for agent a failed to start: the session ended while starting"
        )));
        daemon.stop().await.expect("stop");
    });
}

// it: leaves the pane of a dead shell open when herdr reports no shell
#[test]
fn leaves_the_pane_of_a_dead_shell_open_when_herdr_reports_no_shell() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        rig.fake
            .set("pane-report.json", &json!({ "shellPid": null }));
        rig.kill(rig.shell_of("w1"));
        wait_for(
            || rig.any_line(&format!("{id}: its pane reports no shell, left open")),
            10_000,
        )
        .await;
        assert_eq!(rig.row(&id).expect("row")["outcome"], "ended");
        assert!(!rig.any_line("runs another shell"));
        assert_eq!(rig.closes(), 0);
        daemon.stop().await.expect("stop");
    });
}

// it: runs the fleet CLI from a pane session, which sees its agent and is refused an ask once paused
#[test]
fn runs_the_fleet_cli_from_a_pane_session_which_sees_its_agent_and_is_refused_an_ask_once_paused() {
    run(async {
        let rig = rig_with(common::files(&[
            (
                "alpha.md",
                &common::agent_file_default("harness:\n  kind: claude\ncanAsk: [beta]"),
            ),
            (
                "beta.md",
                &common::agent_file_default("harness:\n  kind: claude"),
            ),
        ]));
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        let mut request = pane(cwd.path(), "a");
        request.agent = Some("alpha".into());
        let id = session_id(&daemon.start_pane_session(request).await.expect("start"));
        let fleet = rig.data().join("bin").join("fleet");
        let request_file = temp_dir();
        std::fs::write(request_file.path().join("request"), "hi").expect("write");
        let exec = |delay_ms: u64, argv: Vec<String>| {
            let (daemon, id) = (Rc::clone(&daemon), id.clone());
            async move {
                daemon
                    .prompt_pane_session(
                        &id,
                        &format!(
                            "exec {delay_ms} {}",
                            serde_json::to_string(&argv).expect("json")
                        ),
                        20_000,
                        true,
                    )
                    .await
                    .expect("prompt")
            }
        };
        let output = || async {
            serde_json::from_str::<Value>(&read1(&daemon, &id).await).expect("output json")
        };
        let fleet_text = fleet.to_string_lossy().into_owned();
        assert_eq!(
            exec(0, vec![fleet_text.clone(), "context".into()]).await,
            prompt_idle()
        );
        let context = output().await;
        assert_eq!(context["status"], json!(0), "{}", context["stderr"]);
        let stdout: Value =
            serde_json::from_str(context["stdout"].as_str().expect("stdout")).expect("json");
        assert_eq!(stdout["self"]["session"], json!(id));
        assert_eq!(stdout["self"]["agent"], json!("alpha"));
        let asked = tokio::task::spawn_local(exec(
            2000,
            vec![
                fleet_text,
                "ask".into(),
                "beta".into(),
                "--request-file".into(),
                request_file
                    .path()
                    .join("request")
                    .to_string_lossy()
                    .into_owned(),
            ],
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        while daemon.pane_session_state(&id).await.expect("state")
            != PaneStatus::Agent(AgentStatus::Working)
        {
            assert!(Instant::now() < deadline, "the pane never worked");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            call(&rig.setup.socket(), json!({"method": "pause"})).await,
            json!({"ok": true, "result": {"paused": true}})
        );
        assert_eq!(asked.await.expect("join"), prompt_idle());
        assert_eq!(
            output().await,
            json!({"status": 1, "stdout": "", "stderr": "fleet: fleet is paused\n"})
        );
        daemon.stop().await.expect("stop");
    });
}

// it: leaves panes running on stop, re-tracks them, and sweeps gone or dead ones
#[test]
fn leaves_panes_running_on_stop_re_tracks_them_and_sweeps_gone_or_dead_ones() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let mut ids = Vec::new();
        for name in ["a", "b", "c"] {
            ids.push(start(&daemon, cwd.path(), name).await);
        }
        daemon.stop().await.expect("stop");
        let (kept, taken, dead) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
        for id in &ids {
            assert!(rig.row(id).expect("row")["ended_at"].is_null());
        }
        rusqlite::Connection::open(rig.data().join("fleet.sqlite"))
            .expect("open storage")
            .execute("UPDATE sessions SET runtime = NULL WHERE id = ?", [&kept])
            .expect("mark the kept row as legacy");
        let taken_shell = rig.shell_of("w2");
        assert!(is_alive(rig.shell_of("w1").into()));
        let mut state = rig.state();
        state["workspaces"]["w2"]["reportedShellPid"] = json!(std::process::id());
        rig.set_state(&state);
        let w3 = rig.shell_of("w3");
        rig.kill(w3);
        alive_gone(|| !is_alive(w3.into())).await;
        let kept_shell = rig.shell_of("w1");
        let daemon = start_daemon(rig.options()).await.expect("start");
        assert!(rig.row(&kept).expect("row")["ended_at"].is_null());
        assert_eq!(rig.row(&kept).expect("row")["runtime"], "herdr");
        assert_eq!(rig.row(&taken).expect("row")["outcome"], "gone");
        assert_eq!(rig.row(&dead).expect("row")["outcome"], "crashed");
        alive_gone(|| !is_alive(taken_shell.into())).await;
        assert!(is_alive(std::process::id().into()));
        assert_eq!(
            daemon
                .prompt_pane_session(&kept, "owner pause", 10_000, true)
                .await
                .expect("p"),
            prompt_idle()
        );
        assert_eq!(read1(&daemon, &kept).await, refusal(&kept));
        daemon.end_pane_session(&kept).await.expect("end");
        daemon.stop().await.expect("stop");
        alive_gone(|| !is_alive(kept_shell.into())).await;
    });
}

#[test]
fn retries_legacy_pane_proof_after_a_transient_failure() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        daemon.stop().await.expect("stop");
        rusqlite::Connection::open(rig.data().join("fleet.sqlite"))
            .expect("open storage")
            .execute("UPDATE sessions SET runtime = NULL WHERE id = ?", [&id])
            .expect("mark session as legacy");
        rig.fake
            .set("process-info-error.json", &json!({ "code": "timeout" }));

        let mut options = rig.options();
        options.reap_ms = Some(100);
        let daemon = start_daemon(options).await.expect("restart");
        let before = rig.row(&id).expect("session");
        assert!(before["runtime"].is_null());
        assert!(before["ended_at"].is_null());
        assert!(daemon.pane_session_state(&id).await.is_err());

        rig.fake.clear("process-info-error.json");
        wait_for(
            || rig.row(&id).expect("session")["runtime"] == "herdr",
            5_000,
        )
        .await;
        assert!(matches!(
            daemon
                .pane_session_state(&id)
                .await
                .expect("recovered pane"),
            PaneStatus::Agent(_)
        ));
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn ending_a_pane_preserves_a_workspace_with_an_unverified_session() {
    use fleet::storage::db::PaneFields;

    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let path = rig.data().join("fleet.sqlite");
        let storage = open_storage(&path).expect("open storage");
        let session = storage.session(&id).unwrap().expect("active session");
        storage
            .begin_session(
                "s-legacy",
                session.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "legacy".into(),
                    cwd: cwd.path().to_string_lossy().into_owned(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .expect("legacy session");
        storage
            .set_session_pane("s-legacy", "w1", "w1:p2", "herdr")
            .expect("legacy pane");
        rusqlite::Connection::open(&path)
            .expect("open raw storage")
            .execute(
                "UPDATE sessions SET runtime = NULL WHERE id = 's-legacy'",
                [],
            )
            .expect("mark session as legacy");
        storage.close().expect("close storage");

        daemon.end_pane_session(&id).await.expect("end");

        assert_eq!(
            rig.closes(),
            0,
            "the unverified session keeps its workspace"
        );
        assert!(rig.row("s-legacy").expect("session")["ended_at"].is_null());
        daemon.stop().await.expect("stop");
    });
}

// it: kills at once, with no grace, the survivors of a pane another shell took while the daemon was down
#[test]
fn kills_at_once_the_survivors_of_a_pane_another_shell_took_while_the_daemon_was_down() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let pid = linger(&daemon, &id, "ignore").await;
        daemon.stop().await.expect("stop");
        let mut state = rig.state();
        state["workspaces"]["w1"]["reportedShellPid"] = json!(std::process::id());
        rig.set_state(&state);
        let started = Instant::now();
        let daemon = start_daemon(rig.options()).await.expect("start");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(rig.row(&id).expect("row")["outcome"], "gone");
        alive_gone(|| !is_alive(pid)).await;
        daemon.stop().await.expect("stop");
    });
}

// it: keeps a live pane open when herdr cannot answer at startup
#[test]
fn keeps_a_live_pane_open_when_herdr_cannot_answer_at_startup() {
    run(async {
        let rig = rig();
        let cwd = temp_dir();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let id = start(&daemon, cwd.path(), "a").await;
        daemon.stop().await.expect("stop");
        rig.fake
            .set("process-info-error.json", &json!({ "code": "weird_error" }));
        let daemon = start_daemon(rig.options()).await.expect("start");
        assert!(rig.row(&id).expect("row")["ended_at"].is_null());
        assert!(rig.any_line("kept open"));
        rig.fake.clear("process-info-error.json");
        daemon.end_pane_session(&id).await.expect("end");
        daemon.stop().await.expect("stop");
        rig.fake.set(
            "process-info-error.json",
            &json!({ "code": "pane_not_found" }),
        );
        let daemon = start_daemon(rig.options()).await.expect("start");
        rig.fake.clear("process-info-error.json");
        let second = start(&daemon, cwd.path(), "b").await;
        rig.fake.set(
            "process-info-error.json",
            &json!({ "code": "pane_not_found" }),
        );
        daemon.stop().await.expect("stop");
        let daemon = start_daemon(rig.options()).await.expect("start");
        assert_eq!(rig.row(&second).expect("row")["outcome"], "gone");
        daemon.stop().await.expect("stop");
    });
}

/// Returns once the daemon tracks the process that lingers, since closing the
/// pane only kills those. The refusal says so: to name the session, the daemon
/// has found the process that asked among the ones it tracks for it.
async fn linger(daemon: &Daemon, id: &str, mode: &str) -> i64 {
    assert_eq!(
        daemon
            .prompt_pane_session(id, &format!("linger {mode}"), 10_000, true)
            .await
            .expect("prompt"),
        prompt_idle()
    );
    let said = read1(daemon, id).await;
    let pid = said
        .split(' ')
        .nth(1)
        .and_then(|pid| pid.parse().ok())
        .expect("pid");
    assert_eq!(said, format!("linger {pid} {}", refusal(id)));
    pid
}

// it: lets a survivor of the pane close clean up on SIGTERM, still as its session, before the session ends
#[test]
fn lets_a_survivor_of_the_pane_close_clean_up_on_sigterm_before_the_session_ends() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let pid = linger(&daemon, &id, "trap").await;
        assert_eq!(daemon.end_pane_session(&id).await.expect("end"), "ended");
        let trapped: Value = serde_json::from_str(
            &std::fs::read_to_string(rig.fake.dir.join("w1_p1").join("trapped.json"))
                .expect("trapped"),
        )
        .expect("json");
        assert_eq!(trapped["response"], refusal(&id));
        alive_gone(|| !is_alive(pid)).await;
        assert_eq!(rig.outcome_of(&id).as_deref(), Some("ended"));
        daemon.stop().await.expect("stop");
    });
}

// it: kills a survivor that ignores SIGTERM once the grace ends
#[test]
fn kills_a_survivor_that_ignores_sigterm_once_the_grace_ends() {
    run(async {
        let rig = rig();
        let mut options = rig.options();
        options.pane_kill_grace_ms = Some(1000);
        let daemon = Rc::new(start_daemon(options).await.expect("start"));
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let pid = linger(&daemon, &id, "ignore").await;
        let ender = Rc::clone(&daemon);
        let session = id.clone();
        let ending =
            tokio::task::spawn_local(async move { ender.end_pane_session(&session).await });
        wait_for(
            || rig.fake.dir.join("w1_p1").join("terminating.json").exists(),
            10_000,
        )
        .await;
        assert!(is_alive(pid));
        assert_eq!(rig.outcome_of(&id), None);
        assert_eq!(daemon.end_pane_session(&id).await.expect("again"), "ended");
        alive_gone(|| !is_alive(pid)).await;
        assert_eq!(rig.outcome_of(&id).as_deref(), Some("ended"));
        assert_eq!(ending.await.expect("join").expect("end"), "ended");
        daemon.stop().await.expect("stop");
    });
}

// it: still ends the session when its end is dropped as soon as it starts
#[test]
fn still_ends_the_session_when_its_end_is_dropped_as_soon_as_it_starts() {
    run(async {
        let rig = rig();
        let daemon = Rc::new(start_daemon(rig.options()).await.expect("start"));
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let ender = Rc::clone(&daemon);
        let session = id.clone();
        let ending =
            tokio::task::spawn_local(async move { ender.end_pane_session(&session).await });
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        ending.abort();
        let _ = ending.await;
        let deadline = Instant::now() + Duration::from_secs(5);
        while rig.outcome_of(&id).is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(rig.outcome_of(&id).as_deref(), Some("ended"));
        daemon.stop().await.expect("stop");
    });
}

// it: goes on with the grace and the kill when the end is dropped during the grace
#[test]
fn goes_on_with_the_grace_and_the_kill_when_the_end_is_dropped_during_the_grace() {
    run(async {
        let rig = rig();
        let mut options = rig.options();
        options.pane_kill_grace_ms = Some(1000);
        let daemon = Rc::new(start_daemon(options).await.expect("start"));
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let pid = linger(&daemon, &id, "ignore").await;
        let ender = Rc::clone(&daemon);
        let session = id.clone();
        let ending =
            tokio::task::spawn_local(async move { ender.end_pane_session(&session).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        ending.abort();
        assert!(ending.await.expect_err("aborted").is_cancelled());
        assert_eq!(rig.outcome_of(&id), None);
        assert!(is_alive(pid));
        let deadline = Instant::now() + Duration::from_secs(5);
        while (is_alive(pid) || rig.outcome_of(&id).is_none()) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!is_alive(pid));
        assert_eq!(rig.outcome_of(&id).as_deref(), Some("ended"));
        daemon.stop().await.expect("stop");
    });
}

type Fatal = Rc<RefCell<Vec<String>>>;

async fn fatal_daemon(rig: &Rig, grace_ms: u64) -> (Rc<Daemon>, Fatal) {
    let mut options = rig.options();
    options.pane_kill_grace_ms = Some(grace_ms);
    let fatal: Fatal = Rc::default();
    let sink = Rc::clone(&fatal);
    options.on_fatal = Rc::new(move |error| sink.borrow_mut().push(error.message().to_string()));
    (Rc::new(start_daemon(options).await.expect("start")), fatal)
}

fn refuse_ends(rig: &Rig) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(rig.data().join("fleet.sqlite")).expect("open");
    db.execute_batch(
        "CREATE TRIGGER refuse_end BEFORE UPDATE ON sessions WHEN NEW.outcome IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'end refused'); END",
    )
    .expect("trigger");
    db
}

fn refused(fatal: &Fatal) -> usize {
    fatal
        .borrow()
        .iter()
        .filter(|message| message.contains("end refused"))
        .count()
}

// it: reports once the storage error of a close whose end was dropped before the error
#[test]
fn reports_once_the_storage_error_of_a_close_whose_end_was_dropped_before_the_error() {
    run(async {
        let rig = rig();
        let (daemon, fatal) = fatal_daemon(&rig, 1000).await;
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        linger(&daemon, &id, "ignore").await;
        let ender = Rc::clone(&daemon);
        let session = id.clone();
        let ending =
            tokio::task::spawn_local(async move { ender.end_pane_session(&session).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        ending.abort();
        assert!(ending.await.expect_err("aborted").is_cancelled());
        let db = refuse_ends(&rig);
        let deadline = Instant::now() + Duration::from_secs(5);
        while refused(&fatal) == 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(refused(&fatal), 1, "{:?}", fatal.borrow());
        db.execute_batch("DROP TRIGGER refuse_end").expect("drop");
        daemon.stop().await.expect("stop");
        assert_eq!(refused(&fatal), 1, "{:?}", fatal.borrow());
    });
}

// it: reports once the storage error of a close whose end is dropped unpolled after the error
#[test]
fn reports_once_the_storage_error_of_a_close_whose_end_is_dropped_unpolled_after_the_error() {
    run(async {
        let rig = rig();
        let (daemon, fatal) = fatal_daemon(&rig, 1000).await;
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let db = refuse_ends(&rig);
        let mut first = Box::pin(daemon.end_pane_session(&id));
        let polled = std::future::poll_fn(|context| {
            std::task::Poll::Ready(first.as_mut().poll(context).is_pending())
        })
        .await;
        assert!(polled);
        let closed = |again: &Result<&str, CallError>| match again {
            Ok(ended) => *ended == "ended",
            Err(error) => error.message() == format!("no open pane session {id}"),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut again = daemon.end_pane_session(&id).await;
        while !closed(&again) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
            again = daemon.end_pane_session(&id).await;
        }
        assert!(closed(&again), "{again:?}");
        assert_eq!(refused(&fatal), 0, "{:?}", fatal.borrow());
        drop(first);
        assert_eq!(refused(&fatal), 1, "{:?}", fatal.borrow());
        db.execute_batch("DROP TRIGGER refuse_end").expect("drop");
        daemon.stop().await.expect("stop");
        assert_eq!(refused(&fatal), 1, "{:?}", fatal.borrow());
    });
}

// it: gives the storage error of a close to the end that awaits it, without reporting it
#[test]
fn gives_the_storage_error_of_a_close_to_the_end_that_awaits_it() {
    run(async {
        let rig = rig();
        let (daemon, fatal) = fatal_daemon(&rig, 1000).await;
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let db = refuse_ends(&rig);
        let error = daemon.end_pane_session(&id).await.expect_err("refused");
        assert!(
            error.message().contains("end refused"),
            "{}",
            error.message()
        );
        db.execute_batch("DROP TRIGGER refuse_end").expect("drop");
        daemon.stop().await.expect("stop");
        assert_eq!(refused(&fatal), 0, "{:?}", fatal.borrow());
    });
}

// it: cuts the grace short when the daemon stops
#[test]
fn cuts_the_grace_short_when_the_daemon_stops() {
    run(async {
        let rig = rig();
        let mut options = rig.options();
        options.pane_kill_grace_ms = Some(60_000);
        let daemon = Rc::new(start_daemon(options).await.expect("start"));
        let cwd = temp_dir();
        let id = start(&daemon, cwd.path(), "a").await;
        let pid = linger(&daemon, &id, "ignore").await;
        let ender = Rc::clone(&daemon);
        let session = id.clone();
        let ending =
            tokio::task::spawn_local(async move { ender.end_pane_session(&session).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let started = Instant::now();
        daemon.stop().await.expect("stop");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(ending.await.expect("join").expect("end"), "ended");
        alive_gone(|| !is_alive(pid)).await;
    });
}

fn record_topic(rig: &Rig, threads: &[(&str, Option<&str>)]) -> TempDir {
    std::fs::create_dir_all(rig.data()).expect("data dir");
    let storage = open_storage(rig.data().join("fleet.sqlite")).expect("open");
    let dir = temp_dir();
    for (id, parent) in threads {
        storage
            .record_thread(&NewThread {
                id: (*id).into(),
                project: "p1".into(),
                slug: format!("fix-{id}"),
                repo: None,
                dir: dir.path().to_string_lossy().into_owned(),
                task: "Fix the login.".into(),
                created_by: "owner".into(),
                kind: None,
                parent: parent.map(str::to_string),
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
    }
    storage.close().expect("close");
    dir
}

fn thread_pane(dir: &TempDir, thread: &str) -> PaneRequest {
    let mut request = pane(dir.path(), thread);
    request.thread = Some(thread.into());
    request
}

fn opened(rig: &Rig) -> Vec<String> {
    rig.calls()
        .iter()
        .filter(|call| {
            call.len() > 1
                && call[1] == "create"
                && ["workspace", "tab"].contains(&call[0].as_str())
        })
        .map(|call| {
            let flag = |name: &str| {
                call.iter()
                    .position(|arg| arg == name)
                    .map(|at| call[at + 1].clone())
                    .unwrap_or_default()
            };
            match call[0].as_str() {
                "tab" => format!("tab {} {}", flag("--workspace"), flag("--label")),
                _ => format!("workspace {}", flag("--label")),
            }
        })
        .collect()
}

fn fleet_thread_envs(rig: &Rig) -> Vec<Vec<String>> {
    rig.calls()
        .iter()
        .filter(|call| {
            call.len() > 1
                && call[1] == "create"
                && ["workspace", "tab"].contains(&call[0].as_str())
        })
        .map(|call| {
            call.iter()
                .enumerate()
                .filter(|(index, _)| *index > 0 && call[index - 1] == "--env")
                .map(|(_, arg)| arg.clone())
                .filter(|arg| arg.starts_with("FLEET_THREAD="))
                .collect()
        })
        .collect()
}

#[test]
fn gives_a_threads_pane_its_thread_id_in_the_workspace_and_tab_paths_and_a_plain_pane_none() {
    run(async {
        let rig = rig();
        let dir = record_topic(&rig, &[("t1", None), ("t2", Some("t1"))]);
        let daemon = start_daemon(rig.options()).await.expect("start");
        daemon
            .start_pane_session(thread_pane(&dir, "t1"))
            .await
            .expect("root");
        daemon
            .start_pane_session(thread_pane(&dir, "t2"))
            .await
            .expect("worker");
        daemon
            .start_pane_session(pane(dir.path(), "plain"))
            .await
            .expect("plain");
        assert_eq!(opened(&rig).len(), 3);
        assert_eq!(
            fleet_thread_envs(&rig),
            [
                vec!["FLEET_THREAD=t1".to_string()],
                vec!["FLEET_THREAD=t2".to_string()],
                Vec::<String>::new(),
            ]
        );
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn opens_a_workers_pane_as_a_tab_of_its_coordinators_workspace() {
    run(async {
        let rig = rig();
        let dir = record_topic(&rig, &[("t1", None), ("t2", Some("t1"))]);
        let daemon = start_daemon(rig.options()).await.expect("start");
        let root = session_id(
            &daemon
                .start_pane_session(thread_pane(&dir, "t1"))
                .await
                .expect("root"),
        );
        let worker = session_id(
            &daemon
                .start_pane_session(thread_pane(&dir, "t2"))
                .await
                .expect("worker"),
        );
        assert_eq!(opened(&rig), ["workspace fleet:p1/fix-t1", "tab w1 fix-t2"]);
        let row = rig.row(&worker).expect("worker row");
        assert_eq!(row["workspace_id"], "w1");
        assert_eq!(row["pane_id"], "w1:p2");
        daemon.end_pane_session(&worker).await.expect("end worker");
        assert_eq!(rig.closes(), 0);
        assert_eq!(rig.row(&root).expect("root row")["ended_at"], Value::Null);
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn opens_a_topic_workspace_labelled_for_the_root_when_no_member_has_a_pane() {
    run(async {
        let rig = rig();
        let dir = record_topic(
            &rig,
            &[("t1", None), ("t2", Some("t1")), ("t3", Some("t1"))],
        );
        let daemon = start_daemon(rig.options()).await.expect("start");
        let (first, second) = tokio::join!(
            daemon.start_pane_session(thread_pane(&dir, "t2")),
            daemon.start_pane_session(thread_pane(&dir, "t3")),
        );
        session_id(&first.expect("first"));
        session_id(&second.expect("second"));
        let opened = opened(&rig);
        assert_eq!(opened[0], "workspace fleet:p1/fix-t1");
        assert!(opened[1] == "tab w1 fix-t2" || opened[1] == "tab w1 fix-t3");
        assert_eq!(opened.len(), 2);
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn opens_an_orphan_workers_own_workspace_not_its_resolved_coordinators() {
    run(async {
        let rig = rig();
        let dir = record_topic(
            &rig,
            &[
                ("t1", None),
                ("t2", Some("t1")),
                ("t3", None),
                ("t4", Some("t3")),
            ],
        );
        let daemon = start_daemon(rig.options()).await.expect("start");
        rusqlite::Connection::open(rig.data().join("fleet.sqlite"))
            .expect("open")
            .execute_batch(
                "UPDATE threads SET state = 'resolved' WHERE id = 't1'; UPDATE threads SET state = 'working' WHERE id IN ('t2', 't3', 't4');",
            )
            .expect("states");
        session_id(
            &daemon
                .start_pane_session(thread_pane(&dir, "t2"))
                .await
                .expect("orphan"),
        );
        session_id(
            &daemon
                .start_pane_session(thread_pane(&dir, "t4"))
                .await
                .expect("worker"),
        );
        let workspaces: Vec<String> = opened(&rig)
            .into_iter()
            .filter(|call| call.starts_with("workspace"))
            .collect();
        assert_eq!(
            workspaces,
            vec!["workspace fleet:p1/fix-t2", "workspace fleet:p1/fix-t3"]
        );
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn keeps_the_other_members_tab_when_the_start_that_opened_the_topic_workspace_fails() {
    run(async {
        let rig = rig();
        let dir = record_topic(&rig, &[("t1", None), ("t2", Some("t1"))]);
        rig.fake.set(
            "process-info-error.json",
            &json!({ "pane": "w1:p1", "code": "pane_not_found", "afterTab": true }),
        );
        let daemon = start_daemon(rig.options()).await.expect("start");
        let (first, second) = tokio::join!(
            daemon.start_pane_session(thread_pane(&dir, "t1")),
            daemon.start_pane_session(thread_pane(&dir, "t2")),
        );
        let results = [first.expect("first"), second.expect("second")];
        let failed = results
            .iter()
            .filter(|result| matches!(result, PaneStartResult::Failed { .. }))
            .count();
        assert_eq!(failed, 1);
        let started = results
            .iter()
            .find(|result| !matches!(result, PaneStartResult::Failed { .. }))
            .map(session_id)
            .expect("started");
        let opened = opened(&rig);
        assert_eq!(opened[0], "workspace fleet:p1/fix-t1");
        assert!(opened[1].starts_with("tab w1 "), "{opened:?}");
        assert_eq!(rig.closes(), 0);
        assert!(rig.state()["workspaces"]["w1"].is_object());
        assert_eq!(rig.row(&started).expect("row")["ended_at"], Value::Null);
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn closes_only_the_tab_a_failed_start_opened_in_a_borrowed_workspace() {
    run(async {
        let rig = rig();
        let dir = record_topic(&rig, &[("t1", None), ("t2", Some("t1"))]);
        let daemon = start_daemon(rig.options()).await.expect("start");
        let root = session_id(
            &daemon
                .start_pane_session(thread_pane(&dir, "t1"))
                .await
                .expect("root"),
        );
        rig.fake.set(
            "process-info-error.json",
            &json!({ "pane": "w1:p2", "code": "pane_not_found" }),
        );
        let result = daemon
            .start_pane_session(thread_pane(&dir, "t2"))
            .await
            .expect("worker");
        assert!(matches!(result, PaneStartResult::Failed { .. }));
        assert!(
            rig.calls()
                .iter()
                .any(|call| call == &["tab", "close", "w1:t2"])
        );
        assert_eq!(rig.closes(), 0);
        assert!(rig.state()["workspaces"]["w1"].is_object());
        assert_eq!(rig.row(&root).expect("root row")["ended_at"], Value::Null);
        daemon.stop().await.expect("stop");
    });
}

struct FakeProcessTable {
    processes: std::collections::HashMap<i32, ProcessInfo>,
    synthetic_from: Option<i32>,
    synthetic_shells: RefCell<std::collections::HashMap<i32, f64>>,
}

impl FakeProcessTable {
    fn exact(processes: std::collections::HashMap<i32, ProcessInfo>) -> Self {
        Self {
            processes,
            synthetic_from: None,
            synthetic_shells: RefCell::default(),
        }
    }

    fn with_synthetic(processes: std::collections::HashMap<i32, ProcessInfo>) -> Self {
        Self {
            processes,
            synthetic_from: Some(10_000),
            synthetic_shells: RefCell::default(),
        }
    }
}

impl ProcessTable for FakeProcessTable {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        if let Some(info) = self.processes.get(&pid).copied() {
            return Some(info);
        }
        if self.synthetic_from.is_some_and(|min| pid >= min) {
            let shell = pid - (pid % 10);
            let started_at_ms = *self
                .synthetic_shells
                .borrow_mut()
                .entry(shell)
                .or_insert_with(|| fleet::time::now_ms() as f64);
            return Some(if pid == shell {
                ProcessInfo {
                    ppid: 1,
                    pgid: pid,
                    sid: pid,
                    started_at_ms,
                }
            } else {
                ProcessInfo {
                    ppid: shell,
                    pgid: pid,
                    sid: shell,
                    started_at_ms,
                }
            });
        }
        None
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        let mut pids: Vec<i32> = self.processes.keys().copied().collect();
        pids.extend(
            self.synthetic_shells
                .borrow()
                .keys()
                .flat_map(|&shell| [shell, shell + 1]),
        );
        Ok(pids)
    }
}

#[test]
fn sweep_keeps_live_foreign_runtime_session_open_and_crashes_dead_one() {
    use fake_runtime::FakeRuntime;
    use fleet::daemon::panes::{PaneDeps, create_panes};
    use fleet::harness::run::ProcessScanner;
    use fleet::runtime::PaneRuntime;
    use fleet::storage::db::{PaneFields, SessionOutcome};
    use std::collections::HashMap;

    const LEGACY_PID: i32 = i32::MAX;
    const LEGACY_STARTED: f64 = 1_700_000_003_000.0;

    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");

        // 1. Live session marked with a foreign runtime ("hc")
        storage
            .begin_session(
                "s-foreign-live",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "a-live".into(),
                    cwd: "/w".into(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .expect("begin live foreign");
        storage
            .set_session_pane("s-foreign-live", "w-hc", "p-hc", "hc")
            .expect("pane live foreign");
        storage
            .set_session_process("s-foreign-live", 4201, Some(1_700_000_001_000.0))
            .expect("pid live foreign");

        // 2. Dead session marked with a foreign runtime ("hc")
        storage
            .begin_session(
                "s-foreign-dead",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "a-dead".into(),
                    cwd: "/w".into(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .expect("begin dead foreign");
        storage
            .set_session_pane("s-foreign-dead", "w-hc", "p-hc-dead", "hc")
            .expect("pane dead foreign");
        storage
            .set_session_process("s-foreign-dead", 4202, Some(1_700_000_002_000.0))
            .expect("pid dead foreign");

        // 3. Legacy session (runtime NULL) with a live process
        storage
            .begin_session(
                "s-legacy-null",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "a-null".into(),
                    cwd: "/w".into(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .expect("begin legacy null");
        storage
            .set_session_pane("s-legacy-null", "w-old", "p-old", "herdr")
            .expect("pane legacy");
        storage
            .set_session_process("s-legacy-null", i64::from(LEGACY_PID), Some(LEGACY_STARTED))
            .expect("pid legacy");
        let conn = rusqlite::Connection::open(dir.path().join("fleet.sqlite")).expect("raw");
        conn.execute(
            "UPDATE sessions SET runtime = NULL WHERE id = 's-legacy-null'",
            [],
        )
        .expect("clear runtime");
        drop(conn);

        let mut processes = HashMap::new();
        processes.insert(
            4201,
            ProcessInfo {
                ppid: 1,
                pgid: 4201,
                sid: 4201,
                started_at_ms: 1_700_000_001_000.0,
            },
        );
        processes.insert(
            LEGACY_PID,
            ProcessInfo {
                ppid: 1,
                pgid: LEGACY_PID,
                sid: LEGACY_PID,
                started_at_ms: LEGACY_STARTED,
            },
        );
        let table: Rc<dyn ProcessTable> = Rc::new(FakeProcessTable::exact(processes));
        let fake = Rc::new(FakeRuntime::new().with_name("herdr"));
        let logs = Rc::new(RefCell::new(Vec::<String>::new()));
        let log_sink = Rc::clone(&logs);
        let panes = create_panes(PaneDeps {
            storage: Rc::clone(&storage),
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            scanner: ProcessScanner::new(Rc::clone(&table)),
            table,
            run_id: run.id,
            socket_path: String::new(),
            env: Vec::new(),
            log: Rc::new(move |line| log_sink.borrow_mut().push(line.to_string())),
            on_fatal: Rc::new(|error| panic!("{error}")),
            paused: Rc::new(|| false),
            stopping: Rc::new(|| false),
            kill_grace_ms: 1,
        });

        // Live foreign session stays open and makes zero adapter calls.
        let live_foreign = storage
            .session("s-foreign-live")
            .expect("read")
            .expect("row");
        panes
            .sweep(&live_foreign)
            .await
            .expect("sweep live foreign");
        let after_live = storage
            .session("s-foreign-live")
            .expect("read")
            .expect("row");
        assert_eq!(after_live.ended_at, None);
        assert_eq!(after_live.outcome, None);
        assert!(
            fake.call_log().is_empty(),
            "adapter must receive no call for a live foreign session: {:?}",
            fake.call_log()
        );
        assert!(
            logs.borrow()
                .iter()
                .any(|line| line.contains("s-foreign-live") && line.contains("hc")),
            "expected foreign-runtime log line, got {:?}",
            logs.borrow()
        );

        // Dead foreign session ends as Crashed before the runtime guard.
        let dead_foreign = storage
            .session("s-foreign-dead")
            .expect("read")
            .expect("row");
        panes
            .sweep(&dead_foreign)
            .await
            .expect("sweep dead foreign");
        let after_dead = storage
            .session("s-foreign-dead")
            .expect("read")
            .expect("row");
        assert_eq!(after_dead.outcome, Some(SessionOutcome::Crashed));
        assert!(fake.call_log().is_empty());

        // A legacy row needs positive proof before the daemon can control it.
        let legacy = storage
            .session("s-legacy-null")
            .expect("read")
            .expect("row");
        assert_eq!(legacy.runtime, None);
        panes.sweep(&legacy).await.expect("sweep legacy");
        assert!(
            fake.call_log()
                .iter()
                .any(|call| call == "pane_process_info"),
            "NULL runtime session must be probed by the active adapter"
        );
        let unverified = storage
            .session("s-legacy-null")
            .expect("read")
            .expect("row");
        assert_eq!(unverified.ended_at, None);
        assert_eq!(unverified.runtime, None);
        assert_eq!(
            panes.matches(LEGACY_PID, LEGACY_STARTED).as_deref(),
            Some("s-legacy-null")
        );
        assert!(panes.state("s-legacy-null").await.is_err());
        panes.stop().await;
    });
}

#[test]
fn exchange_waits_for_inconclusive_proof_but_starts_beside_an_unowned_legacy_pane() {
    use fake_runtime::FakeRuntime;
    use fleet::config::schema::AgentSpec;
    use fleet::daemon::exchange::{ExchangeDeps, INTERLOCUTOR, create_exchange};
    use fleet::daemon::panes::{PaneDeps, create_panes};
    use fleet::harness::run::ProcessScanner;
    use fleet::runtime::PaneRuntime;
    use fleet::storage::db::PaneFields;
    use std::collections::HashMap;

    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");

        // Live chief-of-staff exchange left running under foreign runtime "hc".
        storage
            .begin_session(
                "s-hc-chief",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: INTERLOCUTOR.into(),
                    cwd: dir.path().to_string_lossy().into_owned(),
                    thread: None,
                }),
                Some(INTERLOCUTOR),
                None,
                None,
            )
            .expect("begin foreign exchange");
        storage
            .set_session_pane("s-hc-chief", "w-hc", "p-hc", "hc")
            .expect("pane foreign exchange");
        storage
            .set_session_process("s-hc-chief", 4301, Some(1_700_000_005_000.0))
            .expect("pid foreign exchange");

        let mut processes = HashMap::new();
        processes.insert(
            4301,
            ProcessInfo {
                ppid: 1,
                pgid: 4301,
                sid: 4301,
                started_at_ms: 1_700_000_005_000.0,
            },
        );
        let fake = Rc::new(FakeRuntime::new().with_name("herdr"));
        let table: Rc<dyn ProcessTable> = Rc::new(FakeProcessTable::with_synthetic(processes));
        let panes = create_panes(PaneDeps {
            storage: Rc::clone(&storage),
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            scanner: ProcessScanner::new(Rc::clone(&table)),
            table: Rc::clone(&table),
            run_id: run.id,
            socket_path: String::new(),
            env: Vec::new(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            paused: Rc::new(|| false),
            stopping: Rc::new(|| false),
            kill_grace_ms: 1,
        });

        let foreign = storage.session("s-hc-chief").expect("read").expect("row");
        panes.sweep(&foreign).await.expect("sweep foreign");
        assert!(
            storage
                .session("s-hc-chief")
                .expect("read")
                .expect("row")
                .ended_at
                .is_none(),
            "live foreign exchange must remain open in storage"
        );

        let exchange = create_exchange(ExchangeDeps {
            named_profile: None,
            profile_dir: dir.path().into(),
            settings_hash: None,
            agent: Some(AgentSpec {
                harness_profile: None,
                pane_profile: None,
                specialist: None,
                name: INTERLOCUTOR.to_string(),
                role: "chief".to_string(),
                harness: HarnessProfile {
                    kind: HarnessKind::Claude,
                    model: Some("m1".to_string()),
                    args: Some(Vec::new()),
                    context_limit: None,
                },
                project: None,
                tools: Vec::new(),
                autonomy: Vec::new(),
                can_ask: Vec::new(),
                triggers: Vec::new(),
                slack: false,
                allow: Vec::new(),
            }),
            cwd: dir.path().to_string_lossy().into_owned(),
            storage: Rc::clone(&storage),
            panes: Rc::new(Rc::clone(&panes)) as Rc<dyn fleet::daemon::exchange::ExchangePanes>,
            context: Rc::new(|_| Ok(json!({}))),
            context_size: Rc::new(|_, _, _, _| Box::pin(async { Ok(None) })),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            name_tab: None,
            sweep_ms: None,
            cold_ms: None,
            now: None,
            moves: None,
        });
        rusqlite::Connection::open(dir.path().join("fleet.sqlite"))
            .expect("open raw storage")
            .execute(
                "UPDATE sessions SET runtime = NULL WHERE id = 's-hc-chief'",
                [],
            )
            .expect("mark exchange runtime unverified");
        fake.time_out_next_process_info();
        let legacy = storage.session("s-hc-chief").expect("read").expect("row");
        panes.sweep(&legacy).await.expect("try legacy proof");
        let error = exchange.fresh().await.expect_err("wait for runtime proof");
        assert_eq!(
            error.message(),
            "the existing exchange is waiting for pane runtime verification"
        );
        exchange.sweep().await;
        assert_eq!(fake.call_log(), ["pane_process_info"]);

        panes.reap_once().await.expect("retry legacy proof");
        exchange
            .fresh()
            .await
            .expect("start once the pane is ruled out");
        exchange.stop().await;

        let open = storage.open_sessions().expect("open");
        assert!(
            open.iter()
                .any(|row| row.id == "s-hc-chief" && row.runtime.is_none()),
            "unowned legacy exchange row must remain open: {open:?}"
        );
        assert!(
            open.iter().any(|row| {
                row.id != "s-hc-chief"
                    && row.agent.as_deref() == Some(INTERLOCUTOR)
                    && row.runtime.as_deref() == Some("herdr")
            }),
            "active runtime must start its own exchange session: {open:?}"
        );

        let cwd = dir.path().to_string_lossy();
        let recovered = fake
            .workspace_create(&cwd, "fleet:recovered", &[])
            .await
            .expect("recovered workspace");
        let pid = fake
            .pane_process_info(&recovered.pane_id)
            .await
            .expect("pane process info")
            .shell_pid
            .expect("shell pid");
        let started = table
            .process_info(pid as i32)
            .expect("shell process")
            .started_at_ms;
        rusqlite::Connection::open(dir.path().join("fleet.sqlite"))
            .expect("open raw storage")
            .execute(
                "UPDATE sessions SET workspace_id = ?, pane_id = ? WHERE id = 's-hc-chief'",
                [&recovered.workspace_id, &recovered.pane_id],
            )
            .expect("point legacy row at its recovered pane");
        storage
            .set_session_process("s-hc-chief", pid, Some(started))
            .expect("set the recovered shell identity");
        let legacy = storage.session("s-hc-chief").expect("read").expect("row");
        panes.sweep(&legacy).await.expect("try legacy proof again");
        let legacy = storage.session("s-hc-chief").expect("read").expect("row");
        assert!(legacy.runtime.is_none());
        assert!(legacy.ended_at.is_none());
        panes.stop().await;
    });
}

#[test]
fn foreign_runtime_sessions_are_ignored_by_topic_workspace_and_reaper() {
    use fake_runtime::FakeRuntime;
    use fleet::daemon::panes::{PaneDeps, create_panes};
    use fleet::harness::run::ProcessScanner;
    use fleet::runtime::PaneRuntime;
    use fleet::storage::db::{PaneFields, SessionEnd, SessionOutcome};
    use std::collections::HashMap;

    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");

        storage
            .record_thread(&NewThread {
                id: "t-topic".into(),
                project: "p1".into(),
                slug: "fix-login".into(),
                repo: None,
                dir: dir.path().to_string_lossy().into_owned(),
                task: "Fix login".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");

        // Open foreign ("hc") session sitting in t-topic on workspace "w-hc-topic".
        storage
            .begin_session(
                "s-hc-topic",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t-topic".into(),
                    cwd: dir.path().to_string_lossy().into_owned(),
                    thread: Some("t-topic".into()),
                }),
                None,
                None,
                None,
            )
            .expect("begin hc topic");
        storage
            .set_session_pane("s-hc-topic", "w-hc-topic", "p-hc-topic", "hc")
            .expect("pane hc topic");

        let fake = Rc::new(FakeRuntime::new().with_name("herdr"));
        // Create an active workspace on herdr whose ID ("w1") collides with an ended foreign session.
        let active_ws = fake
            .workspace_create(&dir.path().to_string_lossy(), "fleet:foreign-ended", &[])
            .await
            .expect("workspace");
        storage
            .begin_session(
                "s-hc-ended",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "foreign-ended".into(),
                    cwd: dir.path().to_string_lossy().into_owned(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .expect("begin hc ended");
        storage
            .set_session_pane(
                "s-hc-ended",
                &active_ws.workspace_id,
                &active_ws.pane_id,
                "hc",
            )
            .expect("pane hc ended");
        storage
            .end_session(
                "s-hc-ended",
                &SessionEnd {
                    outcome: SessionOutcome::Ended,
                    exit_code: None,
                    tokens: None,
                },
            )
            .expect("end hc");

        let table: Rc<dyn ProcessTable> = Rc::new(FakeProcessTable::with_synthetic(HashMap::new()));
        let panes = create_panes(PaneDeps {
            storage: Rc::clone(&storage),
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            scanner: ProcessScanner::new(Rc::clone(&table)),
            table,
            run_id: run.id,
            socket_path: String::new(),
            env: Vec::new(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            paused: Rc::new(|| false),
            stopping: Rc::new(|| false),
            kill_grace_ms: 1,
        });

        // 1. Starting a herdr pane in t-topic must NOT reuse the hc workspace ("w-hc-topic").
        let mut request = pane(dir.path(), "t-topic");
        request.thread = Some("t-topic".into());
        let started = panes.start(request).await.expect("start herdr pane");
        assert!(
            matches!(started, PaneStartResult::Started { .. }),
            "expected started pane, got {started:?}"
        );
        assert!(
            !fake.call_log().iter().any(|call| call == "tab_create"),
            "topic_workspace must ignore foreign-runtime workspace and avoid tab_create: {:?}",
            fake.call_log()
        );

        // 2. Reaping must NOT close active_ws based on the colliding ended foreign ("hc") session.
        panes.reap_once().await.expect("reap");
        assert!(
            !fake.call_log().iter().any(|call| call == "workspace_close"),
            "reaper must not close active workspace on foreign ended session collision: {:?}",
            fake.call_log()
        );
        panes.stop().await;
    });
}

#[test]
fn reparented_descendant_of_live_foreign_session_stays_classified_as_session() {
    use fake_runtime::FakeRuntime;
    use fleet::daemon::panes::{PaneDeps, create_panes};
    use fleet::harness::run::ProcessScanner;
    use fleet::peer::caller::{Caller, classify_caller};
    use fleet::runtime::PaneRuntime;
    use fleet::storage::db::PaneFields;
    use std::collections::HashMap;

    struct MutableProcessTable {
        processes: Rc<RefCell<HashMap<i32, ProcessInfo>>>,
    }

    impl ProcessTable for MutableProcessTable {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            self.processes.borrow().get(&pid).copied()
        }

        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            Ok(self.processes.borrow().keys().copied().collect())
        }
    }

    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");

        storage
            .begin_session(
                "s-foreign-live",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "a-live".into(),
                    cwd: "/w".into(),
                    thread: None,
                }),
                None,
                None,
                None,
            )
            .expect("begin live foreign");
        storage
            .set_session_pane("s-foreign-live", "w-hc", "p-hc", "hc")
            .expect("pane live foreign");
        storage
            .set_session_process("s-foreign-live", 4201, Some(1_700_000_001_000.0))
            .expect("pid live foreign");

        let processes = Rc::new(RefCell::new(HashMap::new()));
        processes.borrow_mut().insert(
            4201,
            ProcessInfo {
                ppid: 1,
                pgid: 4201,
                sid: 4201,
                started_at_ms: 1_700_000_001_000.0,
            },
        );
        processes.borrow_mut().insert(
            4209,
            ProcessInfo {
                ppid: 4201,
                pgid: 4209,
                sid: 4201,
                started_at_ms: 1_700_000_001_500.0,
            },
        );
        let table: Rc<dyn ProcessTable> = Rc::new(MutableProcessTable {
            processes: Rc::clone(&processes),
        });
        let fake = Rc::new(FakeRuntime::new().with_name("herdr"));
        let panes = create_panes(PaneDeps {
            storage: Rc::clone(&storage),
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            scanner: ProcessScanner::new(Rc::clone(&table)),
            table: Rc::clone(&table),
            run_id: run.id,
            socket_path: String::new(),
            env: Vec::new(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            paused: Rc::new(|| false),
            stopping: Rc::new(|| false),
            kill_grace_ms: 1,
        });

        let foreign = storage
            .session("s-foreign-live")
            .expect("read")
            .expect("row");
        panes.sweep(&foreign).await.expect("sweep foreign");
        assert!(fake.call_log().is_empty());

        // Simulate the parent shell exiting and descendant 4209 reparenting to PID 1.
        processes.borrow_mut().remove(&4201);
        processes.borrow_mut().insert(
            4209,
            ProcessInfo {
                ppid: 1,
                pgid: 4209,
                sid: 4201,
                started_at_ms: 1_700_000_001_500.0,
            },
        );

        assert_eq!(
            panes.matches(4209, 1_700_000_001_500.0).as_deref(),
            Some("s-foreign-live"),
            "reparented descendant of foreign session must still match its session"
        );
        let open_sessions = storage.open_sessions().expect("open");
        let caller = classify_caller(
            4209,
            &|pid, started| {
                open_sessions
                    .iter()
                    .find(|s| s.pid == Some(i64::from(pid)) && s.pid_started_at_ms == Some(started))
                    .map(|s| s.id.clone())
                    .or_else(|| panes.matches(pid, started))
            },
            &|_, _| None,
            &|pid| table.process_info(pid),
            1_700_000_002_000.0,
        );
        assert_eq!(
            caller,
            Caller::Session {
                session_id: "s-foreign-live".to_string()
            },
            "reparented foreign descendant must never be classified as Owner"
        );
        panes.stop().await;
    });
}

#[test]
fn done_discussion_with_live_foreign_session_does_not_abort_thread_sweep() {
    use fake_runtime::FakeRuntime;
    use fleet::config::schema::{FleetSpec, ProjectSpec};
    use fleet::daemon::exchange::ExchangePanes;
    use fleet::daemon::panes::{PaneDeps, create_panes};
    use fleet::daemon::threads::{ThreadDeps, create_threads};
    use fleet::harness::run::ProcessScanner;
    use fleet::runtime::PaneRuntime;
    use fleet::storage::db::{PaneFields, ThreadKind};
    use std::collections::{BTreeMap, HashMap};

    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");

        // 1. A discussion marked done whose live session belongs to foreign runtime "hc".
        storage
            .record_thread(&NewThread {
                id: "t-foreign-done".into(),
                project: "p1".into(),
                slug: "foreign-disc".into(),
                repo: None,
                dir: dir.path().to_string_lossy().into_owned(),
                task: "Foreign discussion".into(),
                created_by: "owner".into(),
                kind: Some(ThreadKind::Discussion),
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("foreign thread");
        storage
            .begin_session(
                "s-hc-disc",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t-foreign-done".into(),
                    cwd: dir.path().to_string_lossy().into_owned(),
                    thread: Some("t-foreign-done".into()),
                }),
                None,
                None,
                None,
            )
            .expect("begin foreign disc session");
        storage
            .set_session_pane("s-hc-disc", "w-hc", "p-hc", "hc")
            .expect("pane foreign disc");
        storage
            .set_session_process("s-hc-disc", 4401, Some(1_700_000_010_000.0))
            .expect("pid foreign disc");
        storage
            .set_thread_state(
                "t-foreign-done",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-hc-disc".into()),
                    error: None,
                },
            )
            .expect("working");
        storage
            .mark_thread_done("t-foreign-done", "2026-11-20T00:00:01.000Z")
            .expect("mark foreign done");

        // 2. A second discussion marked done with no open session (should resolve cleanly).
        storage
            .record_thread(&NewThread {
                id: "t-active-done".into(),
                project: "p1".into(),
                slug: "active-disc".into(),
                repo: None,
                dir: dir.path().to_string_lossy().into_owned(),
                task: "Active discussion".into(),
                created_by: "owner".into(),
                kind: Some(ThreadKind::Discussion),
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("active thread");
        storage
            .set_thread_state(
                "t-active-done",
                ThreadState::Working,
                &ThreadFields {
                    session_id: None,
                    error: None,
                },
            )
            .expect("working active");
        storage
            .mark_thread_done("t-active-done", "2026-11-20T00:00:02.000Z")
            .expect("mark active done");

        let mut processes = HashMap::new();
        processes.insert(
            4401,
            ProcessInfo {
                ppid: 1,
                pgid: 4401,
                sid: 4401,
                started_at_ms: 1_700_000_010_000.0,
            },
        );
        let table: Rc<dyn ProcessTable> = Rc::new(FakeProcessTable::with_synthetic(processes));
        let fake = Rc::new(FakeRuntime::new().with_name("herdr"));
        let panes = create_panes(PaneDeps {
            storage: Rc::clone(&storage),
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            scanner: ProcessScanner::new(Rc::clone(&table)),
            table,
            run_id: run.id,
            socket_path: String::new(),
            env: Vec::new(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            paused: Rc::new(|| false),
            stopping: Rc::new(|| false),
            kill_grace_ms: 1,
        });
        let foreign_row = storage.session("s-hc-disc").expect("read").expect("row");
        panes.sweep(&foreign_row).await.expect("sweep foreign");

        let project = ProjectSpec {
            slug: "p1".into(),
            goal: "Test".into(),
            dir: dir.path().to_string_lossy().into_owned(),
            repos: Vec::new(),
            instructions: String::new(),
            setup: None,
            thread_harness: HarnessProfile {
                kind: HarnessKind::Claude,
                model: None,
                args: None,
                context_limit: None,
            },
            follow_up_profile: None,
            relay: None,
            rules: Default::default(),
            can_ask: Vec::new(),
            worktree: Default::default(),
            linear: None,
            queue: None,
            orders: false,
        };
        let threads = create_threads(ThreadDeps {
            fleet: FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: vec![project].into(),
            },
            storage: Rc::clone(&storage),
            panes: Rc::new(Rc::clone(&panes)) as Rc<dyn ExchangePanes>,
            git: "/usr/bin/git".into(),
            context: Rc::new(|_| Ok(json!({}))),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            stopping: Rc::new(|| false),
            gh: None,
            context_size: None,
            turn: None,
            size_ms: None,
            sweep_ms: None,
            pr_sweep_ms: None,
            quiet_pr_ms: None,
            busy_wait_ms: None,
            sleep_after_ms: None,
            start_grace_ms: None,
            threads_root: Some(dir.path().to_string_lossy().into_owned()),
            remember: Rc::new(|_, _, _, _| Ok(())),
            harnesses: vec![HarnessKind::Claude],
            profiles: BTreeMap::new(),
            fallbacks: BTreeMap::new(),
            settings: None,
            pi_guard: None,
            adversaries: Vec::new(),
            one_shot: None,
            intake: None,
            moves: None,
            status_dir: None,
        });

        threads
            .sweep()
            .await
            .expect("sweep must not abort on foreign done discussion");

        assert_eq!(
            storage
                .thread("t-foreign-done")
                .expect("read")
                .expect("row")
                .state,
            ThreadState::Working,
            "foreign done discussion must be deferred while its foreign session lives"
        );
        assert_eq!(
            storage
                .thread("t-active-done")
                .expect("read")
                .expect("row")
                .state,
            ThreadState::Resolved,
            "active done discussion after the foreign one must still resolve during sweep"
        );
        assert!(
            fake.call_log().is_empty(),
            "active runtime must receive zero calls for the foreign discussion: {:?}",
            fake.call_log()
        );
        threads.stop().await;
        panes.stop().await;
    });
}

// it: keeps the Codex update prompt off, before any `--`, unless the profile sets the key
#[test]
fn keeps_the_codex_update_prompt_off_before_any_end_of_options_unless_the_profile_sets_the_key() {
    let profile = |kind: HarnessKind, args: &[&str]| HarnessProfile {
        kind,
        model: Some("m1".into()),
        args: Some(args.iter().map(|arg| (*arg).to_string()).collect()),
        context_limit: None,
    };
    let off = ["-c", "check_for_update_on_startup=false"];
    assert_eq!(
        pane_args(&profile(HarnessKind::Codex, &["--x"]), "fleet:a"),
        ["-m", "m1", "--x", off[0], off[1]]
    );
    assert_eq!(
        pane_args(
            &profile(
                HarnessKind::Codex,
                &["-c", "model_reasoning_effort=\"high\"", "--", "-m"]
            ),
            "fleet:a"
        ),
        [
            "-m",
            "m1",
            "-c",
            "model_reasoning_effort=\"high\"",
            off[0],
            off[1],
            "--",
            "-m"
        ]
    );
    for set in [
        &["-c", "check_for_update_on_startup=true"][..],
        &["--config", "check_for_update_on_startup=true"],
        &["--config=check_for_update_on_startup=true"],
        &["-ccheck_for_update_on_startup=true"],
        &["-c", "check_for_update_on_startup = true"],
        &["--config", "check_for_update_on_startup = true"],
        &["-c=check_for_update_on_startup=true"],
    ] {
        let mut expected = vec!["-m".to_string(), "m1".to_string()];
        expected.extend(set.iter().map(|arg| (*arg).to_string()));
        assert_eq!(
            pane_args(&profile(HarnessKind::Codex, set), "fleet:a"),
            expected
        );
    }
    assert_eq!(
        pane_args(
            &profile(
                HarnessKind::Codex,
                &["--", "-c", "check_for_update_on_startup=true"]
            ),
            "fleet:a"
        ),
        [
            "-m",
            "m1",
            off[0],
            off[1],
            "--",
            "-c",
            "check_for_update_on_startup=true"
        ]
    );
    assert_eq!(
        pane_args(&profile(HarnessKind::Claude, &["--x"]), "fleet:a"),
        ["--model", "m1", "--x", "--name", "fleet:a"]
    );
}
