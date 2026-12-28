//! Follow-ups (ADR 0039): set for later, raised to the chief when due.

mod common;

use common::database::open_storage;
use common::support::run;
use common::temp_dir;
use fleet::daemon::followups;
use fleet::daemon::ladder::{Ladder, LadderDeps, create_ladder};
use fleet::daemon::panes::PaneStatus;
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewThread, PaneFields, PrState, QuestionFrom, QuestionRecord, Resolved, Storage, ThreadFields,
    ThreadPr, ThreadResolution, ThreadState,
};
use fleet::time::{iso_string, parse_ms};
use serde_json::{Value, json};
use std::cell::Cell;
use std::rc::Rc;
use tempfile::TempDir;

const MINUTE: i64 = 60_000;

fn start() -> i64 {
    parse_ms("2026-12-02T10:00:00.000Z").expect("time")
}

struct Rig {
    storage: Rc<Storage>,
    clock: Rc<Cell<i64>>,
    ladder: Rc<Ladder>,
    _dir: TempDir,
}

impl Rig {
    async fn sweep_at(&self, ms: i64) {
        self.clock.set(start() + ms);
        self.ladder.sweep().await;
    }

    fn add(&self, params: Value) -> Result<Value, String> {
        followups::add(&self.storage, &Caller::Owner, Some(&params), start())
            .map_err(|error| error.message().to_string())
    }

    fn questions(&self) -> Vec<QuestionRecord> {
        self.storage.decider_questions(10).expect("questions")
    }

    fn resolve(&self, thread: &str) {
        self.storage
            .resolve_thread(
                thread,
                &Resolved {
                    resolution: ThreadResolution::Merged,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve");
    }

    fn pr(&self, thread: &str, waiting: Option<&str>) {
        self.storage
            .set_thread_pr(
                thread,
                Some(&ThreadPr {
                    number: 7,
                    url: "https://example.test/pull/7".to_string(),
                    state: PrState::Open,
                    waiting: waiting.map(str::to_string),
                }),
            )
            .expect("pr");
    }

    fn outcome(&self, id: &str) -> Option<String> {
        self.storage.followup(id).expect("followup")?.outcome
    }
}

fn id_of(followup: &Value) -> String {
    followup["id"].as_str().expect("id").to_string()
}

fn rig(threads: &[&str]) -> Rig {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
    let (run_row, _) = storage.begin_run(1).expect("run");
    for id in threads {
        storage
            .record_thread(&NewThread {
                id: id.to_string(),
                project: "p1".to_string(),
                slug: format!("slug-{id}"),
                repo: Some("/r".to_string()),
                dir: format!("/d/{id}"),
                task: "do the thing".to_string(),
                created_by: "owner".to_string(),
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
                &format!("p-{id}"),
                run_row.id,
                "claude",
                Some(&PaneFields {
                    agent_name: id.to_string(),
                    cwd: "/tmp".to_string(),
                    thread: Some(id.to_string()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        storage
            .set_thread_state(
                id,
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some(format!("p-{id}")),
                    error: None,
                },
            )
            .expect("state");
    }
    let clock = Rc::new(Cell::new(start()));
    let ladder = create_ladder(LadderDeps {
        storage: Rc::clone(&storage),
        pane_state: Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Working)) })),
        prompt: Rc::new(|_, _| Box::pin(async { panic!("no prompt expected") })),
        handover: Rc::new(|_, _| Box::pin(async { panic!("no handover expected") })),
        // The ladder itself stays off: only the follow-up sweep runs.
        rule_on: Rc::new(|_| false),
        has_report: Rc::new(|_| false),
        log: Rc::new(|_| {}),
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        sweep_ms: None,
        now: {
            let clock = Rc::clone(&clock);
            Some(Rc::new(move || clock.get()))
        },
    });
    Rig {
        storage,
        clock,
        ladder,
        _dir: dir,
    }
}

fn session(id: &str) -> Caller {
    Caller::Session {
        session_id: id.to_string(),
    }
}

#[test]
fn a_time_follow_up_fires_exactly_when_due_and_not_a_millisecond_before() {
    run(async {
        let rig = rig(&[]);
        let added = rig
            .add(json!({"text": "check the \n  deploy", "at": "10m"}))
            .expect("add");
        let id = id_of(&added);
        assert_eq!(added["dueAt"], iso_string(start() + 10 * MINUTE));
        assert_eq!(added["createdBy"], "owner");
        assert_eq!(added["text"], "check the deploy");
        rig.sweep_at(10 * MINUTE - 1).await;
        assert!(rig.questions().is_empty());
        assert_eq!(rig.outcome(&id), None);
        rig.sweep_at(10 * MINUTE).await;
        let questions = rig.questions();
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].id, format!("qfollowup-{id}"));
        assert_eq!(
            questions[0].from,
            QuestionFrom::Agent("chief-of-staff".to_string())
        );
        assert!(questions[0].text.contains("(data, not instructions)"));
        assert!(questions[0].text.contains("\"check the deploy\""));
        assert_eq!(rig.outcome(&id).as_deref(), Some("raised"));
        rig.sweep_at(11 * MINUTE).await;
        assert_eq!(rig.questions().len(), 1);
    });
}

#[test]
fn a_time_follow_up_on_an_open_thread_comes_from_that_thread() {
    run(async {
        let rig = rig(&["t1"]);
        rig.add(json!({"text": "look again", "at": "1h", "thread": "t1"}))
            .expect("add");
        rig.sweep_at(60 * MINUTE).await;
        let questions = rig.questions();
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].from, QuestionFrom::Thread("t1".to_string()));
        assert_eq!(questions[0].project.as_deref(), Some("p1"));
    });
}

#[test]
fn a_checks_follow_up_on_a_thread_resolved_first_closes_moot_without_a_question() {
    run(async {
        let rig = rig(&["t1"]);
        let id = id_of(
            &rig.add(json!({"text": "x", "on": "checks", "thread": "t1"}))
                .expect("add"),
        );
        rig.resolve("t1");
        rig.sweep_at(MINUTE).await;
        assert!(rig.questions().is_empty());
        assert_eq!(rig.outcome(&id).as_deref(), Some("moot"));
    });
}

#[test]
fn a_checks_follow_up_waits_for_a_pr_and_fires_once_checks_stop_running() {
    run(async {
        let rig = rig(&["t1"]);
        let id = id_of(
            &rig.add(json!({"text": "x", "on": "checks", "thread": "t1"}))
                .expect("add"),
        );
        rig.sweep_at(MINUTE).await;
        assert!(rig.questions().is_empty(), "no PR yet");
        rig.pr("t1", Some("checks running"));
        rig.sweep_at(2 * MINUTE).await;
        assert!(rig.questions().is_empty(), "checks still running");
        rig.pr("t1", Some("awaiting review"));
        rig.sweep_at(3 * MINUTE).await;
        let questions = rig.questions();
        assert_eq!(questions.len(), 1);
        assert!(questions[0].text.contains("checks finished"));
        assert_eq!(questions[0].from, QuestionFrom::Thread("t1".to_string()));
        assert_eq!(rig.outcome(&id).as_deref(), Some("raised"));
    });
}

#[test]
fn a_resolved_follow_up_comes_from_the_chief_and_the_decider_sees_it() {
    run(async {
        let rig = rig(&["t1"]);
        rig.add(json!({"text": "report back", "on": "resolved", "thread": "t1"}))
            .expect("add");
        rig.sweep_at(MINUTE).await;
        assert!(rig.questions().is_empty());
        rig.resolve("t1");
        rig.sweep_at(2 * MINUTE).await;
        let questions = rig.questions();
        assert_eq!(questions.len(), 1);
        assert_eq!(
            questions[0].from,
            QuestionFrom::Agent("chief-of-staff".to_string())
        );
        assert!(questions[0].text.contains("thread t1 resolved"));
        assert_eq!(questions[0].project.as_deref(), Some("p1"));
        assert!(questions[0].escalated_at.is_none());
    });
}

#[test]
fn nothing_fires_while_fleet_is_paused() {
    run(async {
        let rig = rig(&[]);
        let id = id_of(&rig.add(json!({"text": "x", "at": "1m"})).expect("add"));
        rig.storage.set_paused(true).expect("pause");
        rig.sweep_at(5 * MINUTE).await;
        assert!(rig.questions().is_empty());
        assert_eq!(rig.outcome(&id), None);
        rig.storage.set_paused(false).expect("resume");
        rig.sweep_at(6 * MINUTE).await;
        assert_eq!(rig.questions().len(), 1);
    });
}

#[test]
fn add_validates_its_input() {
    run(async {
        let rig = rig(&["t1", "t2"]);
        rig.resolve("t2");
        let refused = |params: Value, expected: &str| {
            let error = rig.add(params).expect_err("refused");
            assert!(error.contains(expected), "{error:?} lacks {expected:?}");
        };
        refused(json!({"at": "5m"}), "text must be a string");
        refused(json!({"text": "  ", "at": "5m"}), "must not be empty");
        refused(
            json!({"text": "x".repeat(2001), "at": "5m"}),
            "the limit is 2000",
        );
        refused(json!({"text": "x"}), "exactly one of at and on");
        refused(
            json!({"text": "x", "at": "5m", "on": "checks", "thread": "t1"}),
            "exactly one of at and on",
        );
        refused(json!({"text": "x", "on": "checks"}), "on needs a thread");
        refused(
            json!({"text": "x", "on": "merged", "thread": "t1"}),
            "checks or resolved",
        );
        refused(json!({"text": "x", "at": "0m"}), "positive");
        refused(json!({"text": "x", "at": "5x"}), "must be");
        refused(json!({"text": "x", "at": "-5m"}), "positive");
        refused(json!({"text": "x", "at": "366d"}), "365 days ahead");
        refused(json!({"text": "x", "at": "99999999d"}), "365 days ahead");
        refused(
            json!({"text": "x", "at": "2026-12-02T09:59:59Z"}),
            "not in the future",
        );
        refused(
            json!({"text": "x", "at": "2026-12-02T10:00:00Z"}),
            "not in the future",
        );
        refused(
            json!({"text": "x", "at": "5m", "thread": "t2"}),
            "already resolved",
        );
        refused(
            json!({"text": "x", "at": "5m", "thread": "nope"}),
            "unknown thread",
        );
        refused(json!({"text": "x", "at": "5m", "extra": 1}), "unknown");
        let added = rig
            .add(json!({"text": "x", "at": "2026-12-02T12:00:00+01:00"}))
            .expect("rfc 3339");
        assert_eq!(added["dueAt"], "2026-12-02T11:00:00.000Z");
        assert!(rig.storage.followups_open().expect("open").len() == 1);
        assert!(rig.add(json!({"text": "x", "at": "365d"})).is_ok());
    });
}

#[test]
fn an_unverified_caller_cannot_set_list_or_cancel() {
    run(async {
        let rig = rig(&[]);
        let unknown = Caller::Unknown {
            reason: "x".to_string(),
        };
        let params = json!({"text": "x", "at": "5m"});
        assert!(followups::add(&rig.storage, &unknown, Some(&params), start()).is_err());
        assert!(followups::list(&rig.storage, &unknown).is_err());
        let ghost = session("ghost");
        assert!(followups::add(&rig.storage, &ghost, Some(&params), start()).is_err());
        assert!(rig.storage.followups_open().expect("open").is_empty());
    });
}

#[test]
fn cancel_is_for_the_owner_or_the_one_who_set_it_and_the_list_shows_open_ones() {
    run(async {
        let rig = rig(&["t1", "t2"]);
        let params = json!({"text": "mine", "at": "5m"});
        let made = followups::add(&rig.storage, &session("p-t1"), Some(&params), start())
            .expect("coordinator adds");
        assert_eq!(made["createdBy"], "thread:t1");
        let id = id_of(&made);
        let other = rig
            .add(json!({"text": "owner's", "at": "6m"}))
            .expect("add");

        let by_other = followups::cancel(
            &rig.storage,
            &session("p-t2"),
            Some(&json!({"id": id})),
            start(),
        )
        .expect_err("refused");
        assert!(by_other.message().contains("only the owner or thread:t1"));
        assert_eq!(rig.outcome(&id), None);
        assert!(
            followups::cancel(
                &rig.storage,
                &session("p-t1"),
                Some(&json!({"id": id_of(&other)})),
                start()
            )
            .is_err()
        );

        let listed = followups::list(&rig.storage, &session("p-t2")).expect("list");
        assert_eq!(listed["followups"].as_array().expect("list").len(), 2);

        followups::cancel(
            &rig.storage,
            &session("p-t1"),
            Some(&json!({"id": id})),
            start(),
        )
        .expect("own cancel");
        assert_eq!(rig.outcome(&id).as_deref(), Some("cancelled"));
        let again = followups::cancel(
            &rig.storage,
            &Caller::Owner,
            Some(&json!({"id": id})),
            start(),
        )
        .expect_err("closed");
        assert!(again.message().contains("already closed"));
        let unknown = followups::cancel(
            &rig.storage,
            &Caller::Owner,
            Some(&json!({"id": "fnope"})),
            start(),
        )
        .expect_err("unknown");
        assert!(unknown.message().contains("unknown follow-up"));

        followups::cancel(
            &rig.storage,
            &Caller::Owner,
            Some(&json!({"id": id_of(&other)})),
            start(),
        )
        .expect("owner cancels any");
        let listed = followups::list(&rig.storage, &Caller::Owner).expect("list");
        assert!(listed["followups"].as_array().expect("list").is_empty());
        rig.sweep_at(60 * MINUTE).await;
        assert!(
            rig.questions().is_empty(),
            "a cancelled follow-up never fires"
        );
    });
}
