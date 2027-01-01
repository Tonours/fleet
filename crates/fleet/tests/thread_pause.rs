mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::database::open_storage;
use common::support::{Setup, run};
use common::{FleetFixture, files, project_file_default, temp_dir, write_fleet};
use fleet::config::schema::{
    FleetSpec, HARNESS_KINDS, HarnessKind, HarnessProfile, ProjectSpec, Rules,
};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::exchange::ExchangePanes;
use fleet::daemon::panes::{PanePromptResult, PaneRequest, PaneStartResult, PaneStatus};
use fleet::daemon::socket::{CallError, CallResult, LocalFuture};
use fleet::daemon::tasks::Done;
use fleet::daemon::threads::{ThreadDeps, Threads, create_threads};
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, QuestionAnswer, QuestionFrom, SessionEnd, SessionOutcome,
    Storage, StorageError, ThreadFields, ThreadState,
};
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

const EVENT: &str =
    "the fleet was paused while you worked and your session was closed; the owner resumed it";

const BUSY: &str = "thread t1 stays awake: busy with another step when the fleet paused";

enum EndReply {
    Gate(Done),
    Fail(CallError),
    FailEnded(CallError),
}

struct Stub {
    storage: Rc<Storage>,
    run_id: i64,
    count: Cell<u32>,
    starts: RefCell<Vec<PaneRequest>>,
    prompts: RefCell<Vec<(String, String)>>,
    ended: RefCell<Vec<String>>,
    end_replies: RefCell<VecDeque<EndReply>>,
    prompted: RefCell<Option<Done>>,
}

struct Handle(Rc<Stub>);

impl Stub {
    fn session(&self, id: &str, thread: Option<&str>) {
        session(&self.storage, self.run_id, id, thread);
    }
}

fn session(storage: &Storage, run_id: i64, id: &str, thread: Option<&str>) {
    storage
        .begin_session(
            id,
            run_id,
            "codex",
            Some(&PaneFields {
                agent_name: thread.unwrap_or("other").into(),
                cwd: "/w/p1".into(),
                thread: thread.map(str::to_string),
            }),
            None,
            None,
            None,
        )
        .expect("begin session");
}

impl ExchangePanes for Handle {
    fn start(&self, request: PaneRequest) -> LocalFuture<'static, CallResult<PaneStartResult>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.count.set(stub.count.get() + 1);
            let session_id = format!("w{}", stub.count.get());
            stub.session(&session_id, request.thread.as_deref());
            stub.starts.borrow_mut().push(request);
            Ok(PaneStartResult::Started { session_id })
        })
    }

    fn prompt(
        &self,
        id: String,
        text: String,
        _timeout_ms: i64,
        _wait: Option<bool>,
    ) -> LocalFuture<'static, CallResult<PanePromptResult>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.prompts.borrow_mut().push((id, text));
            let gate = stub.prompted.borrow().clone();
            if let Some(gate) = gate {
                gate.wait().await;
            }
            Ok(PanePromptResult::Settled {
                status: AgentStatus::Idle,
            })
        })
    }

    fn read(
        &self,
        _id: String,
        _source: &'static str,
        _lines: i64,
        _ansi: bool,
    ) -> LocalFuture<'static, CallResult<String>> {
        Box::pin(async { Ok("›".to_string()) })
    }

    fn state(&self, _id: String) -> LocalFuture<'static, CallResult<PaneStatus>> {
        Box::pin(async { Ok(support::IDLE) })
    }

    fn end(&self, id: String) -> LocalFuture<'static, CallResult<&'static str>> {
        let stub = Rc::clone(&self.0);
        Box::pin(async move {
            stub.ended.borrow_mut().push(id.clone());
            let reply = stub.end_replies.borrow_mut().pop_front();
            let end = |outcome| SessionEnd {
                outcome,
                exit_code: None,
                tokens: None,
            };
            match reply {
                Some(EndReply::Gate(gate)) => gate.wait().await,
                Some(EndReply::Fail(error)) => return Err(error),
                Some(EndReply::FailEnded(error)) => {
                    stub.storage.end_session(&id, &end(SessionOutcome::Gone))?;
                    return Err(error);
                }
                None => {}
            }
            stub.storage
                .end_session(&id, &end(SessionOutcome::Interrupted))?;
            Ok("ended")
        })
    }
}

struct T {
    storage: Rc<Storage>,
    panes: Rc<Stub>,
    log: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    threads: Rc<Threads>,
    _dir: String,
}

fn setup() -> T {
    let dir = support::keep_dir();
    let storage = Rc::new(open_storage(format!("{dir}/fleet.sqlite")).expect("open"));
    let (run, _) = storage
        .begin_run(i64::from(std::process::id()))
        .expect("begin run");
    let panes = Rc::new(Stub {
        storage: Rc::clone(&storage),
        run_id: run.id,
        count: Cell::new(0),
        starts: RefCell::default(),
        prompts: RefCell::default(),
        ended: RefCell::default(),
        end_replies: RefCell::default(),
        prompted: RefCell::default(),
    });
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let fatal: Rc<RefCell<Vec<String>>> = Rc::default();
    let threads = create_threads(ThreadDeps {
        fleet: FleetSpec {
            timezone: "Europe/Paris".into(),
            agents: Vec::new(),
            projects: vec![ProjectSpec {
                slug: "p1".into(),
                goal: "First".into(),
                dir: "/w/p1".into(),
                repos: Vec::new(),
                instructions: "Be careful.".into(),
                thread_harness: HarnessProfile {
                    kind: HarnessKind::Codex,
                    model: None,
                    args: None,
                    context_limit: None,
                },
                follow_up_profile: None,
                relay: None,
                rules: Rules::default(),
                can_ask: Vec::new(),
                linear: None,
                setup: None,
                worktree: Default::default(),
                queue: None,
                orders: false,
            }]
            .into(),
        },
        storage: Rc::clone(&storage),
        panes: Rc::new(Handle(Rc::clone(&panes))),
        git: common::git_path().into(),
        context: Rc::new(|_: &str| Ok(json!({}))),
        log: {
            let log = Rc::clone(&log);
            Rc::new(move |line: &str| log.borrow_mut().push(line.to_string()))
        },
        on_fatal: {
            let fatal = Rc::clone(&fatal);
            Rc::new(move |error: &StorageError| {
                fatal.borrow_mut().push(error.message().to_string())
            })
        },
        stopping: Rc::new(|| false),
        gh: None,
        context_size: None,
        turn: None,
        harnesses: HARNESS_KINDS.to_vec(),
        profiles: std::collections::BTreeMap::new(),
        fallbacks: std::collections::BTreeMap::new(),
        settings: None,
        pi_guard: None,
        adversaries: Vec::new(),
        one_shot: None,
        intake: None,
        moves: None,
        status_dir: None,
        size_ms: None,
        sweep_ms: None,
        pr_sweep_ms: None,
        quiet_pr_ms: Some(0),
        busy_wait_ms: Some(0),
        sleep_after_ms: None,
        start_grace_ms: None,
        threads_root: None,
        remember: Rc::new(|_: &str, _: &str, _: &str, _: &str| Ok(())),
    });
    T {
        storage,
        panes,
        log,
        fatal,
        threads,
        _dir: dir,
    }
}

impl T {
    fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    fn ended(&self) -> Vec<String> {
        self.panes.ended.borrow().clone()
    }

    fn state(&self, id: &str) -> ThreadState {
        self.storage
            .thread(id)
            .expect("read")
            .expect("thread")
            .state
    }

    fn thread(&self, id: &str, state: ThreadState, session_id: Option<&str>) {
        self.storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: id.into(),
                repo: None,
                dir: format!("/w/p1/threads/{id}"),
                task: "Fix it.".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record");
        self.storage.prepare_thread(id, None).expect("prepare");
        if let Some(session_id) = session_id {
            self.panes.session(session_id, Some(id));
        }
        self.storage
            .set_thread_state(
                id,
                state,
                &ThreadFields {
                    session_id: session_id.map(str::to_string),
                    error: None,
                },
            )
            .expect("state");
    }

    fn working(&self, id: &str) {
        self.thread(id, ThreadState::Working, Some(&format!("s-{id}")));
    }

    fn pause(&self, ids: &[&str]) -> Done {
        self.storage.set_paused(true).expect("pause");
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_string()).collect();
        self.threads.interrupted(async move { ids })
    }

    fn question(&self, id: &str, text: &str, at: &str) {
        self.storage
            .record_question(&NewQuestion {
                id: id.into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "t1".into(),
                digest: id.into(),
                session_id: None,
                text: text.into(),
                options: Vec::new(),
                created_at: at.into(),
            })
            .expect("question");
    }

    fn wakes(&self, id: &str) -> usize {
        self.storage.pending_wakes(id).expect("wakes").len()
    }
}

// it: puts a thread whose working pane the pause interrupted to sleep with a resume wake, and the resume wakes it
#[test]
fn puts_a_working_thread_to_sleep_with_a_resume_wake_and_the_resume_wakes_it() {
    run(async {
        let t = setup();
        t.working("t1");
        t.pause(&["s-t1"]).wait().await;
        assert_eq!(t.ended(), vec!["s-t1"]);
        assert_eq!(t.state("t1"), ThreadState::Sleeping);
        assert!(
            t.storage
                .session("s-t1")
                .expect("session")
                .expect("exists")
                .ended_at
                .is_some()
        );
        let wakes = t.storage.pending_wakes("t1").expect("wakes");
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].key, "t1:resumed:s-t1");
        assert_eq!(wakes[0].rule.as_str(), "resumed");
        assert_eq!(wakes[0].event, EVENT);
        assert_eq!(
            t.log(),
            vec!["thread t1 sleeping: interrupted by the pause"]
        );
        t.threads.sweep().await.expect("sweep");
        assert!(t.panes.starts.borrow().is_empty());
        t.storage.set_paused(false).expect("resume");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(t.panes.starts.borrow().len(), 1);
        assert!(
            t.panes.prompts.borrow()[0]
                .1
                .contains(&format!("You are woken for:\n- {EVENT}"))
        );
        let thread = t.storage.thread("t1").expect("read").expect("thread");
        assert_eq!(thread.state, ThreadState::Working);
        assert_eq!(thread.session_id.as_deref(), Some("w1"));
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1 woken: resumed")
        );
        assert_eq!(t.wakes("t1"), 0);
        t.pause(&["w1"]).wait().await;
        let wakes = t.storage.pending_wakes("t1").expect("wakes");
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].key, "t1:resumed:w1");
    });
}

// it: hands the text of a steer whose turn the pause cut to the session the resume starts, once
#[test]
fn a_steer_cut_by_a_pause_is_in_the_handoff_of_the_next_session() {
    run(async {
        let t = setup();
        t.working("t1");
        fleet::daemon::routing::steer(
            &t.storage,
            &fleet::peer::caller::Caller::Owner,
            Some(&json!({"id": "t1", "request": "Look again."})),
        )
        .expect("steer");
        t.threads.steered("t1");
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        t.pause(&["s-t1"]).wait().await;
        t.storage.set_paused(false).expect("resume");
        t.threads.sweep().await.expect("sweep");
        t.threads.sweep().await.expect("next sweep");
        let prompts = t.panes.prompts.borrow();
        let told: Vec<&str> = prompts
            .iter()
            .filter(|(_, text)| text.contains("Look again."))
            .map(|(session, _)| session.as_str())
            .collect();
        assert_eq!(told, ["s-t1", "w1"]);
    });
}

// it: sleeps a blocked thread whose pane was working and wakes it blocked on its open question
#[test]
fn sleeps_a_blocked_thread_whose_pane_was_working_and_wakes_it_blocked_on_its_open_question() {
    run(async {
        let t = setup();
        t.thread("t1", ThreadState::Blocked, Some("s-t1"));
        t.question("q1", "Which?", "2026-10-17T00:00:00.000Z");
        t.pause(&["s-t1"]).wait().await;
        assert_eq!(t.state("t1"), ThreadState::Sleeping);
        t.storage.set_paused(false).expect("resume");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(t.state("t1"), ThreadState::Blocked);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1 woken: resumed")
        );
    });
}

// it: leaves untouched what the pause did not interrupt: another thread, a session of no thread, an unknown id, a stale or closed session, a sleeping thread
#[test]
fn leaves_untouched_what_the_pause_did_not_interrupt() {
    run(async {
        let t = setup();
        t.working("t1");
        t.working("t2");
        t.thread("t3", ThreadState::Working, Some("s-old"));
        t.panes.session("s-new", Some("t3"));
        t.storage
            .set_thread_state(
                "t3",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-new".into()),
                    error: None,
                },
            )
            .expect("state");
        t.thread("t4", ThreadState::Sleeping, Some("s-t4"));
        t.working("t5");
        t.storage
            .end_session(
                "s-t5",
                &SessionEnd {
                    outcome: SessionOutcome::Gone,
                    exit_code: None,
                    tokens: None,
                },
            )
            .expect("end");
        t.panes.session("s-none", None);
        t.pause(&["s-none", "nope", "s-old", "s-t4", "s-t5", "s-t2"])
            .wait()
            .await;
        assert_eq!(t.ended(), vec!["s-t2"]);
        assert_eq!(t.state("t1"), ThreadState::Working);
        assert_eq!(t.state("t3"), ThreadState::Working);
        assert_eq!(t.state("t4"), ThreadState::Sleeping);
        assert_eq!(t.state("t5"), ThreadState::Working);
        for id in ["t1", "t3", "t4", "t5"] {
            assert_eq!(t.wakes(id), 0, "{id}");
        }
        assert_eq!(
            t.log(),
            vec!["thread t2 sleeping: interrupted by the pause"]
        );
    });
}

// it: keeps a thread busy in another step awake, logged once in a row, and logs again after the pause sleep cleared it
#[test]
fn keeps_a_thread_busy_in_another_step_awake_logged_once_in_a_row() {
    run(async {
        let t = setup();
        t.working("t1");
        t.question("q1", "Which?", "2026-10-17T00:00:00.000Z");
        t.storage
            .answer_question(
                "q1",
                &QuestionAnswer {
                    key: None,
                    text: Some("this".into()),
                    at: "2026-10-17T00:00:01.000Z".into(),
                },
            )
            .expect("answer");
        let gate = Done::new();
        *t.panes.prompted.borrow_mut() = Some(gate.clone());
        let question = t.storage.question("q1").expect("read").expect("question");
        t.threads.answered("t1", &question).expect("answered");
        wait_for(|| t.panes.prompts.borrow().len() == 1, 5000).await;
        t.pause(&["s-t1"]).wait().await;
        t.pause(&["s-t1"]).wait().await;
        assert_eq!(t.log(), vec![BUSY]);
        assert_eq!(t.state("t1"), ThreadState::Working);
        gate.finish();
        *t.panes.prompted.borrow_mut() = None;
        wait_for(|| t.storage.delivered("q1").expect("delivered"), 5000).await;
        t.pause(&["s-t1"]).wait().await;
        assert_eq!(t.state("t1"), ThreadState::Sleeping);
        t.storage.set_paused(false).expect("resume");
        t.threads.sweep().await.expect("sweep");
        let gate = Done::new();
        *t.panes.prompted.borrow_mut() = Some(gate.clone());
        t.storage.set_paused(true).expect("pause");
        t.question("q2", "And?", "2026-10-17T00:00:02.000Z");
        t.storage
            .answer_question(
                "q2",
                &QuestionAnswer {
                    key: None,
                    text: Some("that".into()),
                    at: "2026-10-17T00:00:03.000Z".into(),
                },
            )
            .expect("answer");
        let second = t.storage.question("q2").expect("read").expect("question");
        t.storage.set_paused(false).expect("resume");
        t.threads.answered("t1", &second).expect("answered");
        wait_for(|| t.panes.prompts.borrow().len() == 3, 5000).await;
        t.pause(&["w1"]).wait().await;
        assert_eq!(t.log().iter().filter(|line| *line == BUSY).count(), 2);
        gate.finish();
        t.threads.stop().await;
    });
}

// it: gives a repeated pause during the first one's close one sleep and one wake, silently
#[test]
fn gives_a_repeated_pause_during_the_first_ones_close_one_sleep_and_one_wake_silently() {
    run(async {
        let t = setup();
        t.working("t1");
        let gate = Done::new();
        t.panes
            .end_replies
            .borrow_mut()
            .push_back(EndReply::Gate(gate.clone()));
        let first = t.pause(&["s-t1"]);
        wait_for(|| t.ended().len() == 1, 5000).await;
        t.pause(&["s-t1"]).wait().await;
        gate.finish();
        first.wait().await;
        assert_eq!(t.ended(), vec!["s-t1"]);
        assert_eq!(
            t.log(),
            vec!["thread t1 sleeping: interrupted by the pause"]
        );
        assert_eq!(t.wakes("t1"), 1);
    });
}

// it: keeps a thread whose session it cannot close as it is, and sleeps one whose failed close ended the session
#[test]
fn keeps_a_thread_whose_session_it_cannot_close_as_it_is_and_sleeps_one_whose_failed_close_ended_it()
 {
    run(async {
        let t = setup();
        t.working("t1");
        t.working("t2");
        {
            let mut replies = t.panes.end_replies.borrow_mut();
            replies.push_back(EndReply::Fail(CallError::other("herdr down")));
            replies.push_back(EndReply::FailEnded(CallError::other("workspace gone")));
        }
        t.pause(&["s-t1", "s-t2"]).wait().await;
        assert_eq!(t.state("t1"), ThreadState::Working);
        assert_eq!(t.wakes("t1"), 0);
        assert_eq!(t.state("t2"), ThreadState::Sleeping);
        assert_eq!(
            t.log(),
            vec![
                "thread t1: cannot close its session after the pause: herdr down",
                "thread t2 sleeping: interrupted by the pause",
            ]
        );
        t.panes
            .end_replies
            .borrow_mut()
            .push_back(EndReply::Fail(CallError::other("herdr down")));
        t.pause(&["s-t1"]).wait().await;
        assert_eq!(t.log().len(), 2);
    });
}

// it: closes the pane and leaves a thread that left working or blocked during the close as it is, unlogged
#[test]
fn closes_the_pane_and_leaves_a_thread_that_left_working_during_the_close_unlogged() {
    run(async {
        let t = setup();
        t.working("t1");
        let gate = Done::new();
        t.panes
            .end_replies
            .borrow_mut()
            .push_back(EndReply::Gate(gate.clone()));
        let pausing = t.pause(&["s-t1"]);
        wait_for(|| t.ended().len() == 1, 5000).await;
        t.storage
            .set_thread_state(
                "t1",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("gone".into()),
                },
            )
            .expect("fail");
        gate.finish();
        pausing.wait().await;
        assert_eq!(t.state("t1"), ThreadState::Failed);
        assert_eq!(t.wakes("t1"), 0);
        assert!(t.log().is_empty());
    });
}

// it: never rejects: a storage error is fatal, another is logged, and stop awaits a chain whose ids are still coming
#[test]
fn never_rejects_a_storage_error_is_fatal_and_stop_awaits_a_chain_whose_ids_are_still_coming() {
    run(async {
        let t = setup();
        t.working("t1");
        let error = fixtures::storage_error();
        let message = error.message().to_string();
        t.panes
            .end_replies
            .borrow_mut()
            .push_back(EndReply::Fail(error));
        t.pause(&["s-t1"]).wait().await;
        assert_eq!(*t.fatal.borrow(), vec![message]);
        // The TS passes `Promise.reject(new Error("no herdr"))` and expects the
        // log line `threads: no herdr`; `interrupted` takes an infallible
        // future in Rust (`Panes::interrupt` cannot fail), so that case has
        // no counterpart.
        let (send, receive) = tokio::sync::oneshot::channel::<Vec<String>>();
        let _chain = t
            .threads
            .interrupted(async move { receive.await.unwrap_or_default() });
        let stopped = Rc::new(Cell::new(false));
        let stopping = {
            let threads = Rc::clone(&t.threads);
            let stopped = Rc::clone(&stopped);
            tokio::task::spawn_local(async move {
                threads.stop().await;
                stopped.set(true);
            })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!stopped.get());
        send.send(vec!["s-t1".to_string()]).expect("send");
        stopping.await.expect("stop");
        assert_eq!(t.state("t1"), ThreadState::Sleeping);
    });
}

struct Rig {
    fake: platform::FakeHerdr,
    setup: Setup,
    lines: Rc<RefCell<Vec<String>>>,
    _harness_dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let fake = fake_herdr();
    let harness_dir = temp_dir();
    let harness = install_fake_harness(harness_dir.path());
    let herdr = fixtures::bound_herdr(&fake.binary, &fake.dir);
    let project_dir = support::keep_dir();
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node_path().display(),
            herdr.display(),
            harness.display()
        )),
        agents: None,
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {project_dir}\nthreadHarness:\n  kind: claude"
            )),
        )]),
    });
    Rig {
        fake,
        setup: Setup::with_fleet(fleet),
        lines: Rc::default(),
        _harness_dir: harness_dir,
    }
}

impl Rig {
    fn options(&self) -> fleet::daemon::daemon::DaemonOptions {
        let mut options = self.setup.options();
        let lines = Rc::clone(&self.lines);
        options.log = Some(self.setup.log_sink(move |line: &str| {
            lines.borrow_mut().push(line.to_string());
        }));
        options.thread_sweep_ms = Some(50);
        options
    }

    async fn call(&self, body: Value) -> Value {
        let socket = self.setup.socket();
        tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, 30_000))
            .await
            .expect("join")
            .expect("request")
    }

    fn logged(&self, line: &str) -> bool {
        self.lines.borrow().iter().any(|logged| logged == line)
    }

    fn working(&self) -> bool {
        std::fs::read_to_string(self.fake.dir.join("w1_p1").join("agent.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|agent| agent["status"] == "working")
    }

    async fn start_thread(&self) -> String {
        let started = self
            .call(json!({
                "method": "thread-start",
                "params": { "project": "p1", "slug": "login", "task": "count slowly" }
            }))
            .await;
        started["result"]["thread"]
            .as_str()
            .expect("thread")
            .to_string()
    }
}

// it: sleeps a working thread at the pause with its workspace closed, and wakes it at resume in a fresh pane
#[test]
fn sleeps_a_working_thread_at_the_pause_with_its_workspace_closed_and_wakes_it_at_resume() {
    run(async {
        let rig = rig();
        let daemon = start_daemon(rig.options()).await.expect("start");
        let id = rig.start_thread().await;
        wait_for(|| rig.working(), 20_000).await;
        rig.call(json!({ "method": "pause" })).await;
        let sleeping = format!("thread {id} sleeping: interrupted by the pause");
        wait_for(|| rig.logged(&sleeping), 20_000).await;
        assert!(
            rig.fake
                .calls()
                .iter()
                .any(|call| call.first().map(String::as_str) == Some("workspace")
                    && call.get(1).map(String::as_str) == Some("close"))
        );
        rig.call(json!({ "method": "resume" })).await;
        let woken = format!("thread {id} woken: resumed");
        wait_for(|| rig.logged(&woken), 20_000).await;
        let calls = rig.fake.calls();
        let starts = calls
            .iter()
            .filter(|call| {
                call.first().map(String::as_str) == Some("agent")
                    && call.get(1).map(String::as_str) == Some("start")
            })
            .count();
        assert_eq!(starts, 2);
        let wake = calls
            .iter()
            .filter(|call| {
                call.first().map(String::as_str) == Some("agent")
                    && call.get(1).map(String::as_str) == Some("prompt")
            })
            .map(|call| call.get(3).cloned().unwrap_or_default())
            .find(|text| text.contains("You are woken for:"))
            .expect("wake prompt");
        assert!(wake.contains(&format!("You are woken for:\n- {EVENT}\n")));
        daemon.stop().await.expect("stop");
    });
}

// it: sleeps a thread still working when a daemon starts while the fleet is paused
#[test]
fn sleeps_a_thread_still_working_when_a_daemon_starts_while_the_fleet_is_paused() {
    run(async {
        let rig = rig();
        let first = start_daemon(rig.options()).await.expect("start");
        let id = rig.start_thread().await;
        wait_for(|| rig.working(), 20_000).await;
        first.stop().await.expect("stop");
        let storage =
            open_storage(rig.setup.data_dir().join("fleet.sqlite")).expect("open storage");
        storage.set_paused(true).expect("pause");
        storage.close().expect("close");
        let second = start_daemon(rig.options()).await.expect("start");
        let sleeping = format!("thread {id} sleeping: interrupted by the pause");
        wait_for(|| rig.logged(&sleeping), 20_000).await;
        second.stop().await.expect("stop");
    });
}
