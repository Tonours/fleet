mod common;

use common::temp_dir;
use fleet::config::schema::{AgentSpec, FleetSpec, HarnessKind, HarnessProfile};
use fleet::daemon::asks::{Asks, AsksOptions, create_asks};
use fleet::daemon::exchange::{
    Actor, INTERLOCUTOR, actor, may_run, owner_or_exchange, owner_or_pane, owner_or_session,
};
use fleet::daemon::routing::trusted_reader;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewThread, PaneFields, SessionEnd, SessionOutcome, Storage, ThreadFields, ThreadState,
};
use serde_json::json;
use std::rc::Rc;

struct T {
    storage: Rc<Storage>,
    run: i64,
    _dir: tempfile::TempDir,
}

fn setup() -> T {
    let dir = temp_dir();
    let storage = Rc::new(Storage::open(dir.path().join("fleet.sqlite")).expect("open"));
    let run = storage.begin_run(1).expect("run").0.id;
    T {
        storage,
        run,
        _dir: dir,
    }
}

impl T {
    fn session(&self, id: &str, pane: bool, agent: Option<&str>, thread: Option<&str>) {
        let fields = PaneFields {
            agent_name: id.into(),
            cwd: "/w".into(),
            thread: thread.map(str::to_string),
        };
        self.storage
            .begin_session(
                id,
                self.run,
                "claude",
                pane.then_some(&fields),
                agent,
                None,
                None,
            )
            .expect("session");
    }

    fn thread(&self, id: &str, parent: Option<&str>, session: &str, state: ThreadState) {
        self.storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: id.into(),
                repo: None,
                dir: "/w".into(),
                task: "do it".into(),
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
        self.session(session, true, None, Some(id));
        self.storage
            .set_thread_state(
                id,
                state,
                &ThreadFields {
                    session_id: Some(session.into()),
                    error: None,
                },
            )
            .expect("state");
    }

    fn acts(&self, session: &str) -> bool {
        let caller = Caller::Session {
            session_id: session.into(),
        };
        actor(&self.storage, &caller, "owner action", "acts as the owner").is_ok()
    }
}

#[test]
fn lets_the_owner_the_chief_of_staff_and_a_top_level_threads_pane_act_as_the_owner() {
    let t = setup();
    assert!(matches!(
        actor(&t.storage, &Caller::Owner, "x", "y"),
        Ok(Actor::Owner)
    ));
    assert!(
        actor(
            &t.storage,
            &Caller::Unknown {
                reason: "test".into()
            },
            "x",
            "y"
        )
        .is_err()
    );
    t.session("exchange", true, Some(INTERLOCUTOR), None);
    t.session("decider", false, Some(INTERLOCUTOR), None);
    t.session("alpha", false, Some("alpha"), None);
    t.session("alpha-pane", true, Some("alpha"), None);
    assert!(t.acts("exchange"));
    assert!(t.acts("decider"));
    assert!(!t.acts("alpha"));
    assert!(!t.acts("alpha-pane"));
    assert!(!t.acts("nobody"));
    t.session("mention", false, None, None);
    assert!(
        !t.acts("mention"),
        "a one-shot with no agent, such as a mention run"
    );

    t.thread("t1", None, "s-t1", ThreadState::Working);
    t.thread("t2", None, "s-t2", ThreadState::Blocked);
    t.thread("w1", Some("t1"), "s-w1", ThreadState::Working);
    t.thread("t3", None, "s-t3", ThreadState::Sleeping);
    assert!(t.acts("s-t1"));
    assert!(t.acts("s-t2"));
    assert!(!t.acts("s-w1"), "a worker never acts as the owner");
    assert!(!t.acts("s-t3"), "a sleeping thread has no live pane");

    t.session("s-old", true, None, Some("t1"));
    assert!(!t.acts("s-old"), "a replaced session");
    let ended = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    t.storage.end_session("decider", &ended).expect("end");
    t.storage.end_session("s-t1", &ended).expect("end");
    assert!(!t.acts("decider"));
    assert!(!t.acts("s-t1"));
}

#[test]
fn trusts_only_the_owner_and_chief_with_owner_wide_reads() {
    let t = setup();
    t.session("exchange", true, Some(INTERLOCUTOR), None);
    t.session("decider", false, Some(INTERLOCUTOR), None);
    t.storage
        .set_specialists([("alpha".to_string(), Vec::new())]);
    t.session("specialist", true, Some("alpha"), None);
    t.thread("t1", None, "coordinator", ThreadState::Working);
    t.thread("w1", Some("t1"), "worker", ThreadState::Working);

    assert!(trusted_reader(&t.storage, &Caller::Owner).expect("owner"));
    for session in ["exchange", "decider"] {
        assert!(
            trusted_reader(
                &t.storage,
                &Caller::Session {
                    session_id: session.into(),
                }
            )
            .expect("chief")
        );
    }
    for session in ["specialist", "coordinator", "worker", "missing"] {
        assert!(
            !trusted_reader(
                &t.storage,
                &Caller::Session {
                    session_id: session.into(),
                }
            )
            .expect("untrusted session"),
            "{session} must not receive owner-wide state"
        );
    }
    assert!(
        !trusted_reader(
            &t.storage,
            &Caller::Unknown {
                reason: "test".into()
            }
        )
        .expect("unknown caller")
    );

    t.storage
        .end_session(
            "exchange",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end chief");
    assert!(
        !trusted_reader(
            &t.storage,
            &Caller::Session {
                session_id: "exchange".into(),
            }
        )
        .expect("ended chief")
    );
}

#[test]
fn gives_the_owner_verbs_to_the_owner_and_the_chief_pane_only() {
    let t = setup();
    let gives = |session: &str| {
        let caller = Caller::Session {
            session_id: session.into(),
        };
        owner_or_pane(&t.storage, &caller, "thread prune").expect("lookup")
            && owner_or_exchange(&t.storage, &caller, "thread prune", "prunes threads").is_ok()
    };
    assert!(owner_or_pane(&t.storage, &Caller::Owner, "x").expect("owner"));
    assert!(
        !owner_or_pane(&t.storage, &Caller::Unknown { reason: "t".into() }, "x").expect("unknown")
    );
    t.session("exchange", true, Some(INTERLOCUTOR), None);
    t.session("decider", false, Some(INTERLOCUTOR), None);
    t.session("alpha-pane", true, Some("alpha"), None);
    t.storage
        .set_specialists([("alpha".to_string(), Vec::new())]);
    t.thread("t1", None, "s-t1", ThreadState::Working);
    t.thread("w1", Some("t1"), "s-w1", ThreadState::Working);
    assert!(gives("exchange"));
    assert!(!gives("decider"), "a chief one-shot");
    assert!(!gives("alpha-pane"), "a specialist");
    assert!(!gives("s-t1"), "a coordinator");
    assert!(!gives("s-w1"), "a worker");
    assert!(!gives("nobody"));
    let ended = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    t.storage.end_session("exchange", &ended).expect("end");
    assert!(!gives("exchange"));
}

#[test]
fn lets_the_owner_and_any_open_session_react() {
    let t = setup();
    let reacts = |session: &str| {
        let caller = Caller::Session {
            session_id: session.into(),
        };
        owner_or_session(&t.storage, &caller, "react").is_ok()
    };
    assert!(owner_or_session(&t.storage, &Caller::Owner, "react").is_ok());
    let unknown = owner_or_session(&t.storage, &Caller::Unknown { reason: "t".into() }, "react");
    assert!(unknown.is_err_and(|error| error.message().contains("cannot verify")));
    t.session("exchange", true, Some(INTERLOCUTOR), None);
    t.session("decider", false, Some(INTERLOCUTOR), None);
    t.session("alpha-pane", true, Some("alpha"), None);
    t.session("mention", false, None, None);
    t.thread("t1", None, "s-t1", ThreadState::Working);
    t.thread("w1", Some("t1"), "s-w1", ThreadState::Working);
    for session in [
        "exchange",
        "decider",
        "alpha-pane",
        "mention",
        "s-t1",
        "s-w1",
    ] {
        assert!(reacts(session), "{session}");
    }
    assert!(!reacts("nobody"));
    let ended = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    t.storage.end_session("s-w1", &ended).expect("end");
    assert!(!reacts("s-w1"), "an ended session");
}

#[test]
fn opens_the_read_views_to_open_sessions_and_keeps_config_show_trusted() {
    let t = setup();
    t.session("alpha-pane", true, Some("alpha"), None);
    t.session("exchange", true, Some(INTERLOCUTOR), None);
    let open = Caller::Session {
        session_id: "alpha-pane".into(),
    };
    let unknown = Caller::Unknown { reason: "t".into() };
    let ended = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    for view in [
        "board",
        "series",
        "metrics",
        "timeline",
        "desktop-snapshot",
        "desktop-feed",
        "desktop-reviews",
        "day",
        "schedule-list",
    ] {
        assert!(owner_or_session(&t.storage, &Caller::Owner, view).is_ok());
        assert!(owner_or_session(&t.storage, &open, view).is_ok(), "{view}");
        let refused = owner_or_session(&t.storage, &unknown, view);
        assert!(refused.is_err_and(|error| error.message().contains(view)));
    }
    assert!(!trusted_reader(&t.storage, &open).expect("open session"));
    let chief = Caller::Session {
        session_id: "exchange".into(),
    };
    assert!(trusted_reader(&t.storage, &chief).expect("chief"));
    t.storage.end_session("alpha-pane", &ended).expect("end");
    let gone = owner_or_session(&t.storage, &open, "series");
    assert!(gone.is_err_and(|error| error.message().contains("open fleet session")));
}

fn asks_of(t: &T) -> Rc<Asks> {
    let fleet = FleetSpec {
        timezone: "Europe/Paris".into(),
        agents: Vec::new(),
        projects: Vec::new().into(),
    };
    create_asks(AsksOptions::new(Rc::clone(&t.storage), fleet))
}

#[test]
fn accepts_a_progress_note_only_from_the_open_session_of_the_thread_it_writes_to() {
    let t = setup();
    let asks = asks_of(&t);
    t.thread("t1", None, "s-t1", ThreadState::Working);
    t.thread("t2", None, "s-t2", ThreadState::Blocked);
    t.thread("t3", None, "s-t3", ThreadState::Sleeping);
    t.session("alpha-pane", true, Some("alpha"), None);
    t.session("one-shot", false, None, None);
    let note = |session: &str, text: &str| asks.note(session, Some(&json!({ "text": text })));
    let kept = |id: &str| t.storage.thread(id).expect("thread").expect("row").note;

    note("s-t1", "review  round\n1").expect("own thread");
    assert_eq!(kept("t1").as_deref(), Some("review round 1"));
    assert_eq!(kept("t2"), None, "another thread's note is untouched");
    note("s-t2", "waiting on the owner").expect("a blocked thread");
    assert_eq!(kept("t1").as_deref(), Some("review round 1"));
    assert_eq!(kept("t2").as_deref(), Some("waiting on the owner"));

    t.session("s-old", true, None, Some("t1"));
    for session in ["s-old", "s-t3", "alpha-pane", "one-shot", "nobody"] {
        let refused = note(session, "hijack").expect_err(session);
        assert_eq!(
            refused.message(),
            format!("note refused: session {session} is not the open session of a thread")
        );
    }
    assert_eq!(kept("t1").as_deref(), Some("review round 1"));
    assert_eq!(kept("t3"), None);

    let ended = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    t.storage.end_session("s-t1", &ended).expect("end");
    note("s-t1", "late").expect_err("an ended session");
    assert_eq!(kept("t1").as_deref(), Some("review round 1"));
}

#[test]
fn bounds_a_progress_note_and_clears_it() {
    let t = setup();
    let asks = asks_of(&t);
    t.thread("t1", None, "s-t1", ThreadState::Working);
    let kept = || t.storage.thread("t1").expect("thread").expect("row");
    let exact = "é".repeat(200);
    asks.note("s-t1", Some(&json!({ "text": exact })))
        .expect("200 characters");
    assert_eq!(kept().note.as_deref(), Some(exact.as_str()));
    assert!(kept().note_at.is_some());
    for (params, why) in [
        (json!({ "text": "é".repeat(201) }), "at most 200 characters"),
        (json!({ "text": " \n\t " }), "cannot be empty"),
        (json!({}), "text must be a string"),
        (json!({ "text": "x", "clear": true }), "not both"),
    ] {
        let error = asks.note("s-t1", Some(&params)).expect_err(why);
        assert!(error.message().contains(why), "{}", error.message());
    }
    assert_eq!(
        kept().note.as_deref(),
        Some(exact.as_str()),
        "a refusal keeps the note"
    );
    asks.note("s-t1", Some(&json!({ "clear": true })))
        .expect("clear");
    assert_eq!((kept().note, kept().note_at), (None, None));
}

#[test]
fn work_reports_only_link_live_members_of_the_same_mission() {
    let t = setup();
    let asks = asks_of(&t);
    t.thread("t1", None, "s-t1", ThreadState::Working);
    t.thread("t2", Some("t1"), "s-t2", ThreadState::Blocked);
    t.thread("t3", None, "s-t3", ThreadState::Working);
    t.session("old", true, None, Some("t1"));
    let mut data = json!({"phase":"code","nextStep":"Run tests","dependencies":[
        {"kind":"agent","target":"t2","reason":"Confirm exports"}]});
    asks.report_work("s-t1", Some(&data)).unwrap();
    assert!(asks.report_work("old", Some(&data)).is_err());
    for id in ["t1", "t3", "absent"] {
        data["dependencies"][0]["target"] = json!(id);
        assert!(asks.report_work("s-t1", Some(&data)).is_err());
    }
    data["dependencies"] = json!([]);
    data["success"] =
        json!({"reference":"run-2","label":"Export","revision":"rev","completed":i64::MAX});
    assert!(asks.report_work("s-t1", Some(&data)).is_err());
    data["success"]["completed"] = json!(1);
    assert!(asks.report_work("s-t1", Some(&data)).is_err());
    data["success"]["completed"] = json!(fleet::time::now_ms());
    asks.report_work("s-t1", Some(&data)).unwrap();
}

#[test]
fn report_waits_use_the_question_id_and_do_not_discard_success_for_finished_workers() {
    use fleet::storage::db::{NewQuestion, QuestionFrom};
    let t = setup();
    let asks = asks_of(&t);
    t.thread("t1", None, "s-t1", ThreadState::Working);
    t.thread("t2", Some("t1"), "s-t2", ThreadState::Working);
    t.storage
        .record_question(&NewQuestion {
            id: "q".into(),
            from: QuestionFrom::Thread("t1".into()),
            project: Some("p1".into()),
            chain: "a".into(),
            digest: "d".into(),
            session_id: Some("s-t1".into()),
            text: "Release?".into(),
            options: vec![],
            created_at: fleet::time::iso_string(fleet::time::now_ms()),
        })
        .unwrap();
    let owner = json!({"phase":"waiting","nextStep":"Run tests","dependencies":[{"kind":"owner","target":"q","reason":"Release?"}]});
    assert!(asks.report_work("s-t2", Some(&owner)).is_err());
    asks.report_work("s-t1", Some(&owner)).unwrap();
    t.storage.withdraw_question("q").unwrap();
    t.storage
        .set_thread_state(
            "t2",
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: Some("test".into()),
            },
        )
        .unwrap();
    let update = json!({"phase":"code","nextStep":"Run tests","dependencies":[{"kind":"agent","target":"t2","reason":"Check"}],
        "success":{"reference":"run-2","label":"Export","revision":"rev","completed":fleet::time::now_ms()}});
    asks.report_work("s-t1", Some(&update)).unwrap();
}

// it: finds a command runnable for a session unless its agent's allow list leaves it out
#[test]
fn a_session_may_run_what_its_agents_allow_list_admits() {
    let t = setup();
    let agent = |name: &str, allow: &[&str]| AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: name.into(),
        role: name.into(),
        harness: HarnessProfile {
            kind: HarnessKind::Pi,
            model: None,
            args: None,
            context_limit: None,
        },
        project: None,
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: Vec::new(),
        allow: allow.iter().map(ToString::to_string).collect(),
    };
    let agents = [
        agent("open", &[]),
        agent("listed", &["Bash(fleet context:*)"]),
        agent("limited", &["Bash(fleet status:*)"]),
    ];
    for name in ["open", "listed", "limited", "removed"] {
        t.session(name, false, Some(name), None);
    }
    t.session("worker", true, None, None);
    for (id, agent) in [
        ("pi-open", Some("open")),
        ("pi-listed", Some("listed")),
        ("pi-worker", None),
    ] {
        t.storage
            .begin_session(id, t.run, "pi", None, agent, None, None)
            .expect("session");
    }
    for (session, expected) in [
        ("pi-open", false),
        ("pi-listed", true),
        ("pi-worker", false),
        ("open", true),
        ("listed", true),
        ("limited", false),
        ("removed", false),
        ("worker", true),
        ("nobody", false),
    ] {
        assert_eq!(
            may_run(&t.storage, &agents, session, "fleet context").expect("read"),
            expected,
            "{session}"
        );
    }
}
