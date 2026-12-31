mod common;

use common::database::open_storage;
use common::temp_dir;
use fleet::config::schema::FleetSpec;
use fleet::daemon::asks::{Asks, AsksOptions, create_asks};
use fleet::daemon::exchange::{
    Actor, INTERLOCUTOR, actor, desktop_method_refusal, owner_or_exchange, owner_or_pane,
    owner_or_session, owner_or_slack_chief,
};
use fleet::daemon::routing::trusted_reader;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewThread, PaneFields, SessionEnd, SessionOutcome, SlackInboxKind, SlackInboxRow,
    SlackInboxState, Storage, ThreadFields, ThreadKind, ThreadState,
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
    let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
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
    for (id, expected) in [
        ("t1", "cannot target your own thread"),
        ("t3", "same mission"),
        ("absent", "same mission"),
    ] {
        data["dependencies"][0]["target"] = json!(id);
        let err = asks.report_work("s-t1", Some(&data)).unwrap_err();
        assert!(
            err.message().starts_with("Invalid activity report:")
                && err.message().contains(expected),
            "{id}: {}",
            err.message()
        );
    }
    data["dependencies"] = json!([]);
    data["success"] =
        json!({"reference":"run-2","label":"Export","revision":"rev","completed":i64::MAX});
    let future_err = asks.report_work("s-t1", Some(&data)).unwrap_err();
    assert!(
        future_err.message().contains("success completed"),
        "{}",
        future_err.message()
    );
    data["success"]["completed"] = json!(1);
    let old_err = asks.report_work("s-t1", Some(&data)).unwrap_err();
    assert!(
        old_err.message().contains("success completed"),
        "{}",
        old_err.message()
    );
    data["success"]["completed"] = json!(fleet::time::now_ms());
    asks.report_work("s-t1", Some(&data)).unwrap();
    let bad_phase = asks
        .report_work(
            "s-t1",
            Some(&json!({"phase":"unknown","nextStep":"x","dependencies":[]})),
        )
        .unwrap_err();
    assert!(
        bad_phase.message().contains("phase must be one of"),
        "{}",
        bad_phase.message()
    );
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

#[test]
fn say_allows_only_owner_chief_pane_and_direct_owner_slack_oneshot() {
    let t = setup();
    let check = |caller: &Caller, inspection: bool| {
        owner_or_slack_chief(
            &t.storage,
            caller,
            |_| inspection,
            "say",
            "may post to Slack",
        )
        .is_ok()
    };
    let sess = |id: &str| Caller::Session {
        session_id: id.into(),
    };

    // Allowed: owner terminal.
    assert!(check(&Caller::Owner, false));
    // Refused: unverified caller.
    assert!(!check(
        &Caller::Unknown {
            reason: "late".into()
        },
        false
    ));

    // Allowed: chief open exchange pane.
    t.session("chief-pane", true, Some(INTERLOCUTOR), None);
    assert!(check(&sess("chief-pane"), false));

    // Seed Slack inbox rows for direct owner DM, mention, viewed-channel DM,
    // and direct owner follow-ups in threads started by command/offer or command/review.
    for (channel, ts, thread_ts, kind, target) in [
        ("D0OWNER", "100.000001", None, SlackInboxKind::Chief, None),
        (
            "C0MENTION",
            "200.000001",
            None,
            SlackInboxKind::Mention,
            None,
        ),
        (
            "D0VIEWED",
            "300.000001",
            None,
            SlackInboxKind::Chief,
            Some("C0TECHPR".to_string()),
        ),
        (
            "D0OFFER",
            "400.000001",
            None,
            SlackInboxKind::Command,
            Some("offer".to_string()),
        ),
        (
            "D0OFFER",
            "400.000002",
            Some("400.000001".to_string()),
            SlackInboxKind::Chief,
            None,
        ),
        (
            "D0REVIEW",
            "500.000001",
            None,
            SlackInboxKind::Command,
            Some("review".to_string()),
        ),
        (
            "D0REVIEW",
            "500.000002",
            Some("500.000001".to_string()),
            SlackInboxKind::Chief,
            None,
        ),
        (
            "C0PUBLIC",
            "600.000002",
            Some("600.000001".to_string()),
            SlackInboxKind::Chief,
            None,
        ),
    ] {
        t.storage
            .insert_slack_inbox(&SlackInboxRow {
                channel: channel.into(),
                ts: ts.into(),
                thread_ts,
                kind,
                target,
                text: "msg".into(),
                state: SlackInboxState::Running,
                created_at: "2026-12-31T00:00:00.000Z".into(),
            })
            .unwrap();
    }

    // Allowed: chief top-level one-shot on owner's own direct Slack message,
    // including threads whose root was a command/offer or command/review row.
    for (id, chain) in [
        ("chief-slack-direct", "slack:D0OWNER:100.000001"),
        ("chief-slack-offer", "slack:D0OFFER:400.000001"),
        ("chief-slack-review", "slack:D0REVIEW:500.000001"),
    ] {
        t.storage
            .begin_session(
                id,
                t.run,
                "claude",
                None,
                Some(INTERLOCUTOR),
                Some(chain),
                Some(&[id.into()]),
            )
            .unwrap();
        assert!(check(&sess(id), false), "{id} must be allowed");
    }
    // Same session flagged as inspection is refused.
    assert!(!check(&sess("chief-slack-direct"), true));

    // Refused: public-channel thread mention routed as chief, mention,
    // viewed-channel DM, non-owner Slack thread, Desktop turn,
    // chief tick, chief ask, nested one-shot, specialists, threads, discussions.
    for (id, agent, chain, stack) in [
        (
            "chief-public-thread",
            Some(INTERLOCUTOR),
            Some("slack:C0PUBLIC:600.000001"),
            vec!["chief-public-thread".into()],
        ),
        (
            "chief-mention",
            Some(INTERLOCUTOR),
            Some("slack:C0MENTION:200.000001"),
            vec!["chief-mention".into()],
        ),
        (
            "chief-viewed",
            Some(INTERLOCUTOR),
            Some("slack:D0VIEWED:300.000001"),
            vec!["chief-viewed".into()],
        ),
        (
            "chief-other-slack",
            Some(INTERLOCUTOR),
            Some("slack:C0OTHER:999.000001"),
            vec!["chief-other-slack".into()],
        ),
        (
            "chief-desktop",
            Some(INTERLOCUTOR),
            Some("desktop:op-1"),
            vec!["chief-desktop".into()],
        ),
        (
            "chief-tick",
            Some(INTERLOCUTOR),
            Some("tick:morning"),
            vec!["chief-tick".into()],
        ),
        (
            "chief-ask",
            Some(INTERLOCUTOR),
            Some("ask:a1"),
            vec!["chief-ask".into()],
        ),
        (
            "chief-nested",
            Some(INTERLOCUTOR),
            Some("slack:D0OWNER:100.000001"),
            vec!["chief-slack-direct".into(), "chief-nested".into()],
        ),
        (
            "specialist-oneshot",
            Some("ops"),
            Some("slack:D0OWNER:100.000001"),
            vec!["specialist-oneshot".into()],
        ),
    ] {
        t.storage
            .begin_session(id, t.run, "claude", None, agent, chain, Some(&stack))
            .unwrap();
        assert!(!check(&sess(id), false), "{id} must be refused");
    }

    // Desktop socket gate also refuses `say` (ADR-0047).
    assert!(
        desktop_method_refusal(&t.storage, "chief-desktop", "say")
            .unwrap()
            .is_some()
    );

    // Refused: specialist pane, coordinator thread, worker thread, discussion thread.
    t.session("specialist-pane", true, Some("ops"), None);
    assert!(!check(&sess("specialist-pane"), false));
    t.thread("coord", None, "s-coord", ThreadState::Working);
    t.thread("worker", Some("coord"), "s-worker", ThreadState::Working);
    assert!(!check(&sess("s-coord"), false));
    assert!(!check(&sess("s-worker"), false));

    t.storage
        .record_thread(&NewThread {
            id: "disc".into(),
            project: "p1".into(),
            slug: "disc".into(),
            repo: None,
            dir: "/w".into(),
            task: "discuss".into(),
            created_by: "owner".into(),
            kind: Some(ThreadKind::Discussion),
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .unwrap();
    t.session("s-disc", true, None, Some("disc"));
    assert!(!check(&sess("s-disc"), false));

    // Ended chief pane and ended direct Slack one-shot are refused.
    let ended = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    t.storage.end_session("chief-pane", &ended).unwrap();
    t.storage.end_session("chief-slack-direct", &ended).unwrap();
    assert!(!check(&sess("chief-pane"), false));
    assert!(!check(&sess("chief-slack-direct"), false));
}
