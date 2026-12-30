mod common;

use common::database::open_storage;
use common::support::run;
use common::temp_dir;
use fleet::config::schema::{AgentSpec, HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest};
use fleet::daemon::decider::{
    Decider, DeciderDeps, MAX_ITEMS, PROMPT_BUDGET, create_decider, decider_prompt,
};
use fleet::daemon::socket::{CallError, CallResult, LocalFuture};
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::storage::db::{
    NewProposal, NewQuestion, NewThread, ProposalDecision, ProposalStatus, QuestionAnswer,
    QuestionFrom, QuestionOption, QuestionStatus, Resolved, Storage, ThreadFields,
    ThreadResolution, ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

type Act = Rc<dyn Fn(&Storage, &OneShotRequest) -> CallResult<DaemonOneShotResult>>;

struct Rig {
    storage: Rc<Storage>,
    path: PathBuf,
    prompts: Rc<RefCell<Vec<String>>>,
    lines: Rc<RefCell<Vec<String>>>,
    act: Rc<RefCell<Act>>,
    _dir: TempDir,
}

fn chief() -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: "chief-of-staff".into(),
        role: "r".into(),
        harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: Some("m1".into()),
            args: None,
            context_limit: None,
        },
        project: None,
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: Vec::new(),
        allow: Vec::new(),
    }
}

fn ended(outcome: OneShotOutcome) -> CallResult<DaemonOneShotResult> {
    Ok(DaemonOneShotResult::Done {
        result: OneShotResult {
            outcome,
            exit_code: Some(0),
            text: Some("done".into()),
            usage: None,
            error: None,
        },
        session_id: Some("shot".into()),
    })
}

fn rig() -> Rig {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("shot", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    let act: Act = Rc::new(|_, _| ended(OneShotOutcome::Ok));
    Rig {
        storage,
        path,
        prompts: Rc::default(),
        lines: Rc::default(),
        act: Rc::new(RefCell::new(act)),
        _dir: dir,
    }
}

impl Rig {
    fn decider(&self, agent: Option<AgentSpec>) -> Rc<Decider> {
        let storage = Rc::clone(&self.storage);
        let prompts = Rc::clone(&self.prompts);
        let act = Rc::clone(&self.act);
        let lines = Rc::clone(&self.lines);
        create_decider(DeciderDeps {
            storage: Rc::clone(&self.storage),
            agent,
            cwd: "/tmp".into(),
            run_one_shot: Rc::new(
                move |request: OneShotRequest| -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
                    let storage = Rc::clone(&storage);
                    let prompts = Rc::clone(&prompts);
                    let act = Rc::clone(&act);
                    Box::pin(async move {
                        prompts.borrow_mut().push(request.prompt.clone());
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        let act = act.borrow().clone();
                        act(&storage, &request)
                    })
                },
            ),
            log: Rc::new(move |line: &str| lines.borrow_mut().push(line.to_string())),
            on_fatal: Rc::new(|error| panic!("fatal: {error:?}")),
            sweep_ms: None,
            timeout_ms: None,
        })
    }

    fn acts(
        &self,
        act: impl Fn(&Storage, &OneShotRequest) -> CallResult<DaemonOneShotResult> + 'static,
    ) {
        *self.act.borrow_mut() = Rc::new(act);
    }

    fn ask(&self, id: &str, minute: i64) {
        self.storage
            .record_question(&NewQuestion {
                id: id.into(),
                from: QuestionFrom::Agent("alpha".into()),
                project: None,
                chain: id.into(),
                digest: id.into(),
                session_id: None,
                text: format!("May I {id}?"),
                options: vec![
                    QuestionOption {
                        key: "y".into(),
                        label: "yes".into(),
                    },
                    QuestionOption {
                        key: "n".into(),
                        label: "no".into(),
                    },
                ],
                created_at: iso_string(now_ms() - 3_600_000 + minute * 60_000),
            })
            .expect("question");
    }

    fn propose(&self, id: &str, minute: i64, args: serde_json::Value) {
        self.storage
            .record_proposal(&NewProposal {
                id: id.into(),
                agent: "alpha".into(),
                project: None,
                chain: id.into(),
                digest: id.into(),
                session_id: "shot".into(),
                tool: "fake.post".into(),
                args,
                summary: format!("post {id}"),
                preconditions: Vec::new(),
                status: ProposalStatus::Pending,
                created_at: iso_string(now_ms() - 3_600_000 + minute * 60_000),
                expires_at: iso_string(now_ms() + 3_600_000),
                decision: None,
            })
            .expect("proposal");
    }

    fn unknown(&self, id: &str) {
        let db = rusqlite::Connection::open(&self.path).expect("db");
        db.execute(
            "UPDATE proposals SET status = 'unknown' WHERE id = ?1",
            [id],
        )
        .expect("unknown");
    }

    fn kept(&self, id: &str, kept: &str, attempts: i64) {
        self.storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: id.into(),
                repo: Some("/r".into()),
                dir: format!("/d/{id}"),
                task: "do it".into(),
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
        self.storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .expect("working");
        self.storage
            .resolve_thread(
                id,
                &Resolved {
                    resolution: ThreadResolution::Merged,
                    head: None,
                    kept: Some(kept.into()),
                },
            )
            .expect("resolve");
        self.storage
            .kept_retry(id, attempts, None)
            .expect("attempts");
    }

    fn thread(&self, id: &str) -> fleet::storage::db::ThreadRecord {
        self.storage.thread(id).expect("read").expect("thread")
    }

    fn question(&self, id: &str) -> fleet::storage::db::QuestionRecord {
        self.storage.question(id).expect("read").expect("question")
    }

    fn proposal(&self, id: &str) -> fleet::storage::db::ProposalRecord {
        self.storage.proposal(id).expect("read").expect("proposal")
    }

    fn has_line(&self, line: &str) -> bool {
        self.lines.borrow().iter().any(|entry| entry == line)
    }
}

fn answer(storage: &Storage, id: &str) {
    storage
        .answer_question(
            id,
            &QuestionAnswer {
                key: Some("y".into()),
                text: None,
                at: iso_string(now_ms()),
            },
        )
        .expect("answer");
}

#[test]
fn hands_the_items_to_one_run_of_the_interlocutor_which_decides_them() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.propose("p1", 2, json!({ "text": "hello" }));
        rig.acts(|storage, request| {
            assert_eq!(request.agent.as_deref(), Some("chief-of-staff"));
            assert_eq!(request.chain.as_deref(), Some("decider"));
            answer(storage, "q1");
            storage
                .decide_proposal(
                    "p1",
                    ProposalStatus::Rejected,
                    &ProposalDecision {
                        at: iso_string(now_ms()),
                        via: "interlocutor".into(),
                        reason: None,
                        note: None,
                    },
                )
                .expect("decide");
            ended(OneShotOutcome::Ok)
        });
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let prompts = rig.prompts.borrow().clone();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("\"id\":\"q1\""));
        assert!(prompts[0].contains("\"id\":\"p1\""));
        assert!(prompts[0].contains("fleet escalate <id>"));
        assert!(prompts[0].contains("--recommend <key> | --recommend-text <text>"));
        assert!(!prompts[0].contains("[--recommend <key>]"));
        assert!(prompts[0].contains(r"Inside this JSON only, write an apostrophe as \u0027"));
        assert!(prompts[0].contains("(`--text`, `--recommend-text`) takes plain text"));
        assert_eq!(rig.question("q1").status, QuestionStatus::Answered);
        assert_eq!(rig.question("q1").escalated_at, None);
        assert_eq!(rig.proposal("p1").status, ProposalStatus::Rejected);
        decider.sweep().await;
        assert_eq!(rig.prompts.borrow().len(), 1);
    });
}

#[test]
fn escalates_a_question_and_leaves_a_proposal_and_an_unknown_effect_to_the_owner_after_the_run() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.propose("p1", 2, json!({}));
        rig.propose("p2", 3, json!({}));
        rig.unknown("p2");
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let q1 = rig.question("q1");
        assert_eq!(q1.status, QuestionStatus::Open);
        assert!(q1.escalated_at.is_some());
        assert_eq!(q1.escalation.as_deref(), Some("May I q1?"));
        assert!(rig.has_line("decider: question q1 escalated: the chief left it open"));
        for id in ["p1", "p2"] {
            assert!(rig.proposal(id).decider_at.is_some());
            assert!(rig.has_line(&format!(
                "decider: proposal {id} left to the owner: the chief left it open"
            )));
        }
        assert_eq!(rig.proposal("p2").status, ProposalStatus::Unknown);
        assert!(rig.storage.decider_questions(10).expect("q").is_empty());
        assert!(rig.storage.decider_proposals(10).expect("p").is_empty());
        decider.sweep().await;
        assert_eq!(rig.prompts.borrow().len(), 1);
    });
}

#[test]
fn falls_back_after_a_failed_or_timed_out_run() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.acts(|_, _| Err(CallError::Other("spawn refused".into())));
        let decider = rig.decider(Some(chief()));
        // Attempts 1 & 2 retry without escalating (persisted across a fresh decider instance).
        decider.sweep().await;
        assert!(rig.question("q1").escalated_at.is_none());
        let restarted = rig.decider(Some(chief()));
        restarted.sweep().await;
        assert!(rig.question("q1").escalated_at.is_none());
        // Attempt 3 exhausts transient retries and escalates.
        restarted.sweep().await;
        assert!(rig.question("q1").escalated_at.is_some());
        assert!(
            rig.has_line("decider: question q1 escalated: the chief's run failed: spawn refused")
        );

        rig.ask("q2", 2);
        rig.acts(|_, _| ended(OneShotOutcome::Timeout));
        decider.sweep().await;
        assert!(rig.question("q2").escalated_at.is_none());
        decider.sweep().await;
        assert!(rig.question("q2").escalated_at.is_none());
        decider.sweep().await;
        assert!(rig.question("q2").escalated_at.is_some());
        assert!(rig.has_line("decider: question q2 escalated: the chief's run ended timeout"));
    });
}

#[test]
fn gives_again_what_a_cut_run_left_open_and_never_what_it_decided() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.ask("q2", 2);
        rig.acts(|storage, _| {
            answer(storage, "q1");
            ended(OneShotOutcome::Interrupted)
        });
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        assert_eq!(rig.question("q2").escalated_at, None);
        assert_eq!(rig.question("q2").status, QuestionStatus::Open);
        rig.acts(|_, _| Ok(DaemonOneShotResult::Paused));
        let restarted = rig.decider(Some(chief()));
        restarted.sweep().await;
        assert_eq!(rig.question("q2").escalated_at, None);
        rig.acts(|storage, _| {
            answer(storage, "q2");
            ended(OneShotOutcome::Ok)
        });
        restarted.sweep().await;
        let prompts = rig.prompts.borrow().clone();
        assert_eq!(prompts.len(), 3);
        assert!(prompts[2].contains("\"id\":\"q2\""));
        assert!(!prompts[2].contains("\"id\":\"q1\""));
        assert_eq!(rig.question("q2").status, QuestionStatus::Answered);
    });
}

#[test]
fn runs_nothing_while_paused_and_one_run_at_a_time() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.storage.set_paused(true).expect("pause");
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        assert!(rig.prompts.borrow().is_empty());
        assert_eq!(rig.question("q1").escalated_at, None);
        rig.storage.set_paused(false).expect("resume");
        tokio::join!(decider.sweep(), decider.sweep());
        assert_eq!(rig.prompts.borrow().len(), 1);
    });
}

#[test]
fn takes_at_most_ten_items_oldest_first() {
    run(async {
        let rig = rig();
        for index in 0..12 {
            rig.ask(&format!("q{index:02}"), index);
        }
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let prompt = rig.prompts.borrow()[0].clone();
        assert_eq!(prompt.matches("\"kind\":\"question\"").count(), MAX_ITEMS);
        assert!(prompt.contains("\"id\":\"q00\""));
        assert!(!prompt.contains("\"id\":\"q10\""));
    });
}

#[test]
fn escalates_questions_at_once_and_leaves_proposals_without_an_interlocutor() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.propose("p1", 2, json!({}));
        let decider = rig.decider(None);
        decider.sweep().await;
        assert!(rig.prompts.borrow().is_empty());
        assert!(rig.question("q1").escalated_at.is_some());
        assert!(rig.proposal("p1").decider_at.is_some());
        assert!(rig.has_line("decider: question q1 escalated: no interlocutor"));
    });
}

#[test]
fn summarizes_an_item_larger_than_its_share_and_keeps_the_rest_whole() {
    run(async {
        let rig = rig();
        rig.ask("q1", 1);
        rig.propose("p1", 2, json!({ "text": "x".repeat(128 * 1024) }));
        let questions = rig.storage.decider_questions(10).expect("q");
        let proposals = rig.storage.decider_proposals(10).expect("p");
        let prompt = decider_prompt("chief-of-staff", &questions, &proposals);
        assert!(prompt.len() < PROMPT_BUDGET);
        assert!(prompt.contains("\"text\":\"May I q1?\""));
        assert!(prompt.contains("\"id\":\"p1\""));
        assert!(prompt.contains("\"start\":\"post p1\""));
        assert!(prompt.contains("too large here: read it whole in `fleet context --proposal p1`"));
        assert!(!prompt.contains(&"x".repeat(1024)));
    });
}

#[test]
fn asks_the_chief_for_the_option_and_its_reason_in_one_sentence() {
    let prompt = decider_prompt("chief-of-staff", &[], &[]);
    assert!(
        prompt.contains("`fleet answer-question <id> --key <key> --text <reason>`"),
        "{prompt}"
    );
    assert!(prompt.contains("the reason in one sentence"), "{prompt}");
    assert!(prompt.contains("`--text <answer>` alone"), "{prompt}");
}

#[test]
fn hands_the_chief_once_a_worktree_no_retry_can_clean_and_leaves_what_it_could_not_to_the_owner() {
    run(async {
        let rig = rig();
        rig.kept("t1", "worktree kept: uncommitted changes", 0);
        rig.kept("t2", "worktree kept: git worktree remove timed out", 0);
        rig.kept("t3", "worktree kept: git worktree remove timed out", 3);
        rig.kept("t4", "worktree kept: PLAN.md not archived", 0);
        rig.acts(|storage, _| {
            storage.set_thread_kept("t4", None).expect("cleaned");
            ended(OneShotOutcome::Ok)
        });
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let prompts = rig.prompts.borrow().clone();
        assert_eq!(prompts.len(), 1);
        for id in ["t1", "t3", "t4"] {
            assert!(prompts[0].contains(&format!("\"id\":\"{id}\"")), "{id}");
        }
        assert!(!prompts[0].contains("\"id\":\"t2\""));
        assert!(prompts[0].contains("\"kind\":\"kept worktree\""));
        assert!(prompts[0].contains("fleet thread resolve <id>"));
        for id in ["t1", "t3"] {
            assert!(rig.thread(id).decider_at.is_some(), "{id}");
        }
        assert!(rig.has_line(
            "decider: thread t1 left to the owner: worktree kept: uncommitted changes: the chief left it open"
        ));
        assert_eq!(rig.thread("t4").decider_at, None);
        assert!(
            !rig.lines
                .borrow()
                .iter()
                .any(|line| line.contains("thread t4"))
        );
        assert_eq!(rig.thread("t2").decider_at, None);
        decider.sweep().await;
        assert_eq!(rig.prompts.borrow().len(), 1);
    });
}

#[test]
fn truncated_kept_worktree_preserves_metadata_and_recalls_past_live_threads_cap() {
    run(async {
        let rig = rig();
        // Fill >100 unresolved threads so `live_threads(100)` omits resolved kept worktrees.
        for i in 0..105 {
            let id = format!("live-{i:03}");
            rig.storage
                .record_thread(&NewThread {
                    id: id.clone(),
                    project: "p1".into(),
                    slug: id.clone(),
                    repo: Some("/r".into()),
                    dir: format!("/d/{id}"),
                    task: "active".into(),
                    created_by: "owner".into(),
                    kind: None,
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .expect("live thread");
            rig.storage
                .set_thread_state(&id, ThreadState::Working, &ThreadFields::default())
                .expect("working");
        }
        let big_reason = format!("worktree kept: PLAN.md not archived: {}", "x".repeat(5_000));
        for i in 0..MAX_ITEMS {
            let id = format!("k{i}");
            rig.kept(&id, &big_reason, 0);
            rig.storage
                .set_thread_branch(&id, &format!("feat/kept-{i}"))
                .expect("branch");
        }
        // Confirm `live_threads(None, 100)` drops the resolved kept worktree behind the 105 live threads.
        let listed = rig.storage.live_threads(None, 100).expect("live threads");
        assert!(!listed.items.iter().any(|t| t.id == "k0"));

        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let prompt = rig.prompts.borrow()[0].clone();
        assert!(prompt.len() <= PROMPT_BUDGET);
        assert!(prompt.contains("\"id\":\"k0\""));
        assert!(prompt.contains("\"dir\":\"/d/k0\""));
        assert!(prompt.contains("\"branch\":\"feat/kept-0\""));
        assert!(prompt.contains("read it whole in `fleet context --thread k0`"));

        // Confirm `fleet context --thread k0` (via routing::recall) returns the full kept worktree.
        let recalled = fleet::daemon::routing::recall(
            &rig.storage,
            &fleet::peer::caller::Caller::Owner,
            Some(&json!({ "thread": "k0" })),
        )
        .expect("recall ok")
        .expect("recall some");
        assert_eq!(recalled["thread"]["id"], "k0");
        assert_eq!(recalled["thread"]["dir"], "/d/k0");
        assert_eq!(recalled["thread"]["branch"], "feat/kept-0");
        assert_eq!(recalled["thread"]["kept"], big_reason);
    });
}

#[test]
fn truncated_old_proposal_and_question_recall_past_100_item_context_cap() {
    run(async {
        use fleet::daemon::routing::recall;
        use fleet::peer::caller::Caller;

        let rig = rig();
        let (run_rec, _) = rig.storage.begin_run(2).expect("run 2");
        rig.storage
            .begin_session(
                "chief-sess",
                run_rec.id,
                "claude",
                None,
                Some("chief-of-staff"),
                None,
                None,
            )
            .expect("chief session");
        rig.storage
            .begin_session(
                "beta-sess",
                run_rec.id,
                "claude",
                None,
                Some("beta"),
                None,
                None,
            )
            .expect("beta session");

        // 105 pending proposals: oldest (p000) has 10 KiB args and falls outside
        // `decision_queue(None, 100)` (newest 100), yet is picked first by Decider.
        let big_payload = "z".repeat(10 * 1024);
        rig.propose("p000", 0, json!({ "payload": big_payload }));
        for i in 1..105 {
            rig.propose(
                &format!("p{i:03}"),
                i,
                json!({ "payload": "y".repeat(3_000) }),
            );
        }
        assert!(
            !rig.storage
                .decision_queue(None, 100)
                .expect("queue")
                .iter()
                .any(|p| p.id == "p000"),
            "p000 must be outside the 100-item newest queue"
        );

        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let prompt = rig.prompts.borrow()[0].clone();
        assert!(prompt.len() <= PROMPT_BUDGET);
        assert!(prompt.contains("\"id\":\"p000\""));
        assert!(prompt.contains("read it whole in `fleet context --proposal p000`"));

        // Owner, active chief-of-staff, and author agent (`alpha` via session `shot`) can recall p000 whole.
        for caller in [
            Caller::Owner,
            Caller::Session {
                session_id: "chief-sess".into(),
            },
            Caller::Session {
                session_id: "shot".into(),
            },
        ] {
            let recalled = recall(&rig.storage, &caller, Some(&json!({ "proposal": "p000" })))
                .expect("authorized proposal recall")
                .expect("some");
            assert_eq!(recalled["proposal"]["id"], "p000");
            assert_eq!(recalled["proposal"]["tool"], "fake.post");
            assert_eq!(recalled["proposal"]["summary"], "post p000");
            assert_eq!(recalled["proposal"]["args"]["payload"], big_payload);
        }
        // Unrelated agent (`beta`) and unknown caller are refused.
        for caller in [
            Caller::Session {
                session_id: "beta-sess".into(),
            },
            Caller::Unknown {
                reason: "unverified".into(),
            },
        ] {
            let err = recall(&rig.storage, &caller, Some(&json!({ "proposal": "p000" })))
                .expect_err("unauthorized proposal recall must fail");
            assert!(matches!(err, CallError::Refused(_)), "got {err:?}");
            assert_eq!(
                err.message(),
                "proposal recall is private to its author and controllers"
            );
        }

        // Same bias check for 105 open questions: oldest (q000) has 10 KiB text
        // and falls outside `open_questions(None, 100)`, yet Decider directs to `--question q000`.
        let big_question = format!("Should we deploy? {}", "q".repeat(10 * 1024));
        rig.storage
            .record_question(&NewQuestion {
                id: "q000".into(),
                from: QuestionFrom::Agent("alpha".into()),
                project: None,
                chain: "q000".into(),
                digest: "q000".into(),
                session_id: Some("shot".into()),
                text: big_question.clone(),
                options: vec![QuestionOption {
                    key: "y".into(),
                    label: "yes".into(),
                }],
                created_at: iso_string(now_ms() - 7_200_000),
            })
            .expect("q000");
        for i in 1..105 {
            rig.ask(&format!("q{i:03}"), i);
        }
        assert!(
            !rig.storage
                .open_questions(None, 100)
                .expect("open questions")
                .iter()
                .any(|q| q.id == "q000"),
            "q000 must be outside the 100-item newest open questions"
        );
        let qs = rig.storage.decider_questions(10).expect("decider q");
        let q_prompt = decider_prompt("chief-of-staff", &qs, &[]);
        assert!(q_prompt.len() <= PROMPT_BUDGET);
        assert!(q_prompt.contains("read it whole in `fleet context --question q000`"));

        let q_recalled = recall(
            &rig.storage,
            &Caller::Session {
                session_id: "chief-sess".into(),
            },
            Some(&json!({ "question": "q000" })),
        )
        .expect("chief question recall")
        .expect("some");
        assert_eq!(q_recalled["question"]["id"], "q000");
        assert_eq!(q_recalled["question"]["text"], big_question);

        // Any open session reads an open question; a closed one stays private.
        let beta = Caller::Session {
            session_id: "beta-sess".into(),
        };
        let q_open = recall(&rig.storage, &beta, Some(&json!({ "question": "q000" })))
            .expect("open question recall")
            .expect("some");
        assert_eq!(q_open["question"]["text"], big_question);
        rig.storage
            .begin_session(
                "gone-sess",
                run_rec.id,
                "claude",
                None,
                Some("gamma"),
                None,
                None,
            )
            .expect("gone session");
        rig.storage
            .end_session(
                "gone-sess",
                &fleet::storage::db::SessionEnd {
                    outcome: fleet::storage::db::SessionOutcome::Ok,
                    exit_code: Some(0),
                    tokens: None,
                },
            )
            .expect("end");
        let gone = Caller::Session {
            session_id: "gone-sess".into(),
        };
        assert!(matches!(
            recall(&rig.storage, &gone, Some(&json!({ "question": "q000" }))),
            Err(CallError::Refused(_))
        ));
        assert!(rig.storage.withdraw_question("q000").expect("withdraw"));
        let q_refused = recall(&rig.storage, &beta, Some(&json!({ "question": "q000" })))
            .expect_err("closed question recall must fail for an unrelated agent");
        assert!(
            matches!(q_refused, CallError::Refused(_)),
            "got {q_refused:?}"
        );

        // Non-trusted callers must receive the exact same refusal for nonexistent
        // and private records so direct recall cannot be used to enumerate IDs.
        let p_private = recall(&rig.storage, &beta, Some(&json!({ "proposal": "p000" })))
            .expect_err("private proposal");
        let p_missing = recall(
            &rig.storage,
            &beta,
            Some(&json!({ "proposal": "p-does-not-exist" })),
        )
        .expect_err("missing proposal for untrusted caller");
        assert_eq!(p_missing, p_private);

        let q_missing = recall(
            &rig.storage,
            &beta,
            Some(&json!({ "question": "q-does-not-exist" })),
        )
        .expect_err("missing question for untrusted caller");
        assert_eq!(q_missing, q_refused);

        // Trusted readers (chief-of-staff) still receive unknown-ID errors.
        let chief = Caller::Session {
            session_id: "chief-sess".into(),
        };
        assert!(matches!(
            recall(
                &rig.storage,
                &chief,
                Some(&json!({ "proposal": "p-does-not-exist" }))
            ),
            Err(CallError::Range(ref msg)) if msg == "unknown proposal p-does-not-exist"
        ));
        assert!(matches!(
            recall(
                &rig.storage,
                &chief,
                Some(&json!({ "question": "q-does-not-exist" }))
            ),
            Err(CallError::Range(ref msg)) if msg == "unknown question q-does-not-exist"
        ));
    });
}

#[test]
fn fresh_decider_finds_surviving_members_after_replacement() {
    use fleet::daemon::{decisions, routing, shows};
    use fleet::peer::caller::Caller;
    run(async {
        let r = rig();
        r.storage
            .record_thread(&NewThread {
                id: "work".into(),
                project: "p1".into(),
                slug: "mcp".into(),
                repo: None,
                dir: "/w".into(),
                task: "Export".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .unwrap();
        r.storage
            .set_thread_state("work", ThreadState::Blocked, &ThreadFields::default())
            .unwrap();
        let ask = |id: &str| {
            r.storage
                .record_question(&NewQuestion {
                    id: id.into(),
                    from: QuestionFrom::Thread("work".into()),
                    project: Some("p1".into()),
                    chain: "work".into(),
                    digest: id.into(),
                    session_id: None,
                    text: format!("Which {id}?"),
                    options: Vec::new(),
                    created_at: iso_string(now_ms()),
                })
                .unwrap()
        };
        ask("one");
        ask("two");
        for (session, new) in [("first", "two"), ("fresh", "three")] {
            if new == "three" {
                r.storage.withdraw_question("two").unwrap();
                ask("three");
            }
            r.storage
                .begin_session(
                    session,
                    r.storage.latest_run().unwrap().unwrap().id,
                    "claude",
                    None,
                    Some("chief-of-staff"),
                    None,
                    None,
                )
                .unwrap();
            r.acts(move |db,request| {
                assert!(request.prompt.contains("fleet question --group"));
                let caller=Caller::Session{session_id:session.into()};
                let item=request.prompt.lines().filter_map(|s|serde_json::from_str::<serde_json::Value>(s).ok()).find(|v|v["id"]==new).unwrap();
                let previous=&item["decisions"][0];
                if new=="three" {
                    assert_eq!(previous["members"][1]["status"],"withdrawn");
                    assert_eq!(previous["members"][0]["id"],"one");
                    assert!(previous["id"].is_string());
                }
                let mut members=vec![];
                for id in ["one",new] {
                    if db.question(id)?.unwrap().escalated_at.is_none(){
                        db.escalate_question(id,id,None,&iso_string(now_ms()))?;
                    }
                    let data=routing::recall(db,&caller,Some(&json!({"question":id})))?.unwrap();
                    members.push(json!({"id":id,"seen":data["question"]["seen"],"mode":"text"}));
                }
                let input=json!({"request":session,"title":"Export","members":members,"replaces":previous["id"]});
                assert!(fleet::harness::allow::allowed(&shows::chief_rules(),"Bash",&format!("fleet question --group '{input}'"),&[]));
                decisions::register(db,&caller,Some(input))?;
                ended(OneShotOutcome::Ok)
            });
            r.decider(Some(chief())).sweep().await;
            let rows = decisions::index(&r.storage, now_ms()).unwrap();
            assert_eq!(rows["items"][0]["members"], json!(["one", new]), "{rows}");
        }
    });
}

fn add_failed_thread(rig: &Rig, i: usize) {
    let id = format!("tf{i}");
    let slug = format!("spawn-fail-{i}");
    rig.storage
        .record_thread(&NewThread {
            id: id.clone(),
            project: "alpha".into(),
            slug,
            repo: None,
            dir: "/tmp/alpha".into(),
            task: "fix ci".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("create failed thread");
    let db = rusqlite::Connection::open(&rig.path).expect("db");
    db.execute(
        "UPDATE threads SET state='failed', error=?1, updated_at='2026-10-16T00:10:00.000Z' WHERE id=?2",
        rusqlite::params!["spawn-failed: worktree lock busy", id],
    )
    .expect("set failed");
}

#[test]
fn growing_failure_group_escalates_on_third_timeout_and_a_new_episode_starts_fresh() {
    run(async {
        let rig = rig();
        rig.acts(|_, _| ended(OneShotOutcome::Timeout));
        for i in 1..=4 {
            add_failed_thread(&rig, i);
            rig.decider(Some(chief())).sweep().await;
            let escalated = rig.storage.escalated_questions().unwrap();
            assert_eq!(escalated.len(), usize::from(i >= 3), "attempt {i}");
            if i >= 3 {
                assert!(escalated[0].text.contains("3 threads en échec"));
            }
        }
    });
}

#[test]
fn retry_budget_follows_the_remaining_failed_member() {
    run(async {
        let rig = rig();
        rig.acts(|_, _| ended(OneShotOutcome::Timeout));
        add_failed_thread(&rig, 1);
        add_failed_thread(&rig, 2);
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        decider.sweep().await;
        assert!(rig.storage.escalated_questions().unwrap().is_empty());
        rusqlite::Connection::open(&rig.path)
            .unwrap()
            .execute("UPDATE threads SET state='working' WHERE id='tf1'", [])
            .unwrap();
        decider.sweep().await;
        let escalated = rig.storage.escalated_questions().unwrap();
        assert_eq!(escalated.len(), 1);
        assert!(escalated[0].text.contains("spawn-fail-2"));
        assert!(!escalated[0].text.contains("spawn-fail-1"));
    });
}

#[test]
fn groups_identical_failed_threads_without_mutating_threads_decider_at() {
    run(async {
        let rig = rig();
        for i in 1..=5 {
            add_failed_thread(&rig, i);
        }
        rig.acts(|_, req| {
            let items: Vec<serde_json::Value> = req
                .prompt
                .lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect();
            // All 5 failed threads collapse into 1 grouped decider item.
            assert_eq!(items.len(), 1, "expected 1 grouped item, got {items:?}");
            assert_eq!(items[0]["kind"], "failed threads");
            assert_eq!(items[0]["count"], 5);
            ended(OneShotOutcome::Ok)
        });
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        // One single grouped escalated question is created; threads.decider_at stays NULL.
        let escalated = rig.storage.escalated_questions().expect("escalated");
        assert_eq!(escalated.len(), 1);
        assert!(escalated[0].text.contains("5 threads en échec"));
        for i in 1..=5 {
            let t = rig.storage.thread(&format!("tf{i}")).unwrap().unwrap();
            assert_eq!(
                t.decider_at, None,
                "threads.decider_at must remain untouched"
            );
        }
        // Next sweep does not re-queue the already handled group.
        decider.sweep().await;
        assert_eq!(rig.prompts.borrow().len(), 1);
    });
}

#[test]
fn retrying_question_is_excluded_from_waiting_interruptions_until_exhausted() {
    run(async {
        let rig = rig();
        rig.ask("q-retry", 1);
        rig.acts(|_, _| ended(OneShotOutcome::Timeout));
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        assert!(
            rig.storage
                .question_retrying_in_decider("q-retry", 0)
                .expect("retrying")
        );
        // The rig opened the question 59 minutes ago, inside the waiting window.
        let now = now_ms();
        let selected = fleet::daemon::interruptions::select(&rig.storage, now).unwrap();
        assert!(
            !selected.questions.iter().any(|q| q.id == "q-retry"),
            "retrying question must not fire premature waiting alert"
        );
        rig.storage.set_paused(true).unwrap();
        let held = fleet::daemon::interruptions::select(&rig.storage, now).unwrap();
        assert!(held.questions.iter().any(|q| q.id == "q-retry"));
        rig.storage.set_paused(false).unwrap();
        let resumed = fleet::daemon::interruptions::select(&rig.storage, now).unwrap();
        assert!(!resumed.questions.iter().any(|q| q.id == "q-retry"));
    });
}

#[test]
fn no_interlocutor_does_not_create_failed_group_question() {
    run(async {
        let rig = rig();
        rig.storage
            .record_thread(&NewThread {
                id: "tf-no-chief".into(),
                project: "alpha".into(),
                slug: "broken".into(),
                repo: None,
                dir: "/tmp/alpha".into(),
                task: "fix".into(),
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
        let db = rusqlite::Connection::open(&rig.path).expect("db");
        db.execute(
            "UPDATE threads SET state='failed', error='boom', updated_at='2026-10-16T00:10:00.000Z' WHERE id='tf-no-chief'",
            [],
        )
        .expect("failed");
        let decider = rig.decider(None);
        decider.sweep().await;
        assert!(
            rig.storage.escalated_questions().unwrap().is_empty(),
            "without an interlocutor, decider must not fabricate failed-group questions"
        );
    });
}

#[test]
fn reopened_question_is_not_escalated_by_previous_generation_run() {
    run(async {
        let rig = rig();
        rig.ask("q-gen", 1);
        let path = rig.path.clone();
        rig.acts(move |db, _| {
            // While the decider run for opened=0 is in flight, the question is withdrawn
            // and reopened (opened=1). The old run finishing with Ok must NOT escalate it.
            assert!(db.withdraw_question("q-gen").expect("withdraw"));
            let conn = rusqlite::Connection::open(&path).expect("db");
            conn.execute(
                "UPDATE questions SET status = 'open', escalated_at = NULL, opened = opened + 1 WHERE id = 'q-gen'",
                [],
            )
            .expect("reopen");
            ended(OneShotOutcome::Ok)
        });
        let decider = rig.decider(Some(chief()));
        decider.sweep().await;
        let q = rig.storage.question("q-gen").unwrap().unwrap();
        assert_eq!(q.opened, 1);
        assert!(
            q.escalated_at.is_none(),
            "previous generation run must not escalate reopened generation"
        );
    });
}
