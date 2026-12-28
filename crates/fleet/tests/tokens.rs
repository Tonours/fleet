//! Port of `test/tokens.test.ts`. The `projectOf` that throws has no Rust
//! counterpart: the callback returns an `Option`.

mod common;
#[path = "common/fake_runtime.rs"]
mod fake_runtime;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, run};
use common::{FleetFixture, agent_file, files, project_file, temp_dir, write_fleet};
use fake_runtime::FakeRuntime;
use fixtures::{ReportStub, bound_herdr, report_stub, storage_error};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::panes::{PaneRequest, PaneStartResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::daemon::tokens::{Tokens, TokensOptions, create_tokens};
use fleet::runtime::herdr::{HerdrOptions, create_herdr};
use fleet::runtime::{AgentStatus, Capabilities, Identity, PaneRuntime};
use fleet::storage::db::{NewQuestion, NewThread, PaneFields, QuestionFrom, Storage};
use fleet::time::{iso_string, parse_ms};
use platform::{fake_herdr, install_fake_harness, wait_for};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

fn now() -> i64 {
    parse_ms("2026-10-17T10:00:00.000Z").expect("time")
}

fn pane_fields(name: &str, cwd: &str, thread: Option<&str>) -> PaneFields {
    PaneFields {
        agent_name: name.into(),
        cwd: cwd.into(),
        thread: thread.map(str::to_string),
    }
}

fn seeded(runtime: &str) -> (Rc<Storage>, TempDir) {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("shot", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    let talk = format!("talk\u{7}\n{}", "é".repeat(80));
    let panes: [(&str, &str, Option<&str>); 5] = [
        ("p1", "ex", Some("alpha")),
        ("p2", &talk, Some("beta")),
        ("p3", "solo", None),
        ("p4", "gone", Some("alpha")),
        ("p5", "flaky", Some("alpha")),
    ];
    for (id, name, agent) in panes {
        storage
            .begin_session(
                id,
                run.id,
                "claude",
                Some(&pane_fields(name, "/w", None)),
                agent,
                None,
                None,
            )
            .expect("session");
        storage
            .set_session_pane(id, &format!("w-{id}"), &format!("w-{id}:1"), runtime)
            .expect("pane");
    }
    storage
        .begin_session(
            "bare",
            run.id,
            "claude",
            Some(&pane_fields("bare", "/w", None)),
            Some("alpha"),
            None,
            None,
        )
        .expect("session");
    storage
        .record_question(&NewQuestion {
            id: "Q1".into(),
            from: QuestionFrom::Agent("beta".into()),
            project: None,
            chain: "Q1".into(),
            digest: "Q1".into(),
            session_id: Some("p2".into()),
            text: "which?".into(),
            options: Vec::new(),
            created_at: iso_string(now() - 1000),
        })
        .expect("question");
    (storage, dir)
}

#[derive(Clone)]
enum State {
    Status(AgentStatus),
    Gone,
    Fails(&'static str),
    Storage,
}

struct Rig {
    tokens: Rc<Tokens>,
    stub: ReportStub,
    lines: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    clock: Rc<Cell<i64>>,
    states: Rc<RefCell<HashMap<String, State>>>,
    _dirs: (TempDir, TempDir),
}

fn rig(seed: (Rc<Storage>, TempDir), sweep_ms: Option<u64>) -> Rig {
    let (storage, storage_dir) = seed;
    let stub_dir = temp_dir();
    let stub = report_stub(stub_dir.path());
    let lines = Rc::new(RefCell::new(Vec::new()));
    let fatal = Rc::new(RefCell::new(Vec::new()));
    let clock = Rc::new(Cell::new(now()));
    let states: Rc<RefCell<HashMap<String, State>>> = Rc::new(RefCell::new(
        [
            ("p1", State::Status(AgentStatus::Working)),
            ("p2", State::Status(AgentStatus::Idle)),
            ("p3", State::Status(AgentStatus::Blocked)),
            ("p4", State::Gone),
            ("p5", State::Fails("herdr timed out")),
        ]
        .into_iter()
        .map(|(id, state)| (id.to_string(), state))
        .collect(),
    ));
    let lookup = Rc::clone(&states);
    let log_sink = Rc::clone(&lines);
    let fatal_sink = Rc::clone(&fatal);
    let clock_read = Rc::clone(&clock);
    let tokens = create_tokens(TokensOptions {
        storage,
        herdr: Rc::new(create_herdr(HerdrOptions {
            binary: stub.binary.to_string_lossy().into_owned(),
            session: None,
            env: Vec::new(),
        })),
        pane_state: Rc::new(move |id| {
            let state = lookup
                .borrow()
                .get(id)
                .cloned()
                .unwrap_or(State::Status(AgentStatus::Idle));
            Box::pin(async move {
                match state {
                    State::Status(status) => Ok(PaneStatus::Agent(status)),
                    State::Gone => Ok(PaneStatus::Gone),
                    State::Fails(message) => Err(CallError::other(message)),
                    State::Storage => Err(storage_error()),
                }
            })
        }),
        project_of: Rc::new(|agent| (agent == "alpha").then(|| "p-one".to_string())),
        log: Rc::new(move |line| log_sink.borrow_mut().push(line.to_string())),
        on_fatal: Rc::new(move |error| fatal_sink.borrow_mut().push(error.message().to_string())),
        sweep_ms,
        now: Some(Rc::new(move || clock_read.get())),
    });
    Rig {
        tokens,
        stub,
        lines,
        fatal,
        clock,
        states,
        _dirs: (stub_dir, storage_dir),
    }
}

fn report(pane: &str, seq: i64, display: &str, tokens: [(&str, &str); 3]) -> Value {
    json!({
        "pane": pane,
        "source": "fleet",
        "seq": seq,
        "ttlMs": 60_000,
        "agent": "claude",
        "displayAgent": display,
        "tokens": tokens
            .into_iter()
            .map(|(key, value)| (key.to_string(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
    })
}

fn seqs(reports: &[Value]) -> Vec<i64> {
    reports
        .iter()
        .map(|report| report["seq"].as_i64().expect("seq"))
        .collect()
}

// it: reports project, thread and state on every open pane session with a pane, shown under its session name for its harness, skipping gone and unreadable ones, with an increasing seq and a 60 s TTL
#[test]
fn reports_project_thread_and_state_on_every_open_pane_session_with_a_pane_shown_under_its_session_name_for_its_harness_skipping_gone_and_unreadable_ones_with_an_increasing_seq_and_a_60_s_ttl()
 {
    run(async {
        let rig = rig(seeded("herdr"), None);
        rig.tokens.sweep().await;
        let long = format!("talk {}", "é".repeat(59));
        let reports = rig.stub.reports();
        assert_eq!(
            reports,
            vec![
                report(
                    "w-p1:1",
                    now(),
                    "ex",
                    [
                        ("fleet_project", "p-one"),
                        ("fleet_thread", "ex"),
                        ("fleet_state", "working")
                    ]
                ),
                report(
                    "w-p2:1",
                    now() + 1,
                    &long,
                    [
                        ("fleet_project", "-"),
                        ("fleet_thread", &long),
                        ("fleet_state", "needs you")
                    ]
                ),
                report(
                    "w-p3:1",
                    now() + 2,
                    "solo",
                    [
                        ("fleet_project", "-"),
                        ("fleet_thread", "solo"),
                        ("fleet_state", "needs you")
                    ]
                ),
            ]
        );
        rig.tokens.sweep().await;
        assert_eq!(
            seqs(&rig.stub.reports()[3..]),
            [now() + 3, now() + 4, now() + 5]
        );
        rig.clock.set(now() + 60_000);
        rig.tokens.sweep().await;
        assert_eq!(
            seqs(&rig.stub.reports()[6..]),
            [now() + 60_000, now() + 60_001, now() + 60_002]
        );
    });
}

// it: reports a thread pane under its thread's project, shown under the thread's slug for its harness
#[test]
fn reports_a_thread_pane_under_its_threads_project_shown_under_the_threads_slug_for_its_harness() {
    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");
        storage
            .record_thread(&NewThread {
                id: "t1".into(),
                project: "p9".into(),
                slug: "fix-login".into(),
                repo: None,
                dir: "/d/t1".into(),
                task: "t".into(),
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
        storage
            .begin_session(
                "p1",
                run.id,
                "codex",
                Some(&pane_fields("t1", "/d/t1", Some("t1"))),
                None,
                None,
                None,
            )
            .expect("session");
        storage
            .set_session_pane("p1", "w-p1", "w-p1:1", "herdr")
            .expect("pane");
        let rig = rig((storage, dir), None);
        rig.tokens.sweep().await;
        let reports = rig.stub.reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0]["agent"], json!("codex"));
        assert_eq!(reports[0]["displayAgent"], json!("fix-login"));
        assert_eq!(
            reports[0]["tokens"],
            json!({"fleet_project": "p9", "fleet_thread": "t1", "fleet_state": "working"})
        );
    });
}

// it: ends a sweep at the first failed report, logs it once until it changes or a sweep succeeds, and logs other errors
#[test]
fn ends_a_sweep_at_the_first_failed_report_logs_it_once_until_it_changes_or_a_sweep_succeeds_and_logs_other_errors()
 {
    run(async {
        let rig = rig(seeded("herdr"), None);
        rig.stub.fail_next(&["ok", "herdr server is not running"]);
        rig.tokens.sweep().await;
        assert_eq!(rig.stub.reports().len(), 1);
        rig.stub.fail_next(&["herdr server is not running"]);
        rig.tokens.sweep().await;
        rig.stub.fail_next(&["pane not found"]);
        rig.tokens.sweep().await;
        rig.tokens.sweep().await;
        rig.stub.fail_next(&["pane not found"]);
        rig.tokens.sweep().await;
        rig.stub.fail_next(&["refused"]);
        rig.tokens.sweep().await;
        assert_eq!(
            *rig.lines.borrow(),
            [
                "tokens: 2 not reported, retried next sweep: herdr server is not running",
                "tokens: 3 not reported, retried next sweep: pane not found",
                "tokens: 3 not reported, retried next sweep: pane not found",
                "tokens: 3 not reported, retried next sweep: refused",
            ]
        );
        // not ported: the `projectOf` that throws and logs `tokens: no such
        // agent` (the Rust callback returns an Option and cannot throw)
    });
}

// it: stops the sweeps on a storage error and waits for the sweep in flight on stop
#[test]
fn stops_the_sweeps_on_a_storage_error_and_waits_for_the_sweep_in_flight_on_stop() {
    run(async {
        let broken = rig(seeded("herdr"), None);
        broken
            .states
            .borrow_mut()
            .insert("p1".into(), State::Storage);
        broken.tokens.sweep().await;
        assert_eq!(broken.fatal.borrow().len(), 1);

        let slow = rig(seeded("herdr"), Some(10));
        slow.stub.hold(true);
        slow.tokens.start();
        wait_for(|| slow.stub.started(), 5000).await;
        let tokens = Rc::clone(&slow.tokens);
        let stopping = tokio::task::spawn_local(async move { tokens.stop().await });
        tokio::task::yield_now().await;
        slow.stub.hold(false);
        stopping.await.expect("stop");
        assert_eq!(slow.stub.reports().len(), 1);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(slow.stub.reports().len(), 1);
    });
}

// it: reports through the daemon on its pane sessions and stops with it
#[test]
fn reports_through_the_daemon_on_its_pane_sessions_and_stops_with_it() {
    run(async {
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = bound_herdr(&fake.binary, &fake.dir);
        let project_dir = temp_dir();
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                platform::node_path().display(),
                herdr.display(),
                harness.display()
            )),
            agents: files(&[(
                "alpha.md",
                &agent_file("harness:\n  kind: claude\nproject: p1", "reply done"),
            )]),
            projects: files(&[(
                "p1.md",
                &project_file(
                    &format!(
                        "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                        project_dir.path().display()
                    ),
                    "Be careful.",
                ),
            )]),
        });
        let setup = Setup::with_fleet(fleet);
        let mut options = setup.options();
        options.token_sweep_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let cwd = temp_dir();
        let started = daemon
            .start_pane_session(PaneRequest {
                label: Default::default(),
                name: "ex".into(),
                harness: HarnessProfile {
                    kind: HarnessKind::Claude,
                    model: Some("m1".into()),
                    args: Some(Vec::new()),
                    context_limit: None,
                },
                cwd: cwd.path().to_string_lossy().into_owned(),
                timeout_ms: None,
                agent: Some("alpha".into()),
                thread: None,
            })
            .await
            .expect("start pane");
        let PaneStartResult::Started { session_id } = started else {
            panic!("no pane session: {started:?}");
        };
        let pane_id = fake.state()["workspaces"]["w1"]["paneId"]
            .as_str()
            .expect("pane")
            .to_string();
        wait_for(
            || {
                fake.metadata().iter().any(|report| {
                    report["pane"] == json!(pane_id)
                        && report["agent"] == json!("claude")
                        && report["displayAgent"] == json!("ex")
                        && report["tokens"]["fleet_project"] == json!("p1")
                        && report["tokens"]["fleet_thread"] == json!("ex")
                })
            },
            10_000,
        )
        .await;
        daemon
            .prompt_pane_session(&session_id, "block", 5000, true)
            .await
            .expect("prompt");
        wait_for(
            || {
                fake.metadata()
                    .iter()
                    .any(|report| report["tokens"]["fleet_state"] == json!("needs you"))
            },
            10_000,
        )
        .await;
        assert!(
            fake.metadata()
                .iter()
                .all(|report| report["source"] == json!("fleet"))
        );
        daemon.end_pane_session(&session_id).await.expect("end");
        daemon.stop().await.expect("stop");
        let after = fake.metadata().len();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(fake.metadata().len(), after);
    });
}

#[test]
fn skips_metadata_reports_when_runtime_disables_metadata_capability() {
    run(async {
        let fake = Rc::new(FakeRuntime::new().with_capabilities(Capabilities {
            focus: true,
            notify: true,
            metadata: false,
            identity: Identity::Reported,
        }));
        let (storage, _dir) = seeded(fake.name());
        let tokens = create_tokens(TokensOptions {
            storage,
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            pane_state: Rc::new(|_| {
                Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Working)) })
            }),
            project_of: Rc::new(|_| Some("p-one".to_string())),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("{error}")),
            sweep_ms: Some(10),
            now: Some(Rc::new(now)),
        });
        tokens.start();
        tokens.sweep().await;
        tokio::time::sleep(Duration::from_millis(40)).await;
        tokens.stop().await;
        assert_eq!(
            fake.metadata_calls(),
            0,
            "metadata: false must produce no pane_report_metadata call"
        );
    });
}
