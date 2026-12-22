//! Port of `test/jump.test.ts`. The `fleet jump` run inside a session goes
//! through the real `fleet` binary and the daemon's wrapper.

mod common;
#[path = "common/fake_runtime.rs"]
mod fake_runtime;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;

use common::support::{Setup, call, run};
use common::{FleetFixture, agent_file, files, temp_dir, write_fleet};
use fake_runtime::FakeRuntime;
use fixtures::{ArgvStub, argv_stub, bound_herdr};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::jump::{Jump, JumpDeps, create_jump};
use fleet::daemon::panes::{PaneRequest, PaneStartResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::runtime::hc::{HcOptions, create_hc};
use fleet::runtime::herdr::{HerdrOptions, create_herdr};
use fleet::runtime::{AgentStatus, Capabilities, Identity, PaneRuntime};
use fleet::storage::db::{
    NewQuestion, PaneFields, QuestionFrom, SessionEnd, SessionOutcome, Storage,
};
use fleet::time::{iso_string, parse_ms};
use platform::{fake_herdr, install_fake_harness};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use tempfile::TempDir;

fn now() -> i64 {
    parse_ms("2026-10-17T10:00:00.000Z").expect("time")
}

struct Seeded {
    storage: Rc<Storage>,
    _dir: TempDir,
}

fn seeded(runtime: &str) -> Seeded {
    let dir = temp_dir();
    let storage = Rc::new(Storage::open(dir.path().join("fleet.sqlite")).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("shot", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    for id in ["p1", "p2", "p3", "p4", "old"] {
        storage
            .begin_session(
                id,
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: format!("n-{id}"),
                    cwd: "/w".into(),
                    thread: None,
                }),
                Some("alpha"),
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
            Some(&PaneFields {
                agent_name: "bare".into(),
                cwd: "/w".into(),
                thread: None,
            }),
            Some("alpha"),
            None,
            None,
        )
        .expect("session");
    storage
        .end_session(
            "old",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end");
    Seeded { storage, _dir: dir }
}

fn record_question(storage: &Storage, id: &str, session_id: &str, minutes: i64) {
    storage
        .record_question(&NewQuestion {
            id: id.into(),
            from: QuestionFrom::Agent("alpha".into()),
            project: None,
            chain: id.into(),
            digest: id.into(),
            session_id: Some(session_id.into()),
            text: "which?".into(),
            options: Vec::new(),
            created_at: iso_string(now() - minutes * 60_000),
        })
        .expect("question");
}

#[derive(Clone)]
enum State {
    Status(AgentStatus),
    Gone,
    Fails(&'static str),
    Missing(&'static str),
    Storage,
}

/// A `StorageError` as the TS test makes one: from a storage that failed.
fn storage_error() -> CallError {
    let dir = temp_dir();
    let storage = Storage::open(dir.path().join("fleet.sqlite")).expect("open");
    storage.close().expect("close");
    match storage.session("x") {
        Err(error) => CallError::Storage(error),
        Ok(_) => panic!("a closed storage must fail"),
    }
}

struct Jumper {
    jump: Jump,
    stub: ArgvStub,
    _dir: TempDir,
}

fn jumper(seed: &Seeded, states: &[(&str, State)]) -> Jumper {
    let dir = temp_dir();
    let stub = argv_stub(dir.path(), "herdr");
    let states: HashMap<String, State> = states
        .iter()
        .map(|(id, state)| ((*id).to_string(), state.clone()))
        .collect();
    let jump = create_jump(JumpDeps {
        storage: Rc::clone(&seed.storage),
        herdr: Rc::new(create_herdr(HerdrOptions {
            binary: stub.binary.to_string_lossy().into_owned(),
            session: None,
            env: Vec::new(),
        })),
        pane_state: Rc::new(move |id| {
            let state = states
                .get(id)
                .cloned()
                .unwrap_or(State::Status(AgentStatus::Idle));
            Box::pin(async move {
                match state {
                    State::Status(status) => Ok(PaneStatus::Agent(status)),
                    State::Gone => Ok(PaneStatus::Gone),
                    State::Fails(message) => Err(CallError::other(message)),
                    State::Missing(message) => Err(CallError::range(message)),
                    State::Storage => Err(storage_error()),
                }
            })
        }),
        now: Some(Rc::new(now)),
    });
    Jumper {
        jump,
        stub,
        _dir: dir,
    }
}

impl Jumper {
    async fn go(&self, params: Option<Value>) -> Result<Value, String> {
        self.jump
            .jump(params.as_ref())
            .await
            .map_err(|error| error.message().to_string())
    }

    fn focused(&self) -> Vec<String> {
        self.stub
            .calls()
            .iter()
            .map(|call| {
                call.strip_prefix("agent focus ")
                    .unwrap_or(call)
                    .to_string()
            })
            .collect()
    }
}

// it: focuses the oldest open question's pane first, else the first blocked pane in start order, else a named open pane
#[test]
fn focuses_the_oldest_open_questions_pane_first_else_the_first_blocked_pane_in_start_order_else_a_named_open_pane()
 {
    run(async {
        let seed = seeded("herdr");
        record_question(&seed.storage, "Q0", "old", 90);
        record_question(&seed.storage, "Q9", "p4", 60);
        record_question(&seed.storage, "Q1", "p3", 30);
        record_question(&seed.storage, "Q2", "p2", 10);
        let asking = jumper(
            &seed,
            &[
                ("p1", State::Status(AgentStatus::Blocked)),
                ("p3", State::Fails("herdr timed out")),
                ("p4", State::Gone),
            ],
        );
        assert_eq!(
            asking.go(None).await,
            Ok(json!({"session": "p3", "name": "n-p3"}))
        );
        assert_eq!(asking.focused(), ["w-p3:1"]);

        let stale = seeded("herdr");
        record_question(&stale.storage, "Q3", "p2", 10);
        let blocked = jumper(
            &stale,
            &[
                ("p1", State::Fails("herdr timed out")),
                ("p2", State::Gone),
                ("p3", State::Status(AgentStatus::Blocked)),
                ("p4", State::Status(AgentStatus::Blocked)),
            ],
        );
        assert_eq!(
            blocked.go(Some(json!({}))).await,
            Ok(json!({"session": "p3", "name": "n-p3"}))
        );

        let named = jumper(
            &seeded("herdr"),
            &[
                ("p2", State::Status(AgentStatus::Working)),
                ("p3", State::Gone),
                ("p4", State::Missing("unknown pane session p4")),
            ],
        );
        for session in ["p3", "p4"] {
            assert_eq!(
                named.go(Some(json!({"session": session}))).await,
                Err(format!(
                    "no open pane session {session}; `fleet topo` lists them"
                ))
            );
        }
        assert_eq!(
            named.go(Some(json!({"session": "p2"}))).await,
            Ok(json!({"session": "p2", "name": "n-p2"}))
        );
        assert_eq!(named.focused(), ["w-p2:1"]);
    });
}

// it: says when no pane session needs the owner or the named one is not open, refuses bad params, and passes herdr and storage errors on
#[test]
fn says_when_no_pane_session_needs_the_owner_or_the_named_one_is_not_open_refuses_bad_params_and_passes_herdr_and_storage_errors_on()
 {
    run(async {
        let seed = seeded("herdr");
        let jumping = jumper(&seed, &[]);
        assert_eq!(
            jumping.go(None).await,
            Err("no pane session needs you".to_string())
        );
        for session in ["old", "bare", "shot", "nope"] {
            assert_eq!(
                jumping.go(Some(json!({"session": session}))).await,
                Err(format!(
                    "no open pane session {session}; `fleet topo` lists them"
                ))
            );
        }
        assert_eq!(
            jumping.go(Some(json!({"session": 3}))).await,
            Err("session must be a string".to_string())
        );
        assert_eq!(
            jumping.go(Some(json!("p1"))).await,
            Err("params must be an object".to_string())
        );
        jumping.stub.fail_with("agent target w-p1:1 not found");
        assert_eq!(
            jumping.go(Some(json!({"session": "p1"}))).await,
            Err("agent target w-p1:1 not found".to_string())
        );
        assert_eq!(jumping.focused(), Vec::<String>::new());
        let broken = jumper(&seeded("herdr"), &[("p1", State::Storage)]);
        let error = broken
            .jump
            .jump(None)
            .await
            .expect_err("storage error passes on");
        assert!(matches!(error, CallError::Storage(_)));
    });
}

// it: focuses through the daemon for the owner and refuses a fleet session
#[test]
fn focuses_through_the_daemon_for_the_owner_and_refuses_a_fleet_session() {
    run(async {
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = bound_herdr(&fake.binary, &fake.dir);
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                platform::node_path().display(),
                herdr.display(),
                harness.display()
            )),
            agents: files(&[(
                "alpha.md",
                &agent_file("harness:\n  kind: claude", "reply done"),
            )]),
            ..FleetFixture::default()
        });
        let setup = Setup::with_fleet(fleet);
        let daemon = start_daemon(setup.options()).await.expect("start");
        assert_eq!(
            call(&daemon.socket_path, json!({"method": "jump"})).await,
            json!({"ok": false, "code": "invalid", "error": "no pane session needs you"})
        );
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
                agent: None,
                thread: None,
            })
            .await
            .expect("start pane");
        let PaneStartResult::Started { session_id } = started else {
            panic!("no pane session: {started:?}");
        };
        daemon
            .prompt_pane_session(&session_id, "block", 5000, true)
            .await
            .expect("prompt");
        assert_eq!(
            call(&daemon.socket_path, json!({"method": "jump"})).await,
            json!({"ok": true, "result": {"session": session_id, "name": "ex"}})
        );
        assert_eq!(fake.focused().len(), 1);
        let (ran, shot_id) = sessions::session(
            &daemon,
            Some("alpha"),
            &[sessions::argv(&["fleet", "jump"])],
        )
        .await;
        assert_eq!(
            ran[0].err(),
            format!(
                "fleet: owner action refused: caller descends from fleet session {shot_id}; run it from a terminal outside fleet panes"
            )
        );
        assert_eq!(fake.focused().len(), 1);
        daemon.end_pane_session(&session_id).await.expect("end");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn preserves_hc_focus_hint_without_contacting_host() {
    run(async {
        let dir = temp_dir();
        let stub = argv_stub(dir.path(), "hc");
        let runtime: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
            binary: stub.binary.to_string_lossy().into_owned(),
            app: None,
            ..Default::default()
        }));
        assert!(!runtime.capabilities().focus);
        let seed = seeded(runtime.name());
        let jump = create_jump(JumpDeps {
            storage: Rc::clone(&seed.storage),
            herdr: runtime,
            pane_state: Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) })),
            now: Some(Rc::new(now)),
        });
        let error = jump
            .jump(Some(&json!({ "session": "p1" })))
            .await
            .expect_err("hc without app must refuse jump");
        assert_eq!(
            error.message(),
            "focus needs the herdr app: set [binaries] herdr-app in fleet.toml"
        );
        assert!(
            stub.calls().is_empty(),
            "hc focus refusal must not contact the host"
        );
    });
}

#[test]
fn reports_unsupported_focus_error_naming_runtime_from_fake() {
    run(async {
        let fake = Rc::new(FakeRuntime::new().with_capabilities(Capabilities {
            focus: false,
            notify: true,
            metadata: true,
            identity: Identity::Reported,
        }));
        let seed = seeded(fake.name());
        let jump = create_jump(JumpDeps {
            storage: Rc::clone(&seed.storage),
            herdr: Rc::clone(&fake) as Rc<dyn PaneRuntime>,
            pane_state: Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) })),
            now: Some(Rc::new(now)),
        });
        let error = jump
            .jump(Some(&json!({ "session": "p1" })))
            .await
            .expect_err("fake without focus must refuse jump");
        assert!(
            error.message().contains("fake") && error.message().contains("focus"),
            "unexpected error: {}",
            error.message()
        );
        assert_eq!(fake.focus_calls(), 0);
    });
}
