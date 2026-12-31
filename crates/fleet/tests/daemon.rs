//! Port of `test/daemon.test.ts`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::gh::fake_gh;
use common::support::{Setup, call, raw_exchange, run, sqlite_read, try_call};
use common::{
    Fleet, FleetFixture, agent_file_default, fake_binary, files, project_file_default, temp_dir,
    write_fleet,
};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest, one_line, start_daemon};
use fleet::daemon::panes::PaneRequest;
use fleet::daemon::socket::{
    Access, CallError, CallResult, MAX_LINE_BYTES, Method, Methods, SocketServerOptions,
    create_socket_server,
};
use fleet::peer::caller::Caller;
use fleet::peer::native::{self, Native, NativeError, PeerAlive, ProcessInfo, ProcessTable};
use fleet::storage::db::StorageError;
use platform::{install_fake_harness, read_fake_log};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::rc::Rc;

fn mode(path: &Path) -> u32 {
    fs::metadata(path).expect("stat").permissions().mode() & 0o777
}

fn claude() -> HarnessProfile {
    HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: None,
        context_limit: None,
    }
}

fn method(access: Access, handler: impl Fn() -> CallResult<Value> + 'static) -> Method {
    Method {
        access,
        handler: Rc::new(move |_, _| {
            let result = handler();
            Box::pin(std::future::ready(result))
        }),
    }
}

fn owner_options(on_fatal: Rc<dyn Fn(&StorageError)>) -> SocketServerOptions {
    SocketServerOptions::new(Rc::new(|_| Ok(Caller::Owner)), on_fatal)
}

fn run_count(data_dir: &Path) -> i64 {
    sqlite_read(data_dir, "SELECT count(*) AS n FROM daemon_runs", |row| {
        row.get(0)
    })
}

fn session_count(data_dir: &Path) -> i64 {
    sqlite_read(data_dir, "SELECT count(*) AS count FROM sessions", |row| {
        row.get(0)
    })
}

fn fleet_with(node: &Path, fake: &Path) -> Fleet {
    write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node.display(),
            fake.display(),
            fake.display()
        )),
        agents: files(&[("alpha.md", &agent_file_default("harness:\n  kind: claude"))]),
        ..FleetFixture::default()
    })
}

fn expect_startup_error(
    result: Result<fleet::daemon::daemon::Daemon, fleet::daemon::daemon::StartupError>,
) -> String {
    match result {
        Ok(_) => panic!("startup should fail"),
        Err(error) => error.to_string(),
    }
}

// it: writes each log line on one line, cut past 2000 characters
#[test]
fn writes_each_log_line_on_one_line_cut_past_2000_characters() {
    assert_eq!(one_line("plain"), "plain");
    assert_eq!(one_line("a\nb\r\nc\rd"), "a ⏎ b ⏎ c ⏎ d");
    let long = "é".repeat(2005);
    assert_eq!(
        one_line(&long),
        format!("{}… (5 more chars)", "é".repeat(2000))
    );
    assert_eq!(one_line(&"x".repeat(2000)), "x".repeat(2000));
}

#[test]
fn refuses_startup_when_a_peer_cannot_be_held_to_its_process() {
    run(async {
        for (alive, expected) in [
            (None, "no handle on the peer"),
            (Some(false), "the peer reads as gone"),
        ] {
            let setup = Setup::new();
            let mut options = setup.options();
            options.native = Some(Rc::new(move || Ok(Rc::new(FixedLiveness(alive)) as _)));
            let error = expect_startup_error(start_daemon(options).await);
            assert!(
                error.contains(&format!("peerPid self-check failed: {expected}")),
                "{error}"
            );
            assert!(!setup.socket().exists());
        }
    });
}

struct FixedLiveness(Option<bool>);

impl ProcessTable for FixedLiveness {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        native::process_info(pid)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        native::list_pids()
    }
}

impl Native for FixedLiveness {
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
        native::peer_pid(fd)
    }

    fn peer_alive(&self, _fd: RawFd) -> Result<Option<PeerAlive>, NativeError> {
        let alive = self
            .0
            .ok_or_else(|| NativeError("no handle on the peer".into()))?;
        Ok(Some(Box::new(move || alive)))
    }
}

#[test]
fn hello_reports_the_completed_method_table_and_runtime_configuration() {
    run(async {
        let rig = temp_dir();
        let hc = fake_binary(rig.path(), "hc");
        let app = fake_binary(rig.path(), "herdr-app");
        for configured in [false, true] {
            let mut toml = format!(
                "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nhc = \"{}\"\n",
                hc.display()
            );
            if configured {
                toml.push_str(&format!("herdr-app = \"{}\"\n", app.display()));
            }
            let setup = Setup::with_fleet(write_fleet(FleetFixture {
                toml: Some(toml),
                ..FleetFixture::default()
            }));
            let daemon = start_daemon(setup.options()).await.expect("start");
            let response = call(&daemon.socket_path, json!({"id": 1, "method": "hello"})).await;
            assert_eq!(response["id"], 1);
            assert_eq!(response["ok"], true);
            let result = &response["result"];
            assert_eq!(result["protocol"], 1);
            assert_eq!(result["fleet"], env!("CARGO_PKG_VERSION"));
            assert_eq!(result["schema"], fleet::storage::db::SCHEMA_VERSION);
            assert_eq!(result["runtime"]["name"], "hc");
            assert_eq!(result["runtime"]["capabilities"]["focus"], configured);
            assert_eq!(result["runtime"]["capabilities"]["identity"], "reported");
            assert_eq!(result["methods"]["hello"], "any");
            assert!(result["methods"]["status"].is_string());
            assert_eq!(result["methods"]["fresh"], "owner");
            assert_eq!(result["methods"]["run"], "owner-terminal");
            daemon.stop().await.expect("stop");
        }
    });
}

// it: serves status on a 0600 socket inside a 0700 data directory
#[test]
fn serves_status_on_a_0600_socket_inside_a_0700_data_directory() {
    run(async {
        let setup = Setup::first_start(write_fleet(FleetFixture::default()));
        let daemon = start_daemon(setup.options()).await.expect("start");
        assert_eq!(mode(&setup.data_dir()), 0o700);
        assert_eq!(mode(&daemon.socket_path), 0o600);
        let response = call(&daemon.socket_path, json!({"id": 1, "method": "status"})).await;
        assert_eq!(response["id"], json!(1));
        assert_eq!(response["ok"], json!(true));
        let result = &response["result"];
        assert_eq!(result["pid"], json!(std::process::id()));
        assert_eq!(result["run"]["id"], json!(1));
        assert_eq!(result["run"]["endedAt"], Value::Null);
        assert_eq!(result["previousRun"], Value::Null);
        assert_eq!(result["storage"]["journalMode"], json!("wal"));
        assert_eq!(result["storage"]["synchronous"], json!(2));
        assert_eq!(result["storage"]["foreignKeys"], json!(true));
        assert_eq!(result["paused"], json!(false));
        daemon.stop().await.expect("stop");
        assert!(!daemon.socket_path.exists());
    });
}

#[test]
fn daemon_recovers_interrupted_automations_before_serving_and_acknowledges_by_socket() {
    run(async {
        let setup = Setup::new();
        fs::create_dir_all(setup.data_dir()).unwrap();
        let path = setup.data_dir().join("fleet.sqlite");
        open_storage(&path).unwrap().close().unwrap();
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch("INSERT INTO owner_events(id,kind,subject,body,created_at,acted_at) VALUES ('e1','red','o/r#1','{}','old','old');
            INSERT INTO automation_runs(automation,event,subject,outcome,action,created_at) VALUES ('removed','e1','o/r#1','reserved','start','old');").unwrap();
        drop(raw);
        let daemon = start_daemon(setup.options()).await.expect("restart");
        let list = call(
            &daemon.socket_path,
            json!({"id":1,"method":"automation-list"}),
        )
        .await;
        assert_eq!(
            list["result"]["orphanRuns"][0]["outcome"], "verify-needed",
            "{list}"
        );
        let ack = call(
            &daemon.socket_path,
            json!({"id":2,"method":"automation-acknowledge","params":{"event":"e1"}}),
        )
        .await;
        assert_eq!(ack["result"]["outcome"], "acknowledged", "{ack}");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn an_order_ready_on_its_agents_word_alone_is_taken_back_before_anything_is_told() {
    run(async {
        let setup = Setup::new();
        fs::create_dir_all(setup.data_dir()).unwrap();
        let path = setup.data_dir().join("fleet.sqlite");
        open_storage(&path).unwrap().close().unwrap();
        common::orders::carry(&path, "o1", "t1", "/nowhere", "feat/x");
        let recipe = json!({"schema_version": 1, "tiers": {"standard": {"evidence": [
            {"name": "review.logic", "from": "reviewer"}]}}});
        let seen = json!({"number": 7, "url": "https://github.com/o/r/pull/7", "state": "OPEN",
            "draft": false, "open": 1, "base": "main", "head": "h", "behind": false, "change": "c",
            "raised": null, "checks": [{"name": "test", "app": null, "state": "passed"}]});
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute(
            "UPDATE factory_orders SET phase = 'ready', recipe = ?, seen = ?",
            [recipe.to_string(), seen.to_string()],
        )
        .unwrap();
        let blocks =
            json!({"axis": "logic", "status": "complete", "change": "c", "verdict": "BLOCK"});
        let answers = json!({"change": "c", "findings": "fixed"});
        let round = [("review_end", &blocks), ("submit", &answers)];
        for (seq, (kind, body)) in round.iter().chain(&round).enumerate() {
            raw.execute(
                "INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at)
                    VALUES ('o1', ?, ?, 'daemon', ?, '2026-12-01T00:00:00.000Z')",
                rusqlite::params![format!("o1:{}", seq + 100), kind, body.to_string()],
            )
            .unwrap();
        }
        drop(raw);
        let daemon = start_daemon(setup.options()).await.expect("start");
        let phase: String = sqlite_read(
            &setup.data_dir(),
            "SELECT phase FROM factory_orders",
            |row| row.get(0),
        );
        assert_eq!(phase, "reviewing");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn stop_traces_its_total_and_records_a_clean_run() {
    run(async {
        let setup = Setup::new();
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&lines);
        let mut options = setup.options();
        options.stop_deadline_ms = Some(30_000);
        options.log = Some(Rc::new(move |line| {
            sink.borrow_mut().push(line.to_string())
        }));
        let daemon = start_daemon(options).await.expect("start");
        daemon.stop().await.expect("stop");
        let lines = lines.borrow();
        let done = lines
            .iter()
            .filter(|line| line.starts_with("stop: done in "))
            .count();
        assert_eq!(done, 1, "{lines:?}");
        assert!(
            !lines.iter().any(|line| line.contains("abandoned")),
            "{lines:?}"
        );
        let reason: String =
            sqlite_read(&setup.data_dir(), "SELECT reason FROM daemon_runs", |row| {
                row.get(0)
            });
        assert_eq!(reason, "clean");
    });
}

#[test]
fn a_failed_prune_is_logged_and_the_next_period_prunes() {
    run(async {
        let setup = Setup::new();
        fs::create_dir_all(setup.data_dir()).unwrap();
        let path = setup.data_dir().join("fleet.sqlite");
        open_storage(&path).unwrap().close().unwrap();
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(
            "INSERT INTO journal(at,kind,subject,text) VALUES ('2000-01-01T00:00:00.000Z','k','s','t');
             CREATE TRIGGER block_prune BEFORE DELETE ON journal BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
        )
        .unwrap();
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&lines);
        let mut options = setup.options();
        options.prune_ms = Some(100);
        options.log = Some(Rc::new(move |line| {
            sink.borrow_mut().push(line.to_string())
        }));
        let daemon = start_daemon(options).await.expect("start");
        let failed = || {
            lines
                .borrow()
                .iter()
                .any(|line| line.starts_with("storage: prune failed, retry next period: "))
        };
        platform::wait_for(failed, 10_000).await;
        raw.execute_batch("DROP TRIGGER block_prune").unwrap();
        let pruned = || {
            let left: i64 = raw
                .query_row("SELECT count(*) FROM journal WHERE kind = 'k'", [], |row| {
                    row.get(0)
                })
                .unwrap();
            left == 0
        };
        platform::wait_for(pruned, 10_000).await;
        daemon.stop().await.expect("stop");
    });
}

// it: abandons a stop step that never finishes at the deadline, names it, and records a clean run
#[test]
fn stop_abandons_a_stuck_step_by_name_and_still_records_a_clean_run() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&lines);
        let mut options = setup.options();
        // The stop deadline is far shorter than the run's kill grace below.
        options.stop_deadline_ms = Some(300);
        options.log = Some(Rc::new(move |line| {
            sink.borrow_mut().push(line.to_string())
        }));
        let daemon = start_daemon(options).await.expect("start");
        let cwd = temp_dir();
        let log = cwd.path().join("fake-harness.log");
        // A harness that traps SIGTERM outlives the abort until the kill grace.
        let mut request = hang_request(cwd.path(), 60_000);
        request.prompt = "trap-ready go".into();
        let one_shot = daemon.run_one_shot(request);
        let stop = async {
            let ready = || {
                read_fake_log(&log)
                    .iter()
                    .any(|entry| entry["ready"] == true)
            };
            platform::wait_for(ready, 10_000).await;
            let began = std::time::Instant::now();
            daemon.stop().await.expect("stop");
            began.elapsed()
        };
        let (_, took) = tokio::join!(one_shot, stop);
        assert!(took < std::time::Duration::from_millis(1_500), "{took:?}");
        let lines = lines.borrow();
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("stop: step running runs still running")),
            "{lines:?}"
        );
        let done = |line: &String| line.starts_with("stop: done in ");
        assert!(
            lines
                .iter()
                .any(|line| done(line) && line.ends_with(", abandoned running runs")),
            "{lines:?}"
        );
        let reason: String =
            sqlite_read(&setup.data_dir(), "SELECT reason FROM daemon_runs", |row| {
                row.get(0)
            });
        assert_eq!(reason, "clean");
    });
}

// it: refuses fleet review without Slack, which alone settles a review
#[test]
fn refuses_fleet_review_without_slack() {
    run(async {
        let review =
            json!({"method": "review", "params": {"url": "https://github.com/o/r/pull/7"}});
        let refusal = |setup: Setup| {
            let review = review.clone();
            async move {
                let daemon = start_daemon(setup.options()).await.expect("start");
                let response = call(&daemon.socket_path, review).await;
                daemon.stop().await.expect("stop");
                assert_eq!(response["ok"], json!(false), "{response}");
                response["error"].as_str().unwrap_or_default().to_string()
            }
        };
        let without_gh = refusal(Setup::new()).await;
        assert!(without_gh.contains("gh is not set up"), "{without_gh}");

        let gh = fake_gh();
        let pr = json!({"state": "OPEN", "author": {"login": "carol"}, "headRefName": "feat/x",
            "headRefOid": "a".repeat(40), "url": "https://github.com/o/r/pull/7"});
        gh.set(&json!({"routes": [
            {"argv": ["pr", "view", "7", "--repo", "o/r"], "stdout": pr.to_string()},
            {"argv": ["api", "user"], "stdout": "me\n"},
            {"argv": ["api", "repos/o/r/pulls/7/reviews?per_page=100"], "stdout": "[[]]"},
        ]}));
        let bins = temp_dir();
        let toml = format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\ngh = \"{}\"\n",
            fake_binary(bins.path(), "node").display(),
            fake_binary(bins.path(), "herdr").display(),
            fake_binary(bins.path(), "claude").display(),
            gh.binary.display()
        );
        let with_gh = refusal(Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(toml),
            ..FleetFixture::default()
        })))
        .await;
        assert!(with_gh.contains("needs [slack]"), "{with_gh}");
    });
}

// it: refuses fleet react without Slack, and a text that is no Slack message link
#[test]
fn refuses_fleet_react_without_slack_or_link() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start");
        for (url, add, expected) in [
            (
                "https://acme.slack.com/archives/C01/p1796749589800259",
                json!(["white_check_mark"]),
                "needs [slack]",
            ),
            ("C01:1796749589.800259", json!(["eyes"]), "needs [slack]"),
            (
                "https://github.com/o/r/pull/7",
                json!(["x"]),
                "Slack message link",
            ),
            (
                "https://acme.slack.com/archives/C01/p1796749589800259",
                json!(["not ok"]),
                "not an emoji name",
            ),
            (
                "https://acme.slack.com/archives/C01/p1796749589800259",
                json!([]),
                "at least one add or remove",
            ),
        ] {
            let response = call(
                &daemon.socket_path,
                json!({"method": "react", "params": {"url": url, "add": add}}),
            )
            .await;
            assert_eq!(response["ok"], json!(false), "{response}");
            assert!(
                response["error"]
                    .as_str()
                    .is_some_and(|text| text.contains(expected)),
                "{expected}: {response}"
            );
        }
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn say_enforces_pause_and_validation_over_the_socket() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start");

        // Refused while paused.
        let paused = call(&daemon.socket_path, json!({"method": "pause"})).await;
        assert_eq!(paused["ok"], json!(true), "{paused}");
        let while_paused = call(
            &daemon.socket_path,
            json!({"method": "say", "params": {"target": "C0123ABCD", "text": "hello"}}),
        )
        .await;
        assert_eq!(while_paused["ok"], json!(false), "{while_paused}");
        assert!(
            while_paused["error"]
                .as_str()
                .is_some_and(|text| text.contains("fleet is paused")),
            "{while_paused}"
        );

        let resumed = call(&daemon.socket_path, json!({"method": "resume"})).await;
        assert_eq!(resumed["ok"], json!(true), "{resumed}");

        for (params, expected) in [
            (
                json!({"target": "C0123ABCD", "text": "hello"}),
                "needs [slack]",
            ),
            (
                json!({"target": "C0123ABCD:1796749589.800259", "text": "hello", "key": "k-1"}),
                "needs [slack]",
            ),
            (json!({"target": "#tech-pr", "text": "hello"}), "permalink"),
            (
                json!({"target": "C0123ABCD", "text": "   \n"}),
                "must not be empty",
            ),
            (
                json!({"target": "C0123ABCD", "text": "hello", "key": "bad key"}),
                "key must be",
            ),
            (
                json!({"target": "C0123ABCD", "text": "hello", "extra": 1}),
                "does not take extra",
            ),
        ] {
            let response = call(
                &daemon.socket_path,
                json!({"method": "say", "params": params}),
            )
            .await;
            assert_eq!(response["ok"], json!(false), "{response}");
            assert!(
                response["error"]
                    .as_str()
                    .is_some_and(|text| text.contains(expected)),
                "{expected}: {response}"
            );
        }
        daemon.stop().await.expect("stop");
    });
}

// it: tightens a pre-existing lax data directory to 0700
#[test]
fn tightens_a_pre_existing_lax_data_directory_to_0700() {
    run(async {
        let data = temp_dir();
        fs::set_permissions(data.path(), fs::Permissions::from_mode(0o755)).expect("chmod");
        let setup = Setup::new();
        let mut options = setup.options();
        options.data_dir = data.path().to_path_buf();
        let daemon = start_daemon(options).await.expect("start");
        daemon.stop().await.expect("stop");
        assert_eq!(mode(data.path()), 0o700);
    });
}

// it: answers unknown methods, non-objects and malformed JSON, then keeps serving
#[test]
fn answers_unknown_methods_non_objects_and_malformed_json_then_keeps_serving() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start");
        assert_eq!(
            call(&daemon.socket_path, json!({"method": "explode"})).await,
            json!({"ok": false, "code": "unknown_method", "error": "unknown method: explode"})
        );
        let to_string = call(&daemon.socket_path, json!({"method": "toString"})).await;
        assert_eq!(to_string["ok"], json!(false));
        let raw = raw_exchange(
            &daemon.socket_path,
            "{nope\n42\n{\"method\":\"status\"}\n".to_string(),
        )
        .await;
        let lines: Vec<Value> = raw
            .trim()
            .split('\n')
            .map(|line| serde_json::from_str(line).expect("json line"))
            .collect();
        assert_eq!(
            lines[0],
            json!({"ok": false, "code": "bad_request", "error": "malformed JSON"})
        );
        assert_eq!(
            lines[1],
            json!({"ok": false, "code": "bad_request", "error": "request must be a JSON object"})
        );
        assert_eq!(lines[2]["ok"], json!(true));
        let status = call(&daemon.socket_path, json!({"method": "status"})).await;
        assert_eq!(status["ok"], json!(true));
        daemon.stop().await.expect("stop");
    });
}

// it: closes a connection whose line exceeds 1 MiB and tolerates empty connections
#[test]
fn closes_a_connection_whose_line_exceeds_1_mib_and_tolerates_empty_connections() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let raw = raw_exchange(&daemon.socket_path, "x".repeat(MAX_LINE_BYTES + 10)).await;
        let answer: Value = serde_json::from_str(raw.trim()).expect("json");
        assert_eq!(
            answer,
            json!({"ok": false, "code": "bad_request", "error": "request line too long"})
        );
        let socket = daemon.socket_path.clone();
        tokio::task::spawn_blocking(move || {
            let stream = UnixStream::connect(socket).expect("connect");
            drop(stream);
        })
        .await
        .expect("join");
        let status = call(&daemon.socket_path, json!({"method": "status"})).await;
        assert_eq!(status["ok"], json!(true));
        daemon.stop().await.expect("stop");
    });
}

// it: refuses an invalid configuration before touching the data directory
#[test]
fn refuses_an_invalid_configuration_before_touching_the_data_directory() {
    run(async {
        let setup = Setup::first_start(write_fleet(FleetFixture {
            agents: files(&[("a.md", &agent_file_default("harness:\n  kind: emacs"))]),
            ..FleetFixture::default()
        }));
        let message = expect_startup_error(start_daemon(setup.options()).await);
        assert!(message.contains("agents/a.md: harness.kind"), "{message}");
        assert!(!setup.data_dir().exists());
    });
}

// it: refuses a failed startup check before touching the data directory
#[test]
fn refuses_a_failed_startup_check_before_touching_the_data_directory() {
    run(async {
        let setup = Setup::first_start(write_fleet(FleetFixture {
            agents: files(&[(
                "a.md",
                &agent_file_default("harness:\n  kind: claude\ncanAsk: [a]"),
            )]),
            ..FleetFixture::default()
        }));
        let message = expect_startup_error(start_daemon(setup.options()).await);
        assert!(message.contains("cycle: a → a"), "{message}");
        assert!(!setup.data_dir().exists());
    });
}

// it: refuses a socket path longer than 103 bytes
#[test]
fn refuses_a_socket_path_longer_than_103_bytes() {
    run(async {
        let root = temp_dir();
        let setup = Setup::new();
        let mut options = setup.options();
        options.data_dir = root.path().join("d".repeat(100));
        let message = expect_startup_error(start_daemon(options).await);
        assert!(message.contains("longer than 103 bytes"), "{message}");
    });
}

// it: refuses to start next to a running daemon and leaves it untouched
#[test]
fn refuses_to_start_next_to_a_running_daemon_and_leaves_it_untouched() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let message = expect_startup_error(start_daemon(setup.options()).await);
        assert!(message.contains("already serving"), "{message}");
        let status = call(&daemon.socket_path, json!({"method": "status"})).await;
        assert_eq!(status["ok"], json!(true));
        assert_eq!(status["result"]["run"]["id"], json!(1));
        assert_eq!(run_count(&setup.data_dir()), 1);
        daemon.stop().await.expect("stop");
    });
}

// it: replaces a stale socket file
#[test]
fn replaces_a_stale_socket_file() {
    run(async {
        let setup = Setup::new();
        let first = start_daemon(setup.options()).await.expect("start");
        first.stop().await.expect("stop");
        fs::write(&first.socket_path, "").expect("stale socket");
        let second = start_daemon(setup.options()).await.expect("restart");
        let status = call(&second.socket_path, json!({"method": "status"})).await;
        assert_eq!(status["result"]["run"]["id"], json!(2));
        let previous = &status["result"]["previousRun"];
        assert_eq!(previous["id"], json!(1));
        assert_eq!(previous["clean"], json!(true));
        assert_eq!(previous["reason"], json!("clean"));
        second.stop().await.expect("stop");
    });
}

// it: leaves a socket it cannot probe untouched (EACCES)
#[test]
fn leaves_a_socket_it_cannot_probe_untouched_eacces() {
    run(async {
        let setup = Setup::new();
        let socket = setup.socket();
        start_daemon(setup.options())
            .await
            .expect("start")
            .stop()
            .await
            .expect("stop");
        let blocker = UnixListener::bind(&socket).expect("bind blocker");
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o000)).expect("chmod");
        let message = expect_startup_error(start_daemon(setup.options()).await);
        assert!(
            message.contains("EACCES") && message.contains("left untouched"),
            "{message}"
        );
        assert!(socket.exists());
        drop(blocker);
    });
}

// it: records a startup failure when listen loses a race past the probe
#[test]
fn records_a_startup_failure_when_listen_loses_a_race_past_the_probe() {
    run(async {
        let setup = Setup::new();
        let socket = setup.socket();
        let rival: Rc<RefCell<Option<UnixListener>>> = Rc::new(RefCell::new(None));
        let mut options = setup.options();
        let held = Rc::clone(&rival);
        let path = socket.clone();
        options.log = Some(Rc::new(move |line: &str| {
            if line.starts_with("run ") {
                *held.borrow_mut() = Some(UnixListener::bind(&path).expect("rival listen"));
            }
        }));
        let message = expect_startup_error(start_daemon(options).await);
        assert!(
            message.contains("cannot serve ") && message.contains("EADDRINUSE"),
            "{message}"
        );
        assert!(socket.exists());
        let (clean, reason): (i64, String) = sqlite_read(
            &setup.data_dir(),
            "SELECT clean, reason FROM daemon_runs",
            |row| Ok((row.get(0)?, row.get(1)?)),
        );
        assert_eq!((clean, reason.as_str()), (0, "startup-failed"));
        let ended: Option<String> = sqlite_read(
            &setup.data_dir(),
            "SELECT ended_at FROM daemon_runs",
            |row| row.get(0),
        );
        assert!(ended.is_some());
        drop(rival);
    });
}

// it: hands a storage error raised while serving to onFatal
#[test]
fn hands_a_storage_error_raised_while_serving_to_on_fatal() {
    run(async {
        let root = temp_dir();
        let storage = Rc::new(open_storage(root.path().join("fleet.sqlite")).expect("open"));
        let (record, _) = storage.begin_run(1).expect("begin run");
        storage.close().expect("close");
        let fatal: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&fatal);
        let mut methods: Methods = Methods::new();
        let reading = Rc::clone(&storage);
        methods.insert(
            "status".into(),
            method(Access::Any, move || {
                Ok(serde_json::to_value(reading.run(record.id)?).expect("value"))
            }),
        );
        let server = create_socket_server(
            methods,
            owner_options(Rc::new(move |error| {
                sink.borrow_mut().push(error.message().to_string())
            })),
        );
        let socket = temp_dir();
        let path = socket.path().join("s.sock");
        server.listen(&path).expect("listen");
        let response = call(&path, json!({"method": "status"})).await;
        assert_eq!(response["ok"], json!(false));
        assert_eq!(fatal.borrow().len(), 1);
        server.close();
    });
}

// New for the Rust build: the limit counts the line as the TS decodes it, each
// invalid UTF-8 byte a 3-byte U+FFFD.
#[test]
fn measures_a_line_after_utf8_decoding_like_the_ts_socket() {
    run(async {
        let mut methods = Methods::new();
        methods.insert("status".into(), method(Access::Any, || Ok(json!("up"))));
        let mut options = owner_options(Rc::new(|_| {}));
        options.max_line_bytes = 30;
        let server = create_socket_server(methods, options);
        let socket = temp_dir();
        let path = socket.path().join("s.sock");
        server.listen(&path).expect("listen");
        let mut line = b"{\"method\":\"status\",\"x\":\"".to_vec();
        line.extend_from_slice(&[0xff, 0xff, 0xff]);
        line.extend_from_slice(b"\"}\n");
        assert_eq!(line.len(), 30);
        let raw = tokio::task::spawn_blocking(move || {
            use std::io::{Read, Write};
            let mut stream = UnixStream::connect(path).expect("connect");
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .expect("timeout");
            stream.write_all(&line).expect("write");
            let mut answer = String::new();
            stream.read_to_string(&mut answer).expect("read");
            answer
        })
        .await
        .expect("join");
        assert_eq!(
            raw.trim(),
            json!({"ok": false, "code": "bad_request", "error": "request line too long"})
                .to_string()
        );
        server.close();
    });
}

// it: rejects an overlong line even when its newline arrives in the same chunk
#[test]
fn rejects_an_overlong_line_even_when_its_newline_arrives_in_the_same_chunk() {
    run(async {
        let mut methods = Methods::new();
        methods.insert("status".into(), method(Access::Any, || Ok(json!("up"))));
        let mut options = owner_options(Rc::new(|_| {}));
        options.max_line_bytes = 16;
        let server = create_socket_server(methods, options);
        let socket = temp_dir();
        let path = socket.path().join("s.sock");
        server.listen(&path).expect("listen");
        let raw = raw_exchange(
            &path,
            "{\"method\":\"status\",\"x\":1}\n{\"method\":\"status\"}\n".to_string(),
        )
        .await;
        let lines: Vec<&str> = raw.trim().split('\n').collect();
        assert_eq!(
            lines,
            vec![
                json!({"ok": false, "code": "bad_request", "error": "request line too long"})
                    .to_string()
            ]
        );
        server.close();
    });
}

// it: does not treat an ordinary handler error as fatal
#[test]
fn does_not_treat_an_ordinary_handler_error_as_fatal() {
    run(async {
        let fatal: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&fatal);
        let mut methods = Methods::new();
        methods.insert(
            "boom".into(),
            method(Access::Any, || Err(CallError::other("bad params"))),
        );
        let server = create_socket_server(
            methods,
            owner_options(Rc::new(move |error| {
                sink.borrow_mut().push(error.message().to_string())
            })),
        );
        let socket = temp_dir();
        let path = socket.path().join("s.sock");
        server.listen(&path).expect("listen");
        let response = try_call(&path, json!({"method": "boom"}))
            .await
            .expect("answer");
        assert_eq!(
            response,
            json!({"ok": false, "code": "error", "error": "bad params"})
        );
        assert!(fatal.borrow().is_empty());
        server.close();
    });
}

// it: answers a client that half-closed after its request
#[test]
fn answers_a_client_that_half_closed_after_its_request() {
    run(async {
        let mut methods = Methods::new();
        methods.insert(
            "slow".into(),
            Method {
                access: Access::Any,
                handler: Rc::new(|_, _| {
                    Box::pin(async {
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        Ok(json!("late"))
                    })
                }),
            },
        );
        let server = create_socket_server(methods, owner_options(Rc::new(|_| {})));
        let socket = temp_dir();
        let path = socket.path().join("s.sock");
        server.listen(&path).expect("listen");
        let reply = tokio::task::spawn_blocking(move || {
            use std::io::{Read, Write};
            let mut stream = UnixStream::connect(path).expect("connect");
            stream.write_all(b"{\"method\":\"slow\"}\n").expect("write");
            stream
                .shutdown(std::net::Shutdown::Write)
                .expect("half-close");
            let mut reply = String::new();
            stream.read_to_string(&mut reply).expect("read");
            reply
        })
        .await
        .expect("join");
        assert_eq!(reply, "{\"ok\":true,\"result\":\"late\"}\n");
        server.close();
    });
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

// it: writes an executable wrapper with quoted paths, replacing it atomically at each start
#[test]
fn writes_an_executable_wrapper_with_quoted_paths_replacing_it_atomically_at_each_start() {
    run(async {
        let bin_root = temp_dir();
        let bin_dir = bin_root.path().join("bi'n");
        fs::create_dir(&bin_dir).expect("mkdir");
        let node = fake_binary(&bin_dir, "no'de");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let data_root = temp_dir();
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        let data_dir = data_root.path().join("da'ta");
        let cli = bin_dir.join("cl'i");
        fs::copy(env!("CARGO_BIN_EXE_fleet"), &cli).expect("copy fleet");
        let mut options = setup.options();
        options.data_dir = data_dir.clone();
        options.cli = Some(cli.clone());
        let wrapper = data_dir.join("bin").join("fleet");
        let first = start_daemon(options).await.expect("start");
        first.stop().await.expect("stop");
        fs::write(&wrapper, "stale").expect("stale wrapper");
        let mut options = setup.options();
        options.data_dir = data_dir.clone();
        options.cli = Some(cli.clone());
        let daemon = start_daemon(options).await.expect("restart");
        assert_eq!(
            fs::read_to_string(&wrapper).expect("wrapper"),
            format!("#!/bin/sh\nexec {} \"$@\"\n", quote(&cli.to_string_lossy()))
        );
        assert_eq!(mode(&wrapper), 0o755);
        assert_eq!(mode(&data_dir.join("bin")), 0o700);
        let mut names: Vec<String> = fs::read_dir(data_dir.join("bin"))
            .expect("readdir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["fleet".to_string(), "fleet-guard.ts".to_string()]
        );
        let env = vec![(
            "FLEET_SOCKET".to_string(),
            daemon.socket_path.to_string_lossy().into_owned(),
        )];
        let wrapper_for_thread = wrapper.clone();
        let ran = tokio::task::spawn_blocking(move || {
            common::support::capture(&wrapper_for_thread, &["status"], &env)
        })
        .await
        .expect("join");
        assert_eq!(ran.status, Some(0), "{}", ran.stderr);
        let parsed: Value = serde_json::from_str(&ran.stdout).expect("json");
        assert_eq!(parsed["pid"], json!(std::process::id()));
        daemon.stop().await.expect("stop");
    });
}

// it: removes stray wrapper temps of exited daemons only
#[test]
fn removes_stray_wrapper_temps_of_exited_daemons_only() {
    run(async {
        let data_root = temp_dir();
        let data_dir = data_root.path().join("data");
        let bin = data_dir.join("bin");
        fs::create_dir_all(&bin).expect("mkdir");
        let mut exited = std::process::Command::new("true")
            .spawn()
            .expect("spawn true");
        let exited_pid = exited.id();
        exited.wait().expect("wait true");
        let parent = std::os::unix::process::parent_id();
        let kept = vec![
            format!(".fleet.{parent}.tmp"),
            ".fleet.tmp".to_string(),
            ".fleet.abc.tmp".to_string(),
            format!(".fleet.{exited_pid}.tmp.old"),
            format!("fleet.{exited_pid}.tmp"),
            format!(".fleet-guard.ts.{parent}.tmp"),
            format!(".fleet-guard.{exited_pid}.tmp"),
        ];
        let removed = [
            format!(".fleet.{exited_pid}.tmp"),
            ".fleet.0.tmp".to_string(),
            ".fleet.2147483648.tmp".to_string(),
            ".fleet.4294967296.tmp".to_string(),
            ".fleet.4294967297.tmp".to_string(),
            format!(".fleet.{}.tmp", "9".repeat(20)),
            format!(".fleet-guard.ts.{exited_pid}.tmp"),
        ];
        for name in removed.iter().chain(kept.iter()) {
            fs::write(bin.join(name), "stray").expect("stray");
        }
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        let mut options = setup.options();
        options.data_dir = data_dir.clone();
        let daemon = start_daemon(options).await.expect("start");
        let mut names: Vec<String> = fs::read_dir(&bin)
            .expect("readdir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        let mut expected = kept.clone();
        expected.push("fleet".to_string());
        expected.push("fleet-guard.ts".to_string());
        expected.sort();
        assert_eq!(names, expected);
        daemon.stop().await.expect("stop");
    });
}

// it: refuses to start when binaries.herdr is not an executable file
#[test]
fn refuses_to_start_when_binaries_herdr_is_not_an_executable_file() {
    run(async {
        let dir = temp_dir();
        let plain = dir.path().join("herdr");
        fs::write(&plain, "").expect("write");
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).expect("chmod");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        for herdr in [plain.clone(), dir.path().to_path_buf()] {
            let fleet = write_fleet(FleetFixture {
                toml: Some(format!(
                    "timezone = \"Europe/Paris\"\n[binaries]\nherdr = \"{}\"\nclaude = \"{}\"\n",
                    herdr.display(),
                    fake.display()
                )),
                agents: files(&[("alpha.md", &agent_file_default("harness:\n  kind: claude"))]),
                ..FleetFixture::default()
            });
            let setup = Setup::with_fleet(fleet);
            let message = expect_startup_error(start_daemon(setup.options()).await);
            assert!(
                message.contains(&format!(
                    "fleet.toml: binaries.herdr: {} is not an executable file",
                    herdr.display()
                )),
                "{message}"
            );
        }
    });
}

// it: refuses an unknown agent before any session row or process
#[test]
fn refuses_an_unknown_agent_before_any_session_row_or_process() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        let daemon = start_daemon(setup.options()).await.expect("start");
        let cwd = temp_dir();
        let one_shot = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: claude(),
                prompt: "reply hi".into(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 10_000,
                agent: Some("nobody".into()),
                chain: None,
                stack: None,
            })
            .await;
        match one_shot {
            Err(CallError::Range(message)) => assert_eq!(message, "unknown agent nobody"),
            other => panic!("unexpected {other:?}"),
        }
        let pane = daemon
            .start_pane_session(PaneRequest {
                label: Default::default(),
                name: "fleet-a".into(),
                harness: claude(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: None,
                agent: Some("nobody".into()),
                thread: None,
            })
            .await;
        match pane {
            Err(CallError::Range(message)) => assert_eq!(message, "unknown agent nobody"),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(session_count(&setup.data_dir()), 0);
        daemon.stop().await.expect("stop");
    });
}

// it: chief one-shots keep their configured profile without pane defaults
#[test]
fn chief_one_shots_keep_the_configured_profile_without_pane_defaults() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        fs::write(
            setup.config_dir().join("agents/chief-of-staff.md"),
            agent_file_default("harness:\n  kind: claude"),
        )
        .expect("chief");
        let daemon = start_daemon(setup.options()).await.expect("start");
        let cwd = temp_dir();
        let result = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: claude(),
                prompt: "reply hi".into(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 10_000,
                agent: Some("chief-of-staff".into()),
                chain: None,
                stack: None,
            })
            .await
            .expect("chief one-shot");
        assert!(matches!(result, DaemonOneShotResult::Done { .. }));
        let log = read_fake_log(&cwd.path().join("fake-harness.log"));
        let argv = log[0]["argv"].as_array().expect("argv");
        for arg in argv.iter().filter_map(Value::as_str) {
            assert!(!arg.starts_with("--tools=Bash,Read,Write,"), "{argv:?}");
            assert!(!arg.contains("skillListingBudgetFraction"), "{argv:?}");
            assert!(!arg.contains(".fleet-resume.md"), "{argv:?}");
        }
        daemon.stop().await.expect("stop");
    });
}

// it: puts only the wrapper directory on PATH when the daemon has none
#[test]
fn puts_only_the_wrapper_directory_on_path_when_the_daemon_has_none() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        let mut options = setup.options();
        options.environment = Some(Vec::new());
        let daemon = start_daemon(options).await.expect("start");
        let cwd = temp_dir();
        let result = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: claude(),
                prompt: "reply hi".into(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 10_000,
                agent: Some("alpha".into()),
                chain: None,
                stack: None,
            })
            .await
            .expect("run");
        match result {
            DaemonOneShotResult::Done { result, .. } => {
                assert_eq!(format!("{:?}", result.outcome), "Ok");
            }
            other => panic!("unexpected {other:?}"),
        }
        let log = read_fake_log(&cwd.path().join("fake-harness.log"));
        assert_eq!(
            log[0]["env"]["PATH"],
            json!(setup.data_dir().join("bin").to_string_lossy())
        );
        daemon.stop().await.expect("stop");
    });
}

// it: every Pi one-shot loads fleet-guard, and an agent's allow list reaches it as --fleet-allow, even when the request names no agent
#[test]
fn a_pi_one_shot_loads_the_guard_with_the_agent_allow_list() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake_dir = temp_dir();
        let fake = install_fake_harness(fake_dir.path());
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\npi = \"{}\"\n",
                node.display(),
                fake.display(),
                fake.display(),
                fake.display()
            )),
            agents: files(&[(
                "scout.md",
                &agent_file_default("harness: { kind: pi }\nallow: [\"Bash(fleet status:*)\"]"),
            )]),
            ..FleetFixture::default()
        });
        let config = fleet::config::load::load_config_dir(&fleet.config_dir()).expect("config");
        let harness = config.agents[0].harness.clone();
        let setup = Setup::with_fleet(fleet);
        let daemon = start_daemon(setup.options()).await.expect("start");
        let guard = setup
            .data_dir()
            .join("bin/fleet-guard.ts")
            .to_string_lossy()
            .into_owned();
        for agent in [Some("scout".to_string()), None] {
            let cwd = temp_dir();
            let result = daemon
                .run_one_shot(OneShotRequest {
                    label: Default::default(),
                    ask: None,
                    harness: harness.clone(),
                    prompt: "reply hi".into(),
                    cwd: cwd.path().to_string_lossy().into_owned(),
                    timeout_ms: 10_000,
                    agent: agent.clone(),
                    chain: None,
                    stack: None,
                })
                .await
                .expect("run");
            assert!(
                matches!(result, DaemonOneShotResult::Done { .. }),
                "{result:?}"
            );
            let log = read_fake_log(&cwd.path().join("fake-harness.log"));
            let argv: Vec<String> = serde_json::from_value(log[0]["argv"].clone()).expect("argv");
            let at = argv.iter().position(|arg| arg == "-e").expect("-e");
            assert_eq!(argv[at + 1], guard, "{agent:?}: {argv:?}");
            let flag = argv
                .iter()
                .position(|arg| arg == "--fleet-allow")
                .expect("flag");
            assert_eq!(
                argv[flag + 1],
                "[\"Bash(fleet status:*)\"]",
                "{agent:?}: {argv:?}"
            );
        }
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn domain_asks_use_the_daemons_configured_git_through_the_socket() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake = install_fake_harness(bins.path());
        let git = fake_binary(bins.path(), "configured-git");
        let log = bins.path().join("git.calls");
        fs::write(
            &git,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec /usr/bin/git \"$@\"\n",
                log.display()
            ),
        )
        .expect("git wrapper");
        let setup = Setup::with_fleet(fleet_with(&node, &fake));
        let config_path = setup.config_dir().join("fleet.toml");
        let config = fs::read_to_string(&config_path).expect("config");
        fs::write(
            config_path,
            config.replace(
                "[binaries]",
                &format!("[binaries]\ngit = \"{}\"", git.display()),
            ),
        )
        .expect("configured git");
        fs::write(setup.config_dir().join("agents/alpha.md"), agent_file_default(
            "harness:\n  kind: claude\nallow: [\"Bash(fleet ask:*)\"]\nspecialist:\n  repos: [acme/app]\n  routing: App work",
        )).expect("specialist config");
        let repo = temp_dir();
        for args in [
            vec!["init", "--quiet"],
            vec![
                "config",
                "remote.origin.url",
                "https://github.com/acme/app.git",
            ],
        ] {
            assert!(
                std::process::Command::new("/usr/bin/git")
                    .arg("-C")
                    .arg(repo.path())
                    .args(args)
                    .status()
                    .expect("git setup")
                    .success()
            );
        }
        let mut options = setup.options();
        options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
        let daemon = start_daemon(options).await.expect("daemon");
        let storage = open_storage(setup.data_dir().join("fleet.sqlite")).expect("storage");
        storage
            .record_thread(&fleet::storage::db::NewThread {
                id: "legacy-worker".into(),
                project: "legacy-project".into(),
                slug: "legacy-worker".into(),
                repo: Some(repo.path().to_string_lossy().into_owned()),
                dir: repo.path().to_string_lossy().into_owned(),
                task: "Do it".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("legacy worker");
        storage
            .set_thread_state(
                "legacy-worker",
                fleet::storage::db::ThreadState::Working,
                &fleet::storage::db::ThreadFields::default(),
            )
            .expect("working");
        let result = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: claude(),
                prompt: format!(
                    "run {}",
                    json!([[
                        "fleet",
                        "ask",
                        "thread",
                        "legacy-worker",
                        "--request",
                        "What remains?"
                    ]])
                ),
                cwd: repo.path().to_string_lossy().into_owned(),
                timeout_ms: 10_000,
                agent: Some("alpha".into()),
                chain: None,
                stack: None,
            })
            .await
            .expect("run fake specialist");
        daemon.stop().await.expect("stop");
        let DaemonOneShotResult::Done { result, .. } = result else {
            panic!("not completed")
        };
        let calls: Value =
            serde_json::from_str(result.text.as_deref().expect("fake result")).expect("JSON");
        assert_eq!(calls[0]["status"], 0, "{calls}");
        let asks = storage.asks_from("alpha", 10).expect("asks");
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].to, "thread:legacy-worker");
        let git_calls = fs::read_to_string(log).expect("configured git invoked");
        assert!(git_calls.contains("rev-parse --show-prefix"), "{git_calls}");
        assert!(
            git_calls.contains("config --show-scope --get remote.origin.url"),
            "{git_calls}"
        );
    });
}

#[test]
fn queues_a_start_through_the_socket_and_shows_the_queue_to_a_trusted_reader_only() {
    run(async {
        let bins = temp_dir();
        let node = fake_binary(bins.path(), "node");
        let fake = install_fake_harness(bins.path());
        let project = temp_dir();
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                node.display(),
                fake.display(),
                fake.display()
            )),
            agents: files(&[(
                "alpha.md",
                &agent_file_default("harness:\n  kind: claude\nallow: [\"Bash(fleet context:*)\"]"),
            )]),
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                    project.path().display()
                )),
            )]),
        }));
        let mut options = setup.options();
        options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
        options.thread_sweep_ms = Some(3_600_000);
        let daemon = start_daemon(options).await.expect("start");
        let socket = setup.socket();
        let thread_count = || {
            sqlite_read(
                &setup.data_dir(),
                "SELECT count(*) AS n FROM threads",
                |row| row.get::<_, i64>(0),
            )
        };
        let empty = call(&socket, json!({"method": "context"})).await;
        assert!(empty["result"].get("queue").is_none(), "{empty}");
        rusqlite::Connection::open(setup.data_dir().join("fleet.sqlite"))
            .expect("open the database")
            .execute_batch(
                "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES
                    ('one', 'p1', 'one', '/d', 't', 'working', 'owner', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('two', 'p1', 'two', '/d', 't', 'working', 'owner', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                INSERT INTO queued_starts (id, queue, project, slug, params, created_by, state, thread, created_at, updated_at) VALUES
                    ('q-one', 'nightly', 'p1', 'one', '{}', 'owner', 'started', 'one', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('q-two', 'nightly', 'p1', 'two', '{}', 'owner', 'started', 'two', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .expect("fill the queue");
        let queued = call(
            &socket,
            json!({"method": "thread-start", "params": {
                "project": "p1", "slug": "later", "task": "Do it later.", "queue": "nightly"
            }}),
        )
        .await;
        let id = queued["result"]["queued"]
            .as_str()
            .expect("item")
            .to_string();
        assert_eq!(
            queued["result"],
            json!({"queued": id, "queue": "nightly", "ahead": 0})
        );
        assert_eq!(thread_count(), 2);
        let listed = call(&socket, json!({"method": "queue"})).await;
        let items = listed["result"]["items"].as_array().expect("items");
        assert_eq!(items.len(), 3, "{listed}");
        assert_eq!(items[2]["id"], json!(id));
        assert_eq!(items[2]["state"], "queued");
        assert_eq!(items[2]["project"], "p1");
        assert_eq!(items[2]["slug"], "later");
        assert!(items[2].get("task").is_none(), "{listed}");
        let owner = call(&socket, json!({"method": "context"})).await;
        assert_eq!(owner["result"]["queue"], listed["result"]["items"]);
        let cwd = temp_dir();
        let result = daemon
            .run_one_shot(OneShotRequest {
                label: Default::default(),
                ask: None,
                harness: claude(),
                prompt: format!("run {}", json!([["fleet", "context"]])),
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: 10_000,
                agent: Some("alpha".into()),
                chain: None,
                stack: None,
            })
            .await
            .expect("run");
        let DaemonOneShotResult::Done { result, .. } = result else {
            panic!("not completed")
        };
        let calls: Value =
            serde_json::from_str(result.text.as_deref().expect("fake result")).expect("JSON");
        assert_eq!(calls[0]["status"], 0, "{calls}");
        let session: Value =
            serde_json::from_str(calls[0]["stdout"].as_str().expect("stdout")).expect("context");
        assert!(session.get("queue").is_none(), "{session}");
        assert_eq!(
            call(
                &socket,
                json!({"method": "queue-max", "params": {"queue": "nightly", "max": 2}})
            )
            .await["result"],
            json!({"queue": "nightly", "max": 2})
        );
        assert_eq!(
            call(
                &socket,
                json!({"method": "queue-hold", "params": {"queue": "nightly", "hold": true}})
            )
            .await["result"],
            json!({"queue": "nightly", "hold": true})
        );
        assert_eq!(
            call(
                &socket,
                json!({"method": "queue-remove", "params": {"id": id}})
            )
            .await["result"],
            json!({"removed": id})
        );
        let after = call(&socket, json!({"method": "queue"})).await;
        assert_eq!(after["result"]["items"][2]["state"], "cancelled", "{after}");
        assert_eq!(thread_count(), 2);
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn timeline_serves_the_journal_pages_and_refuses_bad_params() {
    run(async {
        let setup = Setup::new();
        fs::create_dir_all(setup.data_dir()).unwrap();
        let path = setup.data_dir().join("fleet.sqlite");
        open_storage(&path).unwrap().close().unwrap();
        let raw = rusqlite::Connection::open(&path).unwrap();
        for n in 1..=3 {
            raw.execute(
                "INSERT INTO journal (at, kind, thread, subject, text) VALUES (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'wake', NULL, ?, 'review')",
                [format!("k{n}")],
            )
            .unwrap();
        }
        drop(raw);
        let daemon = start_daemon(setup.options()).await.expect("start");
        let ask = |params: Value| {
            let socket = daemon.socket_path.clone();
            async move {
                call(
                    &socket,
                    json!({"id": 1, "method": "timeline", "params": params}),
                )
                .await
            }
        };
        let hello = call(&daemon.socket_path, json!({"id": 1, "method": "hello"})).await;
        assert_eq!(hello["result"]["methods"]["timeline"], "any");
        let first = ask(json!({})).await;
        let result = &first["result"];
        let epoch = result["epoch"].as_str().expect("epoch").to_string();
        assert_eq!(result["events"].as_array().unwrap().len(), 3);
        assert_eq!(result["events"][0]["thread"], Value::Null);
        assert_eq!(result["events"][2]["subject"], "k3");
        assert_eq!(
            (&result["next"], &result["skipped"], &result["reset"]),
            (&json!(3), &json!(0), &json!(false))
        );
        let newest = ask(json!({"limit": 2})).await;
        assert_eq!(newest["result"]["events"][0]["seq"], 2);
        let resume = ask(json!({"epoch": epoch, "after": 3})).await;
        assert_eq!(resume["result"]["events"], json!([]));
        assert_eq!(
            (&resume["result"]["next"], &resume["result"]["reset"]),
            (&json!(3), &json!(false))
        );
        let above = ask(json!({"epoch": epoch, "after": 99})).await;
        assert_eq!(above["result"]["reset"], true);
        assert_eq!(above["result"]["events"].as_array().unwrap().len(), 3);
        let foreign = ask(json!({"epoch": "other", "after": 1})).await;
        assert_eq!(foreign["result"]["reset"], true);
        assert_eq!(foreign["result"]["events"].as_array().unwrap().len(), 3);
        let foreign_alone = ask(json!({"epoch": "other"})).await;
        assert_eq!(foreign_alone["result"]["reset"], true);
        for bad in [
            json!({"after": 1}),
            json!({"epoch": epoch, "after": -1}),
            json!({"epoch": epoch, "after": "1"}),
            json!({"limit": 0}),
            json!({"limit": 501}),
            json!({"limit": "5"}),
            json!({"epoch": 1}),
            json!({"since": "0h"}),
            json!({"since": "1x"}),
            json!({"since": 1}),
        ] {
            let answer = ask(bad.clone()).await;
            assert_eq!(answer["ok"], false, "{bad} {answer}");
        }
        let recent = ask(json!({"since": "1h"})).await;
        assert_eq!(recent["ok"], true, "{recent}");
        assert_eq!(recent["result"]["events"].as_array().unwrap().len(), 3);
        daemon.stop().await.expect("stop");
    });
}

fn moded_setup(home: &Path) -> Setup {
    let bins = temp_dir();
    let node = fake_binary(bins.path(), "node");
    let fake_dir = temp_dir();
    let fake = install_fake_harness(fake_dir.path());
    let setup = Setup::with_fleet(fleet_with(&node, &fake));
    let toml = setup.config_dir().join("fleet.toml");
    let mut text = fs::read_to_string(&toml).unwrap();
    text.push_str(&format!(
        "[modes.perso]\nhomes.claude = \"{}\"\n[modes.gone]\nhomes.claude = \"/nonexistent-fleet-home\"\n",
        home.display()
    ));
    fs::write(&toml, text).unwrap();
    std::mem::forget((bins, fake_dir));
    setup
}

fn hang_request(cwd: &Path, timeout_ms: i64) -> OneShotRequest {
    OneShotRequest {
        label: Default::default(),
        ask: None,
        harness: claude(),
        prompt: "hang".into(),
        cwd: cwd.to_string_lossy().into_owned(),
        timeout_ms,
        agent: Some("alpha".into()),
        chain: None,
        stack: None,
    }
}

// it: a mode file naming a mode that cannot load boots on base with launches held
#[test]
fn a_mode_that_cannot_load_boots_on_base_with_launches_held() {
    run(async {
        let home = temp_dir();
        for (file, error) in [
            ("ghost\n", "\"ghost\" is not a mode"),
            ("gone\n", "is not a directory"),
            ("Bad Name\n", "must hold one mode name"),
        ] {
            let setup = moded_setup(home.path());
            fs::create_dir_all(setup.data_dir()).unwrap();
            fs::write(setup.data_dir().join("mode"), file).unwrap();
            let daemon = start_daemon(setup.options()).await.expect("start");
            let status = call(&daemon.socket_path, json!({"method": "status"})).await;
            assert_eq!(status["result"]["mode"], Value::Null, "{status}");
            assert_eq!(status["result"]["paused"], json!(true), "{status}");
            let held = status["result"]["modeError"].as_str().unwrap_or_default();
            assert!(held.contains(error), "{file}: {status}");
            let mode = call(&daemon.socket_path, json!({"method": "mode"})).await;
            assert_eq!(mode["result"]["pending"], json!(false), "{mode}");
            assert_eq!(mode["result"]["modes"], json!(["gone", "perso"]), "{mode}");
            assert_eq!(mode["result"]["modeError"], json!(held), "{mode}");
            let resume = call(&daemon.socket_path, json!({"method": "resume"})).await;
            assert!(
                resume["error"]
                    .as_str()
                    .is_some_and(|text| text.contains("fleet mode <name>")),
                "{resume}"
            );
            let cwd = temp_dir();
            let one_shot = daemon
                .run_one_shot(hang_request(cwd.path(), 5_000))
                .await
                .expect("one-shot");
            assert!(matches!(one_shot, DaemonOneShotResult::Paused));
            daemon.stop().await.expect("stop");
            assert_eq!(
                sqlite_read(
                    &setup.data_dir(),
                    "SELECT paused FROM fleet_state WHERE id = 1",
                    |row| row.get::<_, i64>(0)
                ),
                0,
                "the hold never writes the owner's pause flag"
            );
        }
    });
}

// it: boots under the mode file and records the mode on new sessions
#[test]
fn boots_under_the_mode_file_and_records_it_on_new_sessions() {
    run(async {
        let home = temp_dir();
        let setup = moded_setup(home.path());
        fs::create_dir_all(setup.data_dir()).unwrap();
        fs::write(setup.data_dir().join("mode"), "perso\n").unwrap();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let mode = call(&daemon.socket_path, json!({"method": "mode"})).await;
        assert_eq!(
            mode["result"],
            json!({"mode": "perso", "pending": false, "modes": ["gone", "perso"], "modeError": null, "stale": 0, "moves": {"gone": 0}}),
            "{mode}"
        );
        let board = call(&daemon.socket_path, json!({"method": "board"})).await;
        assert_eq!(board["result"]["mode"], mode["result"], "{board}");
        let cwd = temp_dir();
        let mut request = hang_request(cwd.path(), 10_000);
        request.prompt = "reply hi".into();
        let result = daemon.run_one_shot(request).await.expect("one-shot");
        assert!(matches!(result, DaemonOneShotResult::Done { .. }));
        let log = read_fake_log(&cwd.path().join("fake-harness.log"));
        assert_eq!(
            log[0]["env"]["CLAUDE_CONFIG_DIR"],
            json!(home.path().to_string_lossy()),
            "the session runs in the mode's home"
        );
        daemon.stop().await.expect("stop");
        assert_eq!(
            sqlite_read(&setup.data_dir(), "SELECT mode FROM sessions", |row| row
                .get::<_, Option<
                String,
            >>(
                0
            )),
            Some("perso".to_string())
        );
    });
}

// it: mode-set validates the mode, refuses while one-shots run and restarts under it
#[test]
fn mode_set_validates_refuses_running_one_shots_and_restarts() {
    run(async {
        let home = temp_dir();
        let setup = moded_setup(home.path());
        let set = |daemon: &fleet::daemon::daemon::Daemon, params: Value| {
            let socket = daemon.socket_path.clone();
            async move { call(&socket, json!({"method": "mode-set", "params": params})).await }
        };
        let daemon = start_daemon(setup.options()).await.expect("start");
        let hello = call(&daemon.socket_path, json!({"method": "hello"})).await;
        assert_eq!(hello["result"]["methods"]["mode-set"], "owner-terminal");
        assert_eq!(hello["result"]["methods"]["mode"], "public");
        for (params, error) in [
            (json!({"name": "ghost"}), "\"ghost\" is not a mode"),
            (json!({"name": "gone"}), "is not a directory"),
            (json!({"name": 3}), "name must be a string"),
            (
                json!({"name": "perso", "now": true}),
                "takes only name, force and from",
            ),
            (
                json!({"name": "perso", "from": 3}),
                "from must be a string or null",
            ),
        ] {
            let refused = set(&daemon, params.clone()).await;
            assert!(
                refused["error"]
                    .as_str()
                    .is_some_and(|text| text.contains(error)),
                "{params}: {refused}"
            );
        }
        assert!(!setup.data_dir().join("mode").exists());
        let pending = set(&daemon, json!({"name": "perso"})).await;
        assert_eq!(
            pending["result"],
            json!({"mode": "perso", "status": "restart-pending"}),
            "{pending}"
        );
        assert_eq!(
            fs::read_to_string(setup.data_dir().join("mode")).unwrap(),
            "perso\n"
        );
        let mode = call(&daemon.socket_path, json!({"method": "mode"})).await;
        assert_eq!(mode["result"]["mode"], Value::Null, "{mode}");
        assert_eq!(mode["result"]["pending"], json!(true), "{mode}");
        daemon.stop().await.expect("stop");

        let restarted = Rc::new(std::cell::Cell::new(0));
        let mut options = setup.options();
        options.restart = Some({
            let restarted = Rc::clone(&restarted);
            Rc::new(move || restarted.set(restarted.get() + 1))
        });
        let daemon = start_daemon(options).await.expect("start under perso");
        // A caller that saw the base config running is refused.
        let stale = set(&daemon, json!({"name": "perso", "from": null})).await;
        assert!(
            stale["error"].as_str().is_some_and(
                |text| text.contains("the daemon runs mode perso, not the base config")
            ),
            "{stale}"
        );
        // The running mode is validated before the file is written again.
        let toml = setup.config_dir().join("fleet.toml");
        let text = fs::read_to_string(&toml).unwrap();
        fs::write(&toml, text.replace("[modes.perso]", "[modes.old]")).unwrap();
        fs::remove_file(setup.data_dir().join("mode")).unwrap();
        let removed = set(&daemon, json!({"name": "perso"})).await;
        assert!(
            removed["error"]
                .as_str()
                .is_some_and(|text| text.contains("\"perso\" is not a mode")),
            "{removed}"
        );
        assert!(!setup.data_dir().join("mode").exists());
        fs::write(&toml, text).unwrap();
        let same = set(&daemon, json!({"name": "perso", "from": "perso"})).await;
        assert_eq!(same["result"]["status"], "unchanged", "{same}");
        let cwd = temp_dir();
        let log = cwd.path().join("fake-harness.log");
        let one_shot = daemon.run_one_shot(hang_request(cwd.path(), 3_000));
        let switch = async {
            platform::wait_for(|| log.exists(), 5_000).await;
            let refused = set(&daemon, json!({"name": "entreprise"})).await;
            assert!(
                refused["error"]
                    .as_str()
                    .is_some_and(|text| text.contains("not a mode")),
                "{refused}"
            );
            let busy = set(&daemon, json!({"name": "gone"})).await;
            assert!(busy["ok"] == json!(false), "{busy}");
            fs::write(setup.data_dir().join("mode"), "perso\n").unwrap();
            let toml = setup.config_dir().join("fleet.toml");
            let text = fs::read_to_string(&toml).unwrap();
            fs::write(&toml, format!("{text}[modes.work]\n")).unwrap();
            let refused = set(&daemon, json!({"name": "work"})).await;
            assert!(
                refused["error"]
                    .as_str()
                    .is_some_and(|text| text.contains("one-shot session(s) running")),
                "{refused}"
            );
            assert_eq!(
                fs::read_to_string(setup.data_dir().join("mode")).unwrap(),
                "perso\n"
            );
            let forced = set(&daemon, json!({"name": "work", "force": true})).await;
            assert_eq!(
                forced["result"],
                json!({"mode": "work", "status": "restarting"}),
                "{forced}"
            );
            tokio::task::yield_now().await;
            tokio::task::yield_now().await;
        };
        let (one_shot, ()) = tokio::join!(one_shot, switch);
        one_shot.expect("one-shot ends");
        assert_eq!(restarted.get(), 1);
        assert_eq!(
            fs::read_to_string(setup.data_dir().join("mode")).unwrap(),
            "work\n"
        );
        let cwd = temp_dir();
        let mut request = hang_request(cwd.path(), 10_000);
        request.prompt = "reply hi".into();
        let late = daemon.run_one_shot(request).await.expect("late one-shot");
        assert!(
            !matches!(late, DaemonOneShotResult::Done { ref result, .. } if format!("{:?}", result.outcome) == "Ok"),
            "a restarting daemon admits no one-shot"
        );
        daemon.stop().await.expect("stop");
    });
}

// it: logs one friction line per hook refusal and rejects what no hook sends
#[test]
fn logs_one_friction_line_per_hook_refusal_and_rejects_what_no_hook_sends() {
    run(async {
        let setup = Setup::with_fleet(write_fleet(FleetFixture::default()));
        let mut options = setup.options();
        let lines: Rc<RefCell<Vec<String>>> = Rc::default();
        let sink = Rc::clone(&lines);
        options.log = Some(Rc::new(move |line: &str| {
            sink.borrow_mut().push(line.to_string());
        }));
        let daemon = start_daemon(options).await.expect("start");
        let send = |params: Value| {
            call(
                &daemon.socket_path,
                json!({"method": "friction", "params": params}),
            )
        };
        assert_eq!(
            send(json!({"source": "hook", "rule": "allow", "tool": "Bash"})).await["ok"],
            true
        );
        assert_eq!(
            send(json!({"source": "hook", "rule": "anti-poll", "tool": "sample-secret_123"})).await
                ["ok"],
            true
        );
        assert_eq!(
            send(json!({"source": "hook", "rule": "reply", "tool": "Bash"})).await["ok"],
            true
        );
        for bad in [
            json!({"source": "hook", "rule": "made-up", "tool": "Bash"}),
            json!({"source": "socket", "rule": "allow", "tool": "Bash"}),
            json!({"source": "hook", "rule": "allow"}),
        ] {
            assert_eq!(send(bad).await["ok"], false);
        }
        let friction: Vec<String> = lines
            .borrow()
            .iter()
            .filter(|line| line.starts_with("friction "))
            .cloned()
            .collect();
        assert_eq!(friction.len(), 3, "{friction:?}");
        assert!(friction[0].starts_with("friction hook rule=allow tool=Bash caller="));
        assert!(friction[1].starts_with("friction hook rule=anti-poll tool=other caller="));
        assert!(friction[2].starts_with("friction hook rule=reply tool=Bash caller="));
        assert!(friction.iter().all(|line| !line.contains("secret")));
        daemon.stop().await.expect("stop");
    });
}
