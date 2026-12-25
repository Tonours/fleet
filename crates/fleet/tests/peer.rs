//! Port of `test/peer.test.ts`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run, sqlite_read, try_call};
use common::{FleetFixture, temp_dir, write_fleet};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::Daemon;
use fleet::daemon::daemon::{DaemonOneShotResult, DaemonOptions, OneShotRequest, start_daemon};
use fleet::daemon::socket::{
    Access, CallContext, CallError, CallResult, Connection, Method, Methods, SocketServer,
    SocketServerOptions, create_socket_server,
};
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::peer::caller::Caller;
use fleet::peer::native::{self, Native, NativeError, ProcessInfo, ProcessTable};
use fleet::storage::db::StorageError;
use platform::{TrackedChild, is_alive, logged_pids, node_path, read_fake_log, wait_for};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::sync::oneshot;

type Classify = Rc<dyn Fn(&Connection) -> Result<Caller, String>>;

fn fleet(binaries: &[&str]) -> common::Fleet {
    let bin = temp_dir();
    let fake = platform::install_fake_harness(bin.path());
    let lines: Vec<String> = binaries
        .iter()
        .map(|kind| format!("{kind} = \"{}\"", fake.display()))
        .collect();
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\n{}\n",
            node_path().display(),
            fake.display(),
            lines.join("\n")
        )),
        ..FleetFixture::default()
    });
    std::mem::forget(bin);
    fleet
}

fn setup() -> Setup {
    Setup::with_fleet(fleet(&["claude", "codex", "pi"]))
}

async fn with_daemon<F, Fut>(options: DaemonOptions, body: F)
where
    F: FnOnce(Rc<Daemon>) -> Fut,
    Fut: Future<Output = ()>,
{
    let daemon = Rc::new(start_daemon(options).await.expect("start"));
    body(Rc::clone(&daemon)).await;
    daemon.stop().await.expect("stop");
}

fn one_shot(cwd: &Path, prompt: &str, timeout_ms: i64) -> OneShotRequest {
    OneShotRequest {
        label: Default::default(),
        ask: None,
        harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: None,
            context_limit: None,
        },
        prompt: prompt.to_string(),
        cwd: cwd.to_string_lossy().into_owned(),
        timeout_ms,
        agent: None,
        chain: None,
        stack: None,
    }
}

fn log_of(cwd: &Path) -> PathBuf {
    cwd.join("fake-harness.log")
}

fn session_row(data_dir: &Path, id: &str) -> (Option<String>, Option<String>) {
    sqlite_read(
        data_dir,
        &format!("SELECT outcome, ended_at FROM sessions WHERE id = '{id}'"),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

fn done(result: DaemonOneShotResult) -> (OneShotResult, String) {
    match result {
        DaemonOneShotResult::Done { result, session_id } => {
            (result, session_id.unwrap_or_default())
        }
        DaemonOneShotResult::Paused => panic!("paused"),
    }
}

fn text_json(result: &OneShotResult) -> Value {
    serde_json::from_str(result.text.as_deref().unwrap_or("")).expect("json text")
}

async fn expect_all_dead(log: &Path) {
    let pids = logged_pids(log);
    assert!(!pids.is_empty());
    wait_for(|| pids.iter().all(|pid| !is_alive(*pid)), 1000).await;
}

fn refusal(session: &str) -> Value {
    json!({
        "ok": false,
        "code": "forbidden",
        "error": format!("owner action refused: caller descends from fleet session {session}; run it from a terminal outside fleet panes"),
    })
}

fn run_count_paused(data_dir: &Path) -> i64 {
    sqlite_read(data_dir, "SELECT count(*) AS n FROM sessions", |row| {
        row.get(0)
    })
}

// it: lets the owner pause and resume, persists the flag and reports it in status
#[test]
fn lets_the_owner_pause_and_resume_persists_the_flag_and_reports_it_in_status() {
    run(async {
        let setup = setup();
        with_daemon(setup.options(), |daemon| async move {
            assert_eq!(
                call(&daemon.socket_path, json!({"method": "pause"})).await,
                json!({"ok": true, "result": {"paused": true}})
            );
            let status = call(&daemon.socket_path, json!({"method": "status"})).await;
            assert_eq!(status["result"]["paused"], json!(true));
        })
        .await;
        let data_dir = setup.data_dir();
        with_daemon(setup.options(), |daemon| async move {
            let status = call(&daemon.socket_path, json!({"method": "status"})).await;
            assert_eq!(status["result"]["paused"], json!(true));
            let cwd = temp_dir();
            let result = daemon
                .run_one_shot(one_shot(cwd.path(), "reply hi", 10_000))
                .await
                .expect("run");
            assert_eq!(result, DaemonOneShotResult::Paused);
            assert_eq!(run_count_paused(&data_dir), 0);
            assert_eq!(
                call(&daemon.socket_path, json!({"method": "resume"})).await,
                json!({"ok": true, "result": {"paused": false}})
            );
        })
        .await;
    });
}

// it: refuses owner actions from a session and its descendants, not status
#[test]
fn refuses_owner_actions_from_a_session_and_its_descendants_not_status() {
    run(async {
        let setup = setup();
        let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let mut options = setup.options();
        let sink = Rc::clone(&lines);
        options.log = Some(Rc::new(move |line: &str| {
            sink.borrow_mut().push(line.to_string());
        }));
        with_daemon(options, |daemon| async move {
            let cwd = temp_dir();
            for mode in ["owner pause", "owner-child pause"] {
                let (result, session) = done(
                    daemon
                        .run_one_shot(one_shot(cwd.path(), mode, 10_000))
                        .await
                        .expect("run"),
                );
                assert_eq!(result.outcome, OneShotOutcome::Ok);
                assert_eq!(text_json(&result), refusal(&session));
            }
            let (status, _) = done(
                daemon
                    .run_one_shot(one_shot(cwd.path(), "owner status", 10_000))
                    .await
                    .expect("run"),
            );
            let parsed = text_json(&status);
            assert_eq!(parsed["ok"], json!(true));
            assert_eq!(parsed["result"]["paused"], json!(false));
        })
        .await;
        let refused = lines
            .borrow()
            .iter()
            .filter(|line| line.contains("refused"))
            .count();
        assert_eq!(refused, 2);
    });
}

// it: refuses an orphan whose setsid parent already exited, then kills it
#[test]
fn refuses_an_orphan_whose_setsid_parent_already_exited_then_kills_it() {
    run(async {
        let setup = setup();
        with_daemon(setup.options(), |daemon| async move {
            let cwd = temp_dir();
            let (result, session) = done(
                daemon
                    .run_one_shot(one_shot(cwd.path(), "orphan pause", 10_000))
                    .await
                    .expect("run"),
            );
            assert_eq!(result.outcome, OneShotOutcome::Ok);
            assert_eq!(text_json(&result), refusal(&session));
            assert!(
                read_fake_log(&log_of(cwd.path()))
                    .iter()
                    .any(|entry| entry["role"] == json!("orphan"))
            );
            expect_all_dead(&log_of(cwd.path())).await;
            let status = call(&daemon.socket_path, json!({"method": "status"})).await;
            assert_eq!(status["result"]["paused"], json!(false));
        })
        .await;
    });
}

fn sync_method(
    access: Access,
    handler: impl Fn(&CallContext) -> CallResult<Value> + 'static,
) -> Method {
    Method {
        access,
        handler: Rc::new(move |_, context| {
            let result = handler(&context);
            Box::pin(std::future::ready(result))
        }),
    }
}

fn owner_caller() -> Classify {
    Rc::new(|_| Ok(Caller::Owner))
}

fn caller_json(caller: &Caller) -> Value {
    match caller {
        Caller::Owner => json!({"kind": "owner"}),
        Caller::Session { session_id } => json!({"kind": "session", "sessionId": session_id}),
        Caller::Unknown { reason } => json!({"kind": "unknown", "reason": reason}),
    }
}

// it: refuses an unverifiable caller and leaves the handler untouched
#[test]
fn refuses_an_unverifiable_caller_and_leaves_the_handler_untouched() {
    run(async {
        let called = Rc::new(Cell::new(false));
        let methods = |called: &Rc<Cell<bool>>| {
            let flag = Rc::clone(called);
            let mut methods = Methods::new();
            methods.insert(
                "act".into(),
                sync_method(Access::Owner, move |_| {
                    flag.set(true);
                    Ok(json!(true))
                }),
            );
            methods
        };
        let server = create_socket_server(
            methods(&called),
            SocketServerOptions::new(
                Rc::new(|_| {
                    Ok(Caller::Unknown {
                        reason: "test".into(),
                    })
                }),
                Rc::new(|_| {}),
            ),
        );
        let thrower = create_socket_server(
            methods(&called),
            SocketServerOptions::new(
                Rc::new(|_| Err("getsockopt LOCAL_PEERPID failed".to_string())),
                Rc::new(|_| {}),
            ),
        );
        let dir = temp_dir();
        server.listen(&dir.path().join("a.sock")).expect("listen");
        thrower.listen(&dir.path().join("b.sock")).expect("listen");
        for name in ["a.sock", "b.sock"] {
            assert_eq!(
                call(&dir.path().join(name), json!({"method": "act"})).await,
                json!({"ok": false, "code": "forbidden", "error": "owner action refused: cannot verify the caller"})
            );
        }
        assert!(!called.get());
        server.close();
        thrower.close();
    });
}

// it: interrupts running one-shots on pause and kills their processes
#[test]
fn interrupts_running_one_shots_on_pause_and_kills_their_processes() {
    run(async {
        let setup = setup();
        let data_dir = setup.data_dir();
        with_daemon(setup.options(), |daemon| async move {
            let cwd = temp_dir();
            let runner = Rc::clone(&daemon);
            let request = one_shot(cwd.path(), "hang-setsid", 10_000);
            let pending =
                tokio::task::spawn_local(async move { runner.run_one_shot(request).await });
            wait_for(
                || {
                    read_fake_log(&log_of(cwd.path()))
                        .iter()
                        .any(|entry| entry.get("grandchild").is_some())
                },
                5000,
            )
            .await;
            assert_eq!(
                call(&daemon.socket_path, json!({"method": "pause"})).await,
                json!({"ok": true, "result": {"paused": true}})
            );
            let (result, session) = done(pending.await.expect("join").expect("run"));
            assert_eq!(result.outcome, OneShotOutcome::Interrupted);
            assert_eq!(
                session_row(&data_dir, &session).0.as_deref(),
                Some("interrupted")
            );
            expect_all_dead(&log_of(cwd.path())).await;
        })
        .await;
    });
}

// it: keeps a paused one-shot interrupted when stop() overlaps its kill
#[test]
fn keeps_a_paused_one_shot_interrupted_when_stop_overlaps_its_kill() {
    run(async {
        let setup = setup();
        let daemon = Rc::new(start_daemon(setup.options()).await.expect("start"));
        let cwd = temp_dir();
        let runner = Rc::clone(&daemon);
        let request = one_shot(cwd.path(), "trap", 10_000);
        let pending = tokio::task::spawn_local(async move { runner.run_one_shot(request).await });
        wait_for(|| !read_fake_log(&log_of(cwd.path())).is_empty(), 5000).await;
        assert_eq!(
            call(&daemon.socket_path, json!({"method": "pause"})).await,
            json!({"ok": true, "result": {"paused": true}})
        );
        daemon.stop().await.expect("stop");
        let (_, session) = done(pending.await.expect("join").expect("run"));
        assert_eq!(
            session_row(&setup.data_dir(), &session).0.as_deref(),
            Some("interrupted")
        );
    });
}

// it: records the session with its pid, outcome and tokens
#[test]
fn records_the_session_with_its_pid_outcome_and_tokens() {
    run(async {
        let setup = setup();
        let data_dir = setup.data_dir();
        with_daemon(setup.options(), |daemon| async move {
            let cwd = temp_dir();
            let (result, session) = done(
                daemon
                    .run_one_shot(one_shot(cwd.path(), "reply hi", 10_000))
                    .await
                    .expect("run"),
            );
            assert_eq!(result.outcome, OneShotOutcome::Ok);
            assert_eq!(result.text.as_deref(), Some("hi"));
            assert_eq!(result.exit_code, Some(0));
            #[allow(clippy::type_complexity)]
            let row: (String, i64, String, String, i64, f64, String, i64, i64, i64, i64) =
                sqlite_read(&data_dir, "SELECT id, run_id, kind, harness, pid, pid_started_at_ms, outcome, exit_code, input_tokens, cached_input_tokens, output_tokens FROM sessions", |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                        row.get(10)?,
                    ))
                });
            assert_eq!(row.0, session);
            assert_eq!(row.1, daemon.run.id);
            assert_eq!((row.2.as_str(), row.3.as_str()), ("one-shot", "claude"));
            assert!(row.4 > 0 && row.5 > 0.0);
            assert_eq!(row.6, "ok");
            assert_eq!((row.7, row.8, row.9, row.10), (0, 15, 7, 2));
        })
        .await;
    });
}

// it: names the kind when no binary is configured and rejects bad requests
#[test]
fn names_the_kind_when_no_binary_is_configured_and_rejects_bad_requests() {
    run(async {
        let setup = Setup::with_fleet(fleet(&["claude"]));
        with_daemon(setup.options(), |daemon| async move {
            let cwd = temp_dir();
            let mut codex = one_shot(cwd.path(), "reply hi", 10_000);
            codex.harness.kind = HarnessKind::Codex;
            let (result, _) = done(daemon.run_one_shot(codex).await.expect("run"));
            assert_eq!(result.outcome, OneShotOutcome::SpawnFailed);
            assert!(result.error.expect("error").contains("codex"));
            let big = "x".repeat(1024 * 1024 + 1);
            assert!(matches!(
                daemon
                    .run_one_shot(one_shot(cwd.path(), &big, 10_000))
                    .await,
                Err(CallError::Range(_))
            ));
            assert!(matches!(
                daemon
                    .run_one_shot(one_shot(cwd.path(), "reply hi", 0))
                    .await,
                Err(CallError::Range(_))
            ));
            match daemon
                .run_one_shot(one_shot(cwd.path(), "reply hi", 1 << 31))
                .await
            {
                Err(error) => assert!(
                    error
                        .message()
                        .contains("timeoutMs must be an integer from 1 to 2147483647")
                ),
                Ok(other) => panic!("unexpected {other:?}"),
            }
        })
        .await;
    });
}

// it: records the pid and start time while the harness still runs
#[test]
fn records_the_pid_and_start_time_while_the_harness_still_runs() {
    run(async {
        let setup = setup();
        let data_dir = setup.data_dir();
        with_daemon(setup.options(), |daemon| async move {
            let cwd = temp_dir();
            let runner = Rc::clone(&daemon);
            let request = one_shot(cwd.path(), "hang", 3000);
            let pending =
                tokio::task::spawn_local(async move { runner.run_one_shot(request).await });
            wait_for(|| !read_fake_log(&log_of(cwd.path())).is_empty(), 5000).await;
            let pid = read_fake_log(&log_of(cwd.path()))[0]["pid"]
                .as_i64()
                .expect("pid");
            let row: (i64, f64, Option<String>) = sqlite_read(
                &data_dir,
                "SELECT pid, pid_started_at_ms, ended_at FROM sessions",
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            );
            assert_eq!(row.0, pid);
            assert_eq!(
                Some(row.1),
                native::process_info(pid as i32).map(|info| info.started_at_ms)
            );
            assert_eq!(row.2, None);
            call(&daemon.socket_path, json!({"method": "pause"})).await;
            let (result, _) = done(pending.await.expect("join").expect("run"));
            assert_eq!(result.outcome, OneShotOutcome::Interrupted);
        })
        .await;
    });
}

struct Watched {
    children: RefCell<Vec<i32>>,
}

impl ProcessTable for Watched {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        let info = native::process_info(pid);
        if info.is_some_and(|info| info.ppid == std::process::id() as i32) {
            let mut seen = self.children.borrow_mut();
            if !seen.contains(&pid) {
                seen.push(pid);
            }
        }
        info
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        native::list_pids()
    }
}

impl Native for Watched {
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
        native::peer_pid(fd)
    }
}

struct FixedPeer;

impl ProcessTable for FixedPeer {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        native::process_info(pid)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        native::list_pids()
    }
}

impl Native for FixedPeer {
    fn peer_pid(&self, _fd: RawFd) -> Result<i32, NativeError> {
        Ok(1)
    }
}

// it: closes the row as spawn-failed when recording the process fails
#[test]
fn closes_the_row_as_spawn_failed_when_recording_the_process_fails() {
    run(async {
        let setup = setup();
        let data_dir = setup.data_dir();
        start_daemon(setup.options())
            .await
            .expect("start")
            .stop()
            .await
            .expect("stop");
        let db = rusqlite::Connection::open(data_dir.join("fleet.sqlite")).expect("open");
        db.execute_batch(
            "CREATE TRIGGER no_pid BEFORE UPDATE OF pid ON sessions BEGIN SELECT RAISE(ABORT, 'pid write refused'); END",
        )
        .expect("trigger");
        drop(db);
        let watched = Rc::new(Watched {
            children: RefCell::new(Vec::new()),
        });
        let mut options = setup.options();
        let factory = Rc::clone(&watched);
        options.native = Some(Rc::new(move || Ok(Rc::clone(&factory) as Rc<dyn Native>)));
        with_daemon(options, |daemon| async move {
            let cwd = temp_dir();
            let (result, session) = done(
                daemon
                    .run_one_shot(one_shot(cwd.path(), "hang", 10_000))
                    .await
                    .expect("run"),
            );
            assert_eq!(result.outcome, OneShotOutcome::SpawnFailed);
            assert_eq!(result.exit_code, None);
            assert!(result.error.expect("error").contains("pid write refused"));
            let row = session_row(&data_dir, &session);
            assert_eq!(row.0.as_deref(), Some("spawn-failed"));
            assert!(row.1.is_some());
            let children: Vec<i32> = watched.children.borrow().iter().take(1).copied().collect();
            assert!(!children.is_empty());
            wait_for(
                || children.iter().all(|pid| !is_alive(i64::from(*pid))),
                1000,
            )
            .await;
        })
        .await;
    });
}

// it: kills a SIGTERM-trapping one-shot on stop and closes its row
#[test]
fn kills_a_sigterm_trapping_one_shot_on_stop_and_closes_its_row() {
    run(async {
        let setup = setup();
        let daemon = Rc::new(start_daemon(setup.options()).await.expect("start"));
        let cwd = temp_dir();
        let runner = Rc::clone(&daemon);
        let request = one_shot(cwd.path(), "trap", 10_000);
        let pending = tokio::task::spawn_local(async move { runner.run_one_shot(request).await });
        wait_for(|| !read_fake_log(&log_of(cwd.path())).is_empty(), 5000).await;
        daemon.stop().await.expect("stop");
        for pid in logged_pids(&log_of(cwd.path())) {
            assert!(!is_alive(pid));
        }
        let (result, session) = done(pending.await.expect("join").expect("run"));
        assert_eq!(result.outcome, OneShotOutcome::Interrupted);
        assert_eq!(
            session_row(&setup.data_dir(), &session).0.as_deref(),
            Some("daemon-stopped")
        );
    });
}

fn node_child(script: &str, args: &[&str], stdin: Stdio, stdout: Stdio) -> TrackedChild {
    let child = Command::new(node_path())
        .arg("-e")
        .arg(script)
        .args(args)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn node");
    TrackedChild(child)
}

// it: sweeps dead rows and kills the tree of a one-shot that outlived its daemon
#[test]
fn sweeps_dead_rows_and_kills_the_tree_of_a_one_shot_that_outlived_its_daemon() {
    run(async {
        let setup = setup();
        let data_dir = setup.data_dir();
        start_daemon(setup.options())
            .await
            .expect("start")
            .stop()
            .await
            .expect("stop");
        let mut helper = node_child(
            "const c = require('node:child_process').spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore' }); process.stdout.write(String(c.pid) + '\\n'); setInterval(() => {}, 1000);",
            &[],
            Stdio::null(),
            Stdio::piped(),
        );
        let mut line = String::new();
        BufReader::new(helper.0.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("read grandchild");
        let grandchild: i64 = line.trim().parse().expect("pid");
        let bystander = node_child(
            "setInterval(() => {}, 1000)",
            &[],
            Stdio::null(),
            Stdio::null(),
        );
        let mut dead = Command::new(node_path())
            .args(["-e", ""])
            .spawn()
            .expect("spawn dead");
        let dead_pid = i64::from(dead.id());
        dead.wait().expect("wait dead");
        let helper_pid = i64::from(helper.0.id());
        let bystander_pid = i64::from(bystander.0.id());
        let started = |pid: i64| {
            native::process_info(pid as i32)
                .map(|info| info.started_at_ms)
                .unwrap_or(0.0)
        };
        let storage = open_storage(data_dir.join("fleet.sqlite")).expect("open");
        let begin = |id: &str| {
            storage
                .begin_session(id, 1, "claude", None, None, None, None)
                .expect("begin");
        };
        begin("orphaned");
        storage
            .set_session_process("orphaned", helper_pid, Some(started(helper_pid)))
            .expect("process");
        begin("reused");
        storage
            .set_session_process("reused", bystander_pid, Some(started(bystander_pid) + 5.0))
            .expect("process");
        begin("dead");
        storage
            .set_session_process("dead", dead_pid, Some(1.0))
            .expect("process");
        begin("no-pid");
        begin("no-start");
        storage
            .set_session_process("no-start", bystander_pid, None)
            .expect("process");
        storage.close().expect("close");

        with_daemon(setup.options(), |daemon| async move {
            for id in ["orphaned", "reused", "dead", "no-pid", "no-start"] {
                assert_eq!(session_row(&data_dir, id).0.as_deref(), Some("crashed"));
            }
            wait_for(
                || {
                    let _ = helper.0.try_wait();
                    !is_alive(helper_pid) && !is_alive(grandchild)
                },
                1000,
            )
            .await;
            assert!(is_alive(bystander_pid));
            let status = call(&daemon.socket_path, json!({"method": "status"})).await;
            assert_eq!(status["result"]["paused"], json!(false));
        })
        .await;
        drop(bystander);
    });
}

// it: classifies a kept connection again on every owner request
#[test]
fn classifies_a_kept_connection_again_on_every_owner_request() {
    run(async {
        let setup = setup();
        let data_dir = setup.data_dir();
        with_daemon(setup.options(), |daemon| async move {
            let socket = daemon.socket_path.to_string_lossy().into_owned();
            let mut client = node_child(
                "const s = require('node:net').connect(process.argv[1]); s.setEncoding('utf8'); s.on('data', (d) => process.stdout.write(d)); s.on('connect', () => { process.stdout.write('connected\\n'); process.stdin.setEncoding('utf8'); process.stdin.on('data', () => s.write('{\"method\":\"resume\"}\\n')); });",
                &[&socket],
                Stdio::piped(),
                Stdio::piped(),
            );
            let reader = Arc::new(Mutex::new(BufReader::new(
                client.0.stdout.take().expect("stdout"),
            )));
            let mut stdin = client.0.stdin.take().expect("stdin");
            let next = |reader: Arc<Mutex<BufReader<std::process::ChildStdout>>>| async move {
                tokio::task::spawn_blocking(move || {
                    let mut line = String::new();
                    reader
                        .lock()
                        .expect("lock")
                        .read_line(&mut line)
                        .expect("read");
                    line.trim().to_string()
                })
                .await
                .expect("join")
            };
            assert_eq!(next(Arc::clone(&reader)).await, "connected");
            stdin.write_all(b"go\n").expect("write");
            let answer: Value =
                serde_json::from_str(&next(Arc::clone(&reader)).await).expect("json");
            assert_eq!(answer, json!({"ok": true, "result": {"paused": false}}));
            let storage = open_storage(data_dir.join("fleet.sqlite")).expect("open");
            storage
                .begin_session("late", daemon.run.id, "claude", None, None, None, None)
                .expect("begin");
            let pid = i64::from(client.0.id());
            storage
                .set_session_process(
                    "late",
                    pid,
                    Some(
                        native::process_info(pid as i32)
                            .map(|info| info.started_at_ms)
                            .unwrap_or(0.0),
                    ),
                )
                .expect("process");
            storage.close().expect("close");
            stdin.write_all(b"go\n").expect("write");
            let answer: Value =
                serde_json::from_str(&next(Arc::clone(&reader)).await).expect("json");
            assert_eq!(
                answer,
                json!({
                    "ok": false,
                    "code": "forbidden",
                    "error": "owner action refused: caller descends from fleet session late; run it from a terminal outside fleet panes",
                })
            );
        })
        .await;
    });
}

// it: refuses to start without the native module, before the socket probe
#[test]
fn refuses_to_start_without_the_native_module_before_the_socket_probe() {
    run(async {
        let setup = Setup::first_start(fleet(&["claude", "codex", "pi"]));
        let mut options = setup.options();
        options.native = Some(Rc::new(|| Err("the native module is missing".to_string())));
        match start_daemon(options).await {
            Ok(_) => panic!("startup should fail"),
            Err(error) => assert!(error.to_string().contains("the native module is missing")),
        }
        assert!(!setup.data_dir().join("fleet.sqlite").exists());
        with_daemon(setup.options(), |_| async {
            let mut options = setup.options();
            options.native = Some(Rc::new(|| Err("the native module is missing".to_string())));
            match start_daemon(options).await {
                Ok(_) => panic!("startup should fail"),
                Err(error) => {
                    assert!(error.to_string().contains("the native module is missing"));
                }
            }
        })
        .await;
    });
}

// it: refuses to start when the peerPid self-check fails
#[test]
fn refuses_to_start_when_the_peer_pid_self_check_fails() {
    run(async {
        let setup = setup();
        let mut options = setup.options();
        options.native = Some(Rc::new(|| Ok(Rc::new(FixedPeer) as Rc<dyn Native>)));
        match start_daemon(options).await {
            Ok(_) => panic!("startup should fail"),
            Err(error) => assert!(
                error
                    .to_string()
                    .contains("peerPid self-check failed: peer pid 1, expected"),
                "{error}"
            ),
        }
        assert!(!setup.socket().exists());
        let reason: String =
            sqlite_read(&setup.data_dir(), "SELECT reason FROM daemon_runs", |row| {
                row.get(0)
            });
        assert_eq!(reason, "startup-failed");
    });
}

struct Served {
    path: PathBuf,
    lines: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    socket: SocketServer,
    _dir: tempfile::TempDir,
}

impl Served {
    async fn call(&self, body: Value) -> Value {
        call(&self.path, body).await
    }

    fn close(&self) {
        self.socket.destroy_connections();
        self.socket.close();
    }
}

fn session(id: &str) -> Classify {
    let id = id.to_string();
    Rc::new(move |_| {
        Ok(Caller::Session {
            session_id: id.clone(),
        })
    })
}

fn unknown_caller() -> Classify {
    Rc::new(|_| {
        Ok(Caller::Unknown {
            reason: "test".into(),
        })
    })
}

fn default_methods() -> Methods {
    let mut methods = Methods::new();
    methods.insert(
        "look".into(),
        sync_method(Access::Any, |_| Ok(json!("looked"))),
    );
    methods.insert(
        "act".into(),
        sync_method(Access::Owner, |_| Ok(json!("acted"))),
    );
    methods.insert(
        "ask".into(),
        sync_method(Access::Session, |context| {
            Ok(caller_json(&(context.caller)()))
        }),
    );
    methods
}

fn serve(classify: Classify, methods: Methods, stopping: Option<Rc<dyn Fn() -> bool>>) -> Served {
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let fatal: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let fatal_sink = Rc::clone(&fatal);
    let mut options = SocketServerOptions::new(
        classify,
        Rc::new(move |error: &StorageError| {
            fatal_sink.borrow_mut().push(error.message().to_string());
        }),
    );
    let line_sink = Rc::clone(&lines);
    options.log = Rc::new(move |line: &str| line_sink.borrow_mut().push(line.to_string()));
    if let Some(stopping) = stopping {
        options.stopping = stopping;
    }
    let socket = create_socket_server(methods, options);
    let dir = temp_dir();
    let path = dir.path().join("s.sock");
    socket.listen(&path).expect("listen");
    Served {
        path,
        lines,
        fatal,
        socket,
        _dir: dir,
    }
}

// it: refuses session commands from the owner and from an unverifiable caller, logging each once
#[test]
fn refuses_session_commands_from_the_owner_and_from_an_unverifiable_caller_logging_each_once() {
    run(async {
        let owner = serve(owner_caller(), default_methods(), None);
        let unknown = serve(unknown_caller(), default_methods(), None);
        assert_eq!(
            owner.call(json!({"method": "ask"})).await,
            json!({"ok": false, "code": "forbidden", "error": "session command refused: the caller is not a fleet session"})
        );
        assert_eq!(
            unknown.call(json!({"method": "ask"})).await,
            json!({"ok": false, "code": "forbidden", "error": "session command refused: cannot verify the caller (test)"})
        );
        assert_eq!(
            unknown.call(json!({"method": "act"})).await,
            json!({"ok": false, "code": "forbidden", "error": "owner action refused: cannot verify the caller"})
        );
        let looked = owner.call(json!({"method": "look"})).await;
        assert_eq!(looked["ok"], json!(true));
        assert_eq!(looked["result"], json!("looked"));
        assert_eq!(
            *owner.lines.borrow(),
            vec![
                "session command refused: the caller is not a fleet session".to_string(),
                "friction socket rule=session method=ask caller=owner".to_string(),
            ]
        );
        assert_eq!(
            *unknown.lines.borrow(),
            vec![
                "session command refused: cannot verify the caller (test)".to_string(),
                "friction socket rule=session method=ask caller=unknown".to_string(),
                "owner action refused: test".to_string(),
                "friction socket rule=owner method=act caller=unknown".to_string(),
            ]
        );
        owner.close();
        unknown.close();
    });
}

// it: adds the next step to the reply of a verified caller, and keeps the log to the cause
#[test]
fn a_next_step_reaches_only_a_verified_caller_and_never_the_log() {
    run(async {
        let next = |classify: Classify| {
            let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
            let mut methods = Methods::new();
            for (name, error) in [
                ("steer", CallError::range("unknown thread t9")),
                ("context", CallError::range("unknown project p9")),
                ("other", CallError::range("unknown question q9")),
                ("note", CallError::refused("note refused: no thread")),
            ] {
                let error = RefCell::new(Some(error));
                methods.insert(
                    name.into(),
                    sync_method(Access::Any, move |context| {
                        (context.caller)();
                        Err(error.borrow_mut().take().expect("one call"))
                    }),
                );
            }
            let mut options = SocketServerOptions::new(classify, Rc::new(|_| {}));
            let sink = Rc::clone(&lines);
            options.log = Rc::new(move |line: &str| sink.borrow_mut().push(line.to_string()));
            let socket = create_socket_server(methods, options);
            let dir = temp_dir();
            let path = dir.path().join("s.sock");
            socket.listen(&path).expect("listen");
            Served {
                path,
                lines,
                fatal: Rc::default(),
                socket,
                _dir: dir,
            }
        };
        for (classify, command) in [
            (owner_caller(), Some("`fleet context`")),
            (session("s1"), Some("`fleet context`, if you may run it,")),
            (unknown_caller(), None),
        ] {
            let served = next(classify);
            let step = |lists: &str| {
                command.map_or_else(String::new, |command| format!("; {command} {lists}"))
            };
            for (method, cause, step) in [
                ("steer", "unknown thread t9", step("lists the live threads")),
                ("context", "unknown project p9", step("lists the projects")),
                ("other", "unknown question q9", String::new()),
            ] {
                let reply = served.call(json!({ "method": method })).await;
                assert_eq!(reply["error"], json!(format!("{cause}{step}")));
            }
            let reply = served
                .call(json!({"method": "note", "params": {"text": "x"}}))
                .await;
            assert_eq!(
                reply["error"],
                "note refused: no thread; put the text in your answer instead"
            );
            assert!(
                served
                    .lines
                    .borrow()
                    .iter()
                    .any(|line| line.starts_with("note refused: no thread"))
            );
            for line in served.lines.borrow().iter() {
                assert!(
                    !line.contains("fleet context") && !line.contains("your answer"),
                    "{line}"
                );
            }
            served.close();
        }
        // Clearing a note has no text to put anywhere.
        let served = next(session("s1"));
        let reply = served
            .call(json!({"method": "note", "params": {"clear": true}}))
            .await;
        assert_eq!(reply["error"], "note refused: no thread");
        served.close();
    });
}

// it: hands the classified session to a session method and refuses it owner methods
#[test]
fn hands_the_classified_session_to_a_session_method_and_refuses_it_owner_methods() {
    run(async {
        let served = serve(session("s1"), default_methods(), None);
        assert_eq!(
            served.call(json!({"method": "ask"})).await,
            json!({"ok": true, "result": {"kind": "session", "sessionId": "s1"}})
        );
        assert_eq!(
            served.call(json!({"method": "act"})).await,
            json!({"ok": false, "code": "forbidden", "error": "owner action refused: caller descends from fleet session s1; run it from a terminal outside fleet panes"})
        );
        assert_eq!(
            *served.lines.borrow(),
            vec![
                "owner action refused: caller descends from session s1".to_string(),
                "friction socket rule=owner method=act caller=session session=s1".to_string(),
            ]
        );
        served.close();
    });
}

#[test]
fn logs_a_handler_refusal_with_the_refused_session_once() {
    run(async {
        let methods = || {
            let mut methods = default_methods();
            methods.insert(
                "deny".into(),
                sync_method(Access::Any, |context| {
                    (context.caller)();
                    Err(CallError::refused("deny refused"))
                }),
            );
            methods.insert(
                "deny-named".into(),
                sync_method(Access::Any, |context| {
                    (context.caller)();
                    Err(CallError::refused("session s1 may not deny"))
                }),
            );
            methods.insert(
                "deny-unasked".into(),
                sync_method(Access::Any, |_| Err(CallError::refused("deny unasked"))),
            );
            methods
        };
        let served = serve(session("s1"), methods(), None);
        assert_eq!(
            served.call(json!({"method": "deny"})).await,
            json!({"ok": false, "code": "refused", "error": "deny refused"})
        );
        served.call(json!({"method": "deny-named"})).await;
        served.call(json!({"method": "deny-unasked"})).await;
        assert_eq!(
            *served.lines.borrow(),
            vec![
                "friction socket rule=handler method=deny caller=session session=s1".to_string(),
                "deny refused [session s1]".to_string(),
                "friction socket rule=handler method=deny-named caller=session session=s1"
                    .to_string(),
                "session s1 may not deny".to_string(),
                "friction socket rule=handler method=deny-unasked caller=unclassified".to_string(),
                "deny unasked".to_string(),
            ]
        );
        served.close();
        let owner = serve(owner_caller(), methods(), None);
        owner.call(json!({"method": "deny"})).await;
        assert_eq!(
            *owner.lines.borrow(),
            vec![
                "friction socket rule=handler method=deny caller=owner".to_string(),
                "deny refused".to_string(),
            ]
        );
        owner.close();
    });
}

// it: checks a session claim on every access class
#[test]
fn checks_a_session_claim_on_every_access_class() {
    run(async {
        let owner = serve(owner_caller(), default_methods(), None);
        let other = serve(session("s1"), default_methods(), None);
        let unknown = serve(unknown_caller(), default_methods(), None);
        for method in ["look", "act", "ask"] {
            assert_eq!(
                owner.call(json!({"method": method, "session": "s9"})).await,
                json!({"ok": false, "code": "forbidden", "error": "caller claims session s9 but is not a fleet session"})
            );
            assert_eq!(
                other.call(json!({"method": method, "session": "s9"})).await,
                json!({"ok": false, "code": "forbidden", "error": "caller claims session s9 but runs in session s1"})
            );
            assert_eq!(
                unknown
                    .call(json!({"method": method, "session": "s9"}))
                    .await,
                json!({"ok": false, "code": "forbidden", "error": "caller claims session s9 but cannot be verified (test)"})
            );
            for claim in [json!(""), json!(7), Value::Null] {
                assert_eq!(
                    owner
                        .call(json!({"method": method, "session": claim}))
                        .await,
                    json!({"ok": false, "code": "bad_request", "error": "invalid session claim"})
                );
            }
        }
        let asked = other.call(json!({"method": "ask", "session": "s1"})).await;
        assert_eq!(asked["ok"], json!(true));
        let looked = other.call(json!({"method": "look", "session": "s1"})).await;
        assert_eq!(looked["ok"], json!(true));
        assert_eq!(looked["result"], json!("looked"));
        let counted = |lines: &[String]| {
            lines
                .iter()
                .filter(|line| line.starts_with("friction "))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(owner.lines.borrow().len(), 24);
        assert_eq!(counted(&owner.lines.borrow()).len(), 12);
        assert_eq!(
            counted(&other.lines.borrow()),
            ["look", "act", "ask"]
                .map(|method| format!(
                    "friction socket rule=claim method={method} caller=session session=s1"
                ))
                .to_vec()
        );
        assert_eq!(other.lines.borrow().len(), 6);
        owner.close();
        other.close();
        unknown.close();
    });
}

// it: does not classify an any method that does not use the caller
#[test]
fn does_not_classify_an_any_method_that_does_not_use_the_caller() {
    run(async {
        let classified = Rc::new(Cell::new(0));
        let counter = Rc::clone(&classified);
        let served = serve(
            Rc::new(move |_| {
                counter.set(counter.get() + 1);
                Ok(Caller::Owner)
            }),
            default_methods(),
            None,
        );
        served.call(json!({"method": "look"})).await;
        assert_eq!(classified.get(), 0);
        served.call(json!({"method": "act"})).await;
        assert_eq!(classified.get(), 1);
        served.close();
    });
}

type Release = Rc<RefCell<Option<oneshot::Sender<()>>>>;

fn held_method(release: &Release, answer: &'static str) -> Method {
    let slot = Rc::clone(release);
    Method {
        access: Access::Any,
        handler: Rc::new(move |_, _| {
            let (sender, receiver) = oneshot::channel();
            *slot.borrow_mut() = Some(sender);
            Box::pin(async move {
                let _ = receiver.await;
                Ok(json!(answer))
            })
        }),
    }
}

fn release(slot: &Release) {
    if let Some(sender) = slot.borrow_mut().take() {
        let _ = sender.send(());
    }
}

// it: answers pipelined requests in order while the first one is pending
#[test]
fn answers_pipelined_requests_in_order_while_the_first_one_is_pending() {
    run(async {
        let slot: Release = Rc::new(RefCell::new(None));
        let mut methods = Methods::new();
        methods.insert("slow".into(), held_method(&slot, "slow"));
        methods.insert(
            "fast".into(),
            sync_method(Access::Any, |_| Ok(json!("fast"))),
        );
        let served = serve(owner_caller(), methods, None);
        let stream = tokio::net::UnixStream::connect(&served.path)
            .await
            .expect("connect");
        let (read, mut write) = stream.into_split();
        let mut lines = tokio::io::BufReader::new(read).lines();
        write
            .write_all(b"{\"id\":1,\"method\":\"slow\"}\n{\"id\":2,\"method\":\"fast\"}\n")
            .await
            .expect("write");
        let early =
            tokio::time::timeout(std::time::Duration::from_millis(100), lines.next_line()).await;
        assert!(early.is_err());
        release(&slot);
        let mut received = Vec::new();
        for _ in 0..2 {
            let line = lines.next_line().await.expect("read").expect("line");
            received.push(serde_json::from_str::<Value>(&line).expect("json"));
        }
        assert_eq!(
            received,
            vec![
                json!({"id": 1, "ok": true, "result": "slow"}),
                json!({"id": 2, "ok": true, "result": "fast"}),
            ]
        );
        served.close();
    });
}

// it: hands a storage error from an async handler to onFatal
#[test]
fn hands_a_storage_error_from_an_async_handler_to_on_fatal() {
    run(async {
        let root = temp_dir();
        let storage = Rc::new(open_storage(root.path().join("fleet.sqlite")).expect("open"));
        storage.close().expect("close");
        let mut methods = Methods::new();
        let reading = Rc::clone(&storage);
        methods.insert(
            "boom".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(move |_, _| {
                    let storage = Rc::clone(&reading);
                    Box::pin(async move {
                        storage.paused()?;
                        Ok(Value::Null)
                    })
                }),
            },
        );
        let served = serve(owner_caller(), methods, None);
        let response = served.call(json!({"method": "boom"})).await;
        assert_eq!(response["ok"], json!(false));
        assert!(
            response["error"]
                .as_str()
                .expect("error")
                .starts_with("storage:")
        );
        assert_eq!(served.fatal.borrow().len(), 1);
        served.close();
    });
}

// it: aborts a handler's signal when its connection closes
#[test]
fn aborts_a_handler_s_signal_when_its_connection_closes() {
    run(async {
        let seen = Rc::new(Cell::new(false));
        let aborted = Rc::new(Cell::new(false));
        let mut methods = Methods::new();
        let (seen_flag, aborted_flag) = (Rc::clone(&seen), Rc::clone(&aborted));
        methods.insert(
            "hold".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(move |_, context| {
                    seen_flag.set(true);
                    let aborted = Rc::clone(&aborted_flag);
                    Box::pin(async move {
                        context.signal.wait_aborted().await;
                        aborted.set(true);
                        Ok(Value::Null)
                    })
                }),
            },
        );
        let served = serve(owner_caller(), methods, None);
        let mut stream = tokio::net::UnixStream::connect(&served.path)
            .await
            .expect("connect");
        stream
            .write_all(b"{\"method\":\"hold\"}\n")
            .await
            .expect("write");
        wait_for(|| seen.get(), 5000).await;
        drop(stream);
        wait_for(|| aborted.get(), 5000).await;
        served.close();
    });
}

// it: refuses new requests while stopping and drains pending responses first
#[test]
fn refuses_new_requests_while_stopping_and_drains_pending_responses_first() {
    run(async {
        let stopping = Rc::new(Cell::new(false));
        let slot: Release = Rc::new(RefCell::new(None));
        let mut methods = Methods::new();
        methods.insert("hold".into(), held_method(&slot, "released"));
        methods.insert(
            "look".into(),
            sync_method(Access::Any, |_| Ok(json!("looked"))),
        );
        let flag = Rc::clone(&stopping);
        let served = serve(owner_caller(), methods, Some(Rc::new(move || flag.get())));
        let path = served.path.clone();
        let pending =
            tokio::task::spawn_local(
                async move { try_call(&path, json!({"method": "hold"})).await },
            );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        stopping.set(true);
        assert_eq!(
            served.call(json!({"method": "look"})).await,
            json!({"ok": false, "code": "error", "error": "fleet is stopping"})
        );
        release(&slot);
        served.socket.drain().await;
        served.socket.destroy_connections();
        assert_eq!(
            pending.await.expect("join").expect("answer"),
            json!({"ok": true, "result": "released"})
        );
        served.close();
    });
}

#[test]
fn skip_caller_scan_avoids_prepare_without_claim_and_still_verifies_claims() {
    run(async {
        let prepares = Rc::new(Cell::new(0usize));
        let mut methods = Methods::new();
        methods.insert(
            "hello".into(),
            sync_method(Access::Any, |_| Ok(json!("hi"))),
        );
        methods.insert(
            "look".into(),
            sync_method(Access::Any, |_| Ok(json!("looked"))),
        );
        let mut options = SocketServerOptions::new(owner_caller(), Rc::new(|_| {}));
        let count = Rc::clone(&prepares);
        options.prepare_caller = Some(Rc::new(move || {
            count.set(count.get() + 1);
            Box::pin(async { Ok(()) })
        }));
        options.skip_caller_scan.insert("hello".into());
        let socket = create_socket_server(methods, options);
        let dir = temp_dir();
        let path = dir.path().join("s.sock");
        socket.listen(&path).expect("listen");

        let reply = try_call(&path, json!({"method": "hello"}))
            .await
            .expect("hello");
        assert_eq!(reply, json!({"ok": true, "result": "hi"}));
        assert_eq!(prepares.get(), 0);

        let claimed = try_call(&path, json!({"method": "hello", "session": "s1"}))
            .await
            .expect("claimed hello");
        assert_eq!(claimed["ok"], json!(false));
        assert_eq!(prepares.get(), 1);

        let looked = try_call(&path, json!({"method": "look"}))
            .await
            .expect("look");
        assert_eq!(looked, json!({"ok": true, "result": "looked"}));
        assert_eq!(prepares.get(), 2);

        socket.destroy_connections();
        socket.close();
    });
}

#[cfg(target_os = "linux")]
mod marks {
    use super::*;
    use fleet::peer::native::{Environment, EnvironmentTable, LibcNative, PeerAlive};
    use fleet::storage::db::{SessionEnd, SessionOutcome};
    use std::io;

    const PAUSE: &str = "const s = require('node:net').connect(process.argv[1]); s.on('connect', () => s.write('{\"method\":\"pause\"}\\n')); s.on('data', (d) => { process.stdout.write(d); s.end(); });";

    /// Asks to pause from a process this daemon never saw start, through
    /// `wrap` (a shell script that gets the client as `"$@"`), with `mark` in
    /// its environment.
    async fn pause_from(socket: &Path, wrap: &str, mark: Option<(&str, &str)>) -> Value {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", wrap, "sh"])
            .arg(node_path())
            .args(["-e", PAUSE])
            .arg(socket)
            .env_remove("FLEET_SESSION_ID")
            .env_remove("FLEET_JOB_ID")
            .envs(mark);
        let output = tokio::task::spawn_blocking(move || command.output().expect("client"))
            .await
            .expect("join");
        serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)))
    }

    fn open_session(data_dir: &Path, run: i64, id: &str) {
        let storage = open_storage(data_dir.join("fleet.sqlite")).expect("open");
        storage
            .begin_session(id, run, "claude", None, None, None, None)
            .expect("begin");
        storage.close().expect("close");
    }

    async fn paused(daemon: &Daemon) -> Value {
        call(&daemon.socket_path, json!({"method": "status"})).await["result"]["paused"].clone()
    }

    #[test]
    fn refuses_an_untracked_process_whose_ancestry_names_an_open_session() {
        run(async {
            let setup = setup();
            let data_dir = setup.data_dir();
            with_daemon(setup.options(), |daemon| async move {
                open_session(&data_dir, daemon.run.id, "s-open");
                for wrap in [
                    r#"exec "$@""#,
                    r#"out=$(mktemp); (setsid "$@" >"$out" &); while ! [ -s "$out" ]; do sleep 0.02; done; cat "$out"; rm "$out""#,
                    r#"env -u FLEET_SESSION_ID "$@"; true"#,
                ] {
                    let answer =
                        pause_from(&daemon.socket_path, wrap, Some(("FLEET_SESSION_ID", "s-open")))
                            .await;
                    assert_eq!(answer["code"], "forbidden", "{wrap}: {answer}");
                    let error = answer["error"].as_str().expect("error");
                    assert!(
                        error.starts_with("owner action refused: cannot verify the caller (caller environment names open fleet session s-open (FLEET_SESSION_ID of pid "),
                        "{wrap}: {error}"
                    );
                    assert_eq!(paused(&daemon).await, json!(false), "{wrap}");
                }
            })
            .await;
        });
    }

    #[test]
    fn a_stale_mark_leaves_the_owner_the_owner() {
        run(async {
            let setup = setup();
            let data_dir = setup.data_dir();
            with_daemon(setup.options(), |daemon| async move {
                open_session(&data_dir, daemon.run.id, "s-closed");
                let storage = open_storage(data_dir.join("fleet.sqlite")).expect("open");
                storage
                    .end_session(
                        "s-closed",
                        &SessionEnd {
                            outcome: SessionOutcome::Gone,
                            exit_code: None,
                            tokens: None,
                        },
                    )
                    .expect("end");
                storage.close().expect("close");
                for mark in [
                    ("FLEET_SESSION_ID", "s-closed"),
                    ("FLEET_SESSION_ID", "never"),
                    ("FLEET_JOB_ID", "j-gone"),
                ] {
                    let answer = pause_from(&daemon.socket_path, r#"exec "$@""#, Some(mark)).await;
                    assert_eq!(answer["ok"], true, "{mark:?}: {answer}");
                    call(&daemon.socket_path, json!({"method": "resume"})).await;
                }
            })
            .await;
        });
    }

    enum Rig {
        /// The caller dies as its environment is read, before the verdict.
        KillPeer,
        /// Every environment is another user's.
        Denied,
        /// The clock was set back an hour after the daemon read its start.
        ClockSetBack,
    }

    const HOUR_MS: f64 = 3_600_000.0;

    struct Rigged(Rig, LibcNative);

    impl ProcessTable for Rigged {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            let mut info = self.1.process_info(pid)?;
            if matches!(self.0, Rig::ClockSetBack) {
                info.started_at_ms += HOUR_MS;
            }
            Some(info)
        }

        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            self.1.list_pids()
        }
    }

    impl Native for Rigged {
        fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
            self.1.peer_pid(fd)
        }

        fn peer_alive(&self, fd: RawFd) -> Result<Option<PeerAlive>, NativeError> {
            self.1.peer_alive(fd)
        }

        fn environments(&self) -> Option<&dyn EnvironmentTable> {
            Some(self)
        }
    }

    impl EnvironmentTable for Rigged {
        fn environ(&self, pid: i32, info: &ProcessInfo) -> io::Result<Environment> {
            let mut info = *info;
            match self.0 {
                Rig::Denied => return Err(io::ErrorKind::PermissionDenied.into()),
                Rig::ClockSetBack => info.started_at_ms -= HOUR_MS,
                Rig::KillPeer => {}
            }
            let environ = self
                .1
                .environments()
                .expect("on Linux")
                .environ(pid, &info)?;
            if matches!(self.0, Rig::KillPeer) && info.ppid == std::process::id() as i32 {
                let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as RawFd;
                assert!(pidfd >= 0, "pidfd_open: {}", io::Error::last_os_error());
                native::kill(pid, libc::SIGKILL).expect("kill");
                let mut poll = libc::pollfd {
                    fd: pidfd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ended = unsafe { libc::poll(&raw mut poll, 1, 5_000) };
                unsafe { libc::close(pidfd) };
                assert_eq!(ended, 1, "the caller outlived its kill");
            }
            Ok(environ)
        }

        fn is_foreign(&self, pid: i32) -> Option<bool> {
            match self.0 {
                Rig::KillPeer | Rig::ClockSetBack => {
                    self.1.environments().expect("on Linux").is_foreign(pid)
                }
                Rig::Denied => Some(true),
            }
        }
    }

    #[test]
    fn refuses_a_caller_that_left_before_the_verdict() {
        run(async {
            let setup = setup();
            let log: Rc<RefCell<Vec<String>>> = Rc::default();
            let mut options = setup.options();
            options.native = Some(Rc::new(|| {
                Ok(Rc::new(Rigged(Rig::KillPeer, LibcNative)) as _)
            }));
            let lines = Rc::clone(&log);
            options.log = Some(setup.log_sink(move |line| lines.borrow_mut().push(line.into())));
            with_daemon(options, |daemon| async move {
                let mut client = Command::new(node_path())
                    .args(["-e", PAUSE])
                    .arg(&daemon.socket_path)
                    .stdout(Stdio::null())
                    .spawn()
                    .map(TrackedChild)
                    .expect("client");
                wait_for(
                    || {
                        log.borrow()
                            .iter()
                            .any(|line| line.contains("exited before it was verified"))
                    },
                    10_000,
                )
                .await;
                client.0.wait().expect("wait");
                assert_eq!(paused(&daemon).await, json!(false));
            })
            .await;
        });
    }

    #[test]
    fn knows_the_owner_after_the_clock_was_set_back() {
        run(async {
            let setup = setup();
            let mut options = setup.options();
            options.native = Some(Rc::new(|| {
                Ok(Rc::new(Rigged(Rig::ClockSetBack, LibcNative)) as _)
            }));
            with_daemon(options, |daemon| async move {
                let answer = pause_from(&daemon.socket_path, r#"exec "$@""#, None).await;
                assert_eq!(answer["ok"], true, "{answer}");
                assert_eq!(paused(&daemon).await, json!(true));
            })
            .await;
        });
    }

    #[test]
    fn refuses_a_caller_whose_environment_it_cannot_read() {
        run(async {
            let setup = setup();
            let mut options = setup.options();
            options.native = Some(Rc::new(
                || Ok(Rc::new(Rigged(Rig::Denied, LibcNative)) as _),
            ));
            with_daemon(options, |daemon| async move {
                let answer = pause_from(&daemon.socket_path, r#"exec "$@""#, None).await;
                assert_eq!(answer["code"], "forbidden", "{answer}");
                let error = answer["error"].as_str().expect("error");
                assert!(
                    error.contains("call fleet as its own user, without sudo"),
                    "{error}"
                );
                assert_eq!(paused(&daemon).await, json!(false));
            })
            .await;
        });
    }
}
