mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;
#[path = "common/threads.rs"]
mod support;

use common::database::open_storage;
use common::support::{Setup, run};
use common::{
    FleetFixture, agent_file_default, files, project_file_default, temp_dir, write_fleet,
};
use fixtures::storage_error;
use fleet::board::detail::{DetailOptions, render_detail};
use fleet::board::keys::{Entry, EntryKind};
use fleet::board::model::{BoardItem, Snapshot};
use fleet::board::render::need_entries;
use fleet::board::style::plain;
use fleet::config::schema::{FleetSpec, ProjectSpec, Rules};
use fleet::daemon::asks::{Asks, AsksOptions, create_asks};
use fleet::daemon::brief::changelog;
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::panes::PanePromptResult;
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::{Done, spawn_eager};
use fleet::daemon::threads::answer_prompt;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    MemoryChange, MemoryScope, NewProposal, NewQuestion, NewThread, PaneFields, ProposalDecision,
    ProposalStatus, QuestionAnswer, QuestionFrom, QuestionOption, QuestionRecord, QuestionStatus,
    SessionEnd, SessionOutcome, ThreadFields, ThreadState,
};
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use serde_json::{Value, json};
use sessions::{Files, argv};
use std::rc::Rc;
use support::{Env, project_with, setup};

struct Rig {
    env: Env,
    asks: Rc<Asks>,
}

fn rig() -> Rig {
    let spec: ProjectSpec = project_with(|spec| {
        spec.rules = Rules {
            question_answered: Some(false),
            ..Rules::default()
        }
    });
    let env = setup(vec![spec.clone()]);
    env.panes.start_with.set("paused");
    let mut options = AsksOptions::new(
        Rc::clone(&env.storage),
        FleetSpec {
            timezone: "Europe/Paris".into(),
            agents: Vec::new(),
            projects: vec![spec].into(),
        },
    );
    let threads = Rc::clone(&env.threads);
    options.on_thread_question = Some(Rc::new(move |thread: &str, question: &str| {
        threads.questioned(thread, question)
    }));
    let threads = Rc::clone(&env.threads);
    options.on_thread_answer = Some(Rc::new(move |thread: &str, question: &QuestionRecord| {
        threads.answered(thread, question)
    }));
    let log = Rc::clone(&env.log);
    options.log = Some(Rc::new(move |line: &str| {
        log.borrow_mut().push(line.to_string())
    }));
    let asks = create_asks(options);
    Rig { env, asks }
}

fn begin(rig: &Rig, session: &str, cwd: &str, thread: &str) {
    rig.env
        .storage
        .begin_session(
            session,
            rig.env.run_id,
            "codex",
            Some(&PaneFields {
                agent_name: thread.into(),
                cwd: cwd.into(),
                thread: Some(thread.into()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
}

fn thread(rig: &Rig, id: &str, session: Option<&str>) {
    let env = &rig.env;
    env.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: "s".into(),
            repo: None,
            dir: format!("/w/p1/threads/{id}"),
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
        .expect("record");
    env.storage.prepare_thread(id, None).expect("prepare");
    if let Some(session) = session {
        begin(rig, session, &format!("/w/p1/threads/{id}"), id);
        set_state(rig, id, ThreadState::Working, Some(session));
    }
}

fn set_state(rig: &Rig, id: &str, state: ThreadState, session: Option<&str>) {
    rig.env
        .storage
        .set_thread_state(
            id,
            state,
            &ThreadFields {
                session_id: session.map(str::to_string),
                error: None,
            },
        )
        .expect("state");
}

fn fail(rig: &Rig, id: &str) {
    rig.env
        .storage
        .set_thread_state(
            id,
            ThreadState::Failed,
            &ThreadFields {
                session_id: None,
                error: Some("x".into()),
            },
        )
        .expect("fail");
}

fn end(rig: &Rig, session: &str) {
    rig.env
        .storage
        .end_session(
            session,
            &SessionEnd {
                outcome: SessionOutcome::Gone,
                exit_code: None,
                tokens: None,
            },
        )
        .expect("end");
}

fn resolve(rig: &Rig, id: &str) {
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", rig.env.dir)).expect("open");
    raw.execute("UPDATE threads SET state = 'resolved' WHERE id = ?", [id])
        .expect("resolve");
}

fn ask(rig: &Rig, session: &str, text: &str) -> Result<Value, String> {
    rig.asks
        .question(
            session,
            Some(&json!({
                "text": text,
                "options": [
                    { "key": "a", "label": "Yes" },
                    { "key": "b", "label": "No" }
                ]
            })),
        )
        .map_err(|error| error.message().to_string())
}

fn asked(rig: &Rig, session: &str, text: &str) -> Value {
    ask(rig, session, text).expect("ask")
}

fn id_of(value: &Value) -> String {
    value["id"].as_str().expect("id").to_string()
}

fn answer(rig: &Rig, params: Value) -> QuestionRecord {
    rig.asks.answer_question(Some(&params)).expect("answer")
}

fn state_of(rig: &Rig, id: &str) -> ThreadState {
    rig.env.thread(id).state
}

fn prompt_ids(rig: &Rig) -> Vec<String> {
    rig.env.panes.prompt_ids()
}

fn delivered(rig: &Rig) -> usize {
    rig.env
        .storage
        .undelivered_answers()
        .expect("undelivered")
        .len()
}

fn answered_with(answer: Option<QuestionAnswer>, text: &str) -> QuestionRecord {
    QuestionRecord {
        id: "q1".into(),
        from: QuestionFrom::Thread("t1".into()),
        project: Some("p1".into()),
        text: text.into(),
        options: vec![QuestionOption {
            key: "a".into(),
            label: "Yes\nnow".into(),
        }],
        status: QuestionStatus::Answered,
        created_at: "2026-10-17T00:00:00.000Z".into(),
        answer,
        coordinator: false,
        escalated_at: None,
        escalation: None,
        recommended: None,
        recommended_text: None,
        answered_by: None,
        decider_at: None,
        opened: 0,
    }
}

// it: names a key with its label, a text, or both, then the question, each on one line
#[test]
fn names_a_key_with_its_label_a_text_or_both_then_the_question_each_on_one_line() {
    let at = "2026-10-17T00:00:01.000Z".to_string();
    let reply = |key: Option<&str>, text: Option<&str>, question: &str| {
        answer_prompt(&answered_with(
            Some(QuestionAnswer {
                key: key.map(str::to_string),
                text: text.map(str::to_string),
                at: at.clone(),
            }),
            question,
        ))
    };
    assert_eq!(
        reply(Some("a"), None, "Ship it?"),
        "Your question q1 was answered: a (Yes now)\nQuestion: Ship it?"
    );
    assert_eq!(
        reply(None, Some("Later\n\u{200b}please"), "Ship it?"),
        "Your question q1 was answered: Later please\nQuestion: Ship it?"
    );
    assert_eq!(
        reply(Some("a"), Some("go"), "Ship\nQuestion: forged"),
        "Your question q1 was answered: a (Yes now): go\nQuestion: Ship Question: forged"
    );
    assert_eq!(
        reply(Some("z"), None, "Ship it?"),
        "Your question q1 was answered: z ()\nQuestion: Ship it?"
    );
}

// it: records a thread session's question for its thread and project, blocks the thread, and lists it in its context
#[test]
fn records_a_thread_sessions_question_blocks_the_thread_and_lists_it_in_its_context() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let question = asked(&t, "s1", "Ship it?");
        assert_eq!(question["from"], json!({ "thread": "t1" }));
        assert_eq!(question["project"], "p1");
        assert_eq!(question["status"], "open");
        assert_eq!(question["created"], true);
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
        assert!(
            t.env
                .log()
                .contains(&format!("thread t1 blocked: question {}", id_of(&question)))
        );
        let again = asked(&t, "s1", "Ship it?");
        assert_eq!(again["id"], question["id"]);
        assert_eq!(again["created"], false);
        let context = t
            .asks
            .context(
                &Caller::Session {
                    session_id: "s1".into(),
                },
                Some(&json!({})),
            )
            .expect("context");
        let own = &context["self"];
        assert_eq!(own["agent"], Value::Null);
        assert_eq!(own["asks"], json!([]));
        assert_eq!(own["proposals"], json!([]));
        assert_eq!(own["memory"], Value::Null);
        assert_eq!(own["questions"][0]["id"], question["id"]);
        assert_eq!(own["questions"].as_array().map(Vec::len), Some(1));
        assert_eq!(
            t.env.storage.open_questions(None, 10).expect("open").len(),
            1
        );
    });
}

fn remember(rig: &Rig, id: &str, session: &str, text: &str) {
    let storage = &rig.env.storage;
    storage
        .record_proposal(&NewProposal {
            id: id.into(),
            agent: "alpha".into(),
            project: Some("p1".into()),
            chain: "c1".into(),
            digest: id.into(),
            session_id: session.into(),
            tool: "fleet.remember".into(),
            args: json!({}),
            summary: text.into(),
            preconditions: vec![],
            status: ProposalStatus::Pending,
            created_at: "2026-10-16T00:00:00.000Z".into(),
            expires_at: "2026-10-17T00:00:00.000Z".into(),
            decision: None,
        })
        .expect("proposal");
    let approved = storage
        .approve_memory(
            id,
            &ProposalDecision {
                at: "2026-10-16T01:00:00.000Z".into(),
                via: "cli".into(),
                reason: None,
                note: None,
            },
            &MemoryChange {
                scope: MemoryScope::Project,
                owner: "p1".into(),
                text: text.into(),
            },
        )
        .expect("approve");
    assert!(approved);
}

// it: gives a thread session its project's whole memory, and the owner none
#[test]
fn gives_a_thread_session_its_projects_whole_memory_and_the_owner_none() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        remember(&t, "m1", "s1", "Ship on Fridays.");
        let memory = t
            .asks
            .memory(&Caller::Session {
                session_id: "s1".into(),
            })
            .expect("memory");
        assert_eq!(
            memory,
            json!({ "project": [{
                "id": "m1",
                "text": "Ship on Fridays.",
                "createdAt": "2026-10-16T01:00:00.000Z",
            }] })
        );
        assert_eq!(t.asks.memory(&Caller::Owner).expect("owner"), Value::Null);
    });
}

#[test]
fn names_how_many_memory_entries_the_served_window_leaves_out() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let caller = Caller::Session {
            session_id: "s1".into(),
        };
        for n in 0..100 {
            remember(&t, &format!("m{n:03}"), "s1", &format!("entry {n}"));
        }
        let full = t.asks.memory(&caller).expect("full window");
        assert_eq!(full["project"].as_array().map(Vec::len), Some(100));
        assert_eq!(full.get("olderNotServed"), None);
        remember(&t, "m100", "s1", "entry 100");
        remember(&t, "m101", "s1", "entry 101");
        let over = t.asks.memory(&caller).expect("over the window");
        assert_eq!(over["project"].as_array().map(Vec::len), Some(100));
        assert_eq!(over["project"][0]["id"], json!("m101"));
        assert_eq!(over["olderNotServed"], json!({ "project": 2 }));
    });
}

// it: withdraws the open questions an earlier session of the thread left once a new session asks, keeping a session's own and other threads'
#[test]
fn withdraws_the_open_questions_an_earlier_session_of_the_thread_left_once_a_new_session_asks_but_not_those_it_asked_again()
 {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t2", Some("s2"));
        let other = id_of(&asked(&t, "s2", "Ship it?"));
        let first = id_of(&asked(&t, "s1", "Ship it?"));
        let second = id_of(&asked(&t, "s1", "Ship it now?"));
        let status = |id: &str| {
            t.env
                .storage
                .question(id)
                .expect("read")
                .expect("question")
                .status
        };
        assert_eq!(status(&first), QuestionStatus::Open);
        end(&t, "s1");
        begin(&t, "s3", "/w", "t1");
        let again = asked(&t, "s3", "Ship it?");
        assert_eq!(
            (again["id"].clone(), again["created"].clone()),
            (json!(first), json!(false))
        );
        assert_eq!(status(&second), QuestionStatus::Open);
        let third = id_of(&asked(&t, "s3", "Ship it today?"));
        assert_eq!(status(&first), QuestionStatus::Open);
        assert_eq!(status(&second), QuestionStatus::Withdrawn);
        assert_eq!(status(&third), QuestionStatus::Open);
        assert_eq!(status(&other), QuestionStatus::Open);
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
    });
}

fn worker(rig: &Rig, id: &str, parent: &str, session: &str) {
    let env = &rig.env;
    env.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: "w".into(),
            repo: None,
            dir: format!("/w/p1/threads/{id}"),
            task: "do part".into(),
            created_by: "owner".into(),
            kind: None,
            parent: Some(parent.into()),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record");
    env.storage.prepare_thread(id, None).expect("prepare");
    begin(rig, session, &format!("/w/p1/threads/{id}"), id);
    set_state(rig, id, ThreadState::Working, Some(session));
}

fn hand(rig: &Rig, session: &str, text: &str) -> Result<Value, String> {
    rig.asks
        .question(
            session,
            Some(&json!({
                "text": text,
                "options": [{ "key": "a", "label": "Yes" }],
                "coordinator": true
            })),
        )
        .map_err(|error| error.message().to_string())
}

fn answer_worker(rig: &Rig, session: &str, id: &str) -> Result<QuestionRecord, String> {
    rig.asks
        .answer_worker(session, Some(&json!({ "id": id, "key": "a" })))
        .map_err(|error| error.message().to_string())
}

// it: hands a worker's question to its coordinator by default, the flag a no-op, and marks it in the context
#[test]
fn hands_a_workers_question_to_its_coordinator_by_default_the_flag_a_no_op_and_marks_it_in_the_context()
 {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        let handed = hand(&t, "s2", "Which name?").expect("hand");
        assert_eq!(handed["coordinator"], true);
        assert_eq!(state_of(&t, "t2"), ThreadState::Blocked);
        let plain = asked(&t, "s2", "Which color?");
        assert_eq!(plain["coordinator"], true);
        assert_eq!(plain.get("escalatedAt"), None);
        let top = hand(&t, "s1", "Ship it?").expect("top-level");
        assert_eq!(top.get("coordinator"), None);
        let context = t
            .asks
            .context(
                &Caller::Session {
                    session_id: "s2".into(),
                },
                Some(&json!({})),
            )
            .expect("context");
        let questions = context["self"]["questions"].as_array().expect("questions");
        assert_eq!(questions.len(), 2);
        assert!(
            questions
                .iter()
                .all(|question| question["coordinator"] == true)
        );
        let listed = t
            .asks
            .context(&Caller::Owner, Some(&json!({})))
            .expect("context");
        let listed = listed["questions"].as_array().expect("questions");
        assert_eq!(listed.len(), 3);
        assert!(listed.iter().all(|question| question["escalated"] == false));
    });
}

// it: lets the coordinator's live session answer a question its worker handed it, and refuses any other question or caller
#[test]
fn lets_the_coordinators_live_session_answer_a_question_its_worker_handed_it_and_refuses_any_other()
{
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        thread(&t, "t3", Some("s3"));
        worker(&t, "t4", "t3", "s4");
        let handed = id_of(&hand(&t, "s2", "Which name?").expect("hand"));
        let owners = id_of(&asked(&t, "s3", "Ship it?"));
        let for_owner = format!(
            "answer-worker refused: question {owners} is not a worker's question for its coordinator"
        );
        assert_eq!(
            answer_worker(&t, "s1", &owners).expect_err("owner's"),
            for_owner
        );
        for session in ["s2", "s3", "s4", "nope"] {
            assert_eq!(
                answer_worker(&t, session, &handed).expect_err("not the coordinator"),
                format!(
                    "answer-worker refused: session {session} is not the coordinator of thread t2"
                )
            );
        }
        assert_eq!(
            answer_worker(&t, "s1", "q-none").expect_err("unknown"),
            "unknown question q-none"
        );
        let answered = answer_worker(&t, "s1", &handed).expect("answer");
        assert_eq!(answered.status, QuestionStatus::Answered);
        assert_eq!(
            answer_worker(&t, "s1", &handed).expect_err("twice"),
            format!("question {handed} is answered")
        );
        t.env.threads.stop().await;
        let prompts = t.env.panes.prompts.borrow();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].id, "s2");
        assert!(
            prompts[0]
                .text
                .starts_with(&format!("Your question {handed} was answered: a (Yes)"))
        );
        drop(prompts);
        let later = id_of(&hand(&t, "s2", "Which color?").expect("hand"));
        end(&t, "s1");
        assert_eq!(
            answer_worker(&t, "s1", &later).expect_err("ended"),
            "answer-worker refused: session s1 is not the coordinator of thread t2"
        );
        assert_eq!(
            answer(&t, json!({ "id": later, "key": "a" })).status,
            QuestionStatus::Answered
        );
    });
}

// it: keeps the chain across the thread's sessions and refuses failed, resolved and agentless threadless sessions
#[test]
fn keeps_the_chain_across_the_threads_sessions_and_refuses_failed_resolved_and_agentless_sessions()
{
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let first = asked(&t, "s1", "Ship it?");
        end(&t, "s1");
        begin(&t, "s2", "/w", "t1");
        let again = asked(&t, "s2", "Ship it?");
        assert_eq!(again["id"], first["id"]);
        assert_eq!(again["created"], false);
        thread(&t, "t2", Some("s3"));
        fail(&t, "t2");
        assert_eq!(
            ask(&t, "s3", "Ship it?").expect_err("failed"),
            "thread t2 is failed: it asks nothing"
        );
        thread(&t, "t3", Some("s4"));
        resolve(&t, "t3");
        assert_eq!(
            ask(&t, "s4", "Ship it?").expect_err("resolved"),
            "thread t3 is resolved: it asks nothing"
        );
        t.env
            .storage
            .begin_session("none", t.env.run_id, "claude", None, None, None, None)
            .expect("none");
        assert_eq!(
            ask(&t, "none", "Ship it?").expect_err("agentless"),
            "session none runs no fleet agent"
        );
        assert_eq!(
            ask(&t, "nope", "Ship it?").expect_err("missing"),
            "session nope runs no fleet agent"
        );
    });
}

// it: leaves a starting thread alone, and blocks it when the handoff promotes it
#[test]
fn leaves_a_starting_thread_alone_and_blocks_it_when_the_handoff_promotes_it() {
    run(async {
        let t = rig();
        thread(&t, "t1", None);
        begin(&t, "s1", "/w", "t1");
        set_state(&t, "t1", ThreadState::Starting, Some("s1"));
        let question = asked(&t, "s1", "Ship it?");
        assert_eq!(state_of(&t, "t1"), ThreadState::Starting);
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
        assert!(
            t.env
                .log()
                .contains(&format!("thread t1 blocked: question {}", id_of(&question)))
        );
    });
}

// it: unblocks the thread before the answer returns, then types the answer into the thread's current session and marks it delivered
#[test]
fn unblocks_the_thread_before_the_answer_returns_then_types_the_answer_into_the_current_session() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let first = id_of(&asked(&t, "s1", "One?"));
        let second = id_of(&asked(&t, "s1", "Two?"));
        end(&t, "s1");
        begin(&t, "s2", "/w", "t1");
        set_state(&t, "t1", ThreadState::Blocked, Some("s2"));
        answer(&t, json!({ "id": first, "key": "a" }));
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
        t.env.threads.stop().await;
        {
            let prompts = t.env.panes.prompts.borrow();
            assert_eq!(prompts.len(), 1);
            assert_eq!(prompts[0].id, "s2");
            assert_eq!(
                prompts[0].text,
                format!("Your question {first} was answered: a (Yes)\nQuestion: One?")
            );
            assert_eq!(prompts[0].wait, Some(false));
        }
        assert_eq!(delivered(&t), 0);
        let reply = answer(&t, json!({ "id": second, "text": "No" }));
        assert_eq!(reply.status, QuestionStatus::Answered);
        assert_eq!(state_of(&t, "t1"), ThreadState::Working);
        assert!(
            t.env
                .log()
                .contains(&format!("thread t1 working: question {second} answered"))
        );
        assert_eq!(t.env.panes.prompts.borrow().len(), 1);
        let pending: Vec<String> = t
            .env
            .storage
            .undelivered_answers()
            .expect("undelivered")
            .into_iter()
            .map(|(_, question)| question.id)
            .collect();
        assert_eq!(pending, vec![second.clone()]);
        let again = asked(&t, "s2", "Two?");
        assert_eq!(again["id"], json!(second));
        assert_eq!(again["status"], "answered");
        assert_eq!(again["answer"]["text"], "No");
        assert_eq!(state_of(&t, "t1"), ThreadState::Working);
    });
}

// it: logs an answer it cannot type once per reason, and the sweep types it later
#[test]
fn logs_an_answer_it_cannot_type_once_per_reason_and_the_sweep_types_it_later() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let question = id_of(&asked(&t, "s1", "Ship it?"));
        let missed = |reason: &str| {
            let line =
                format!("thread t1: the answer to question {question} was not typed: {reason}");
            t.env.log().iter().filter(|entry| **entry == line).count()
        };
        t.env.storage.set_paused(true).expect("pause");
        answer(&t, json!({ "id": question, "key": "b" }));
        wait_for(|| missed("the fleet is paused") == 1, 10_000).await;
        t.env.threads.sweep().await.expect("sweep");
        t.env.storage.set_paused(false).expect("resume");
        end(&t, "s1");
        t.env.threads.sweep().await.expect("sweep");
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(
            missed("no open session; the question-answered wake is off"),
            1
        );
        begin(&t, "s2", "/w", "t1");
        set_state(&t, "t1", ThreadState::Working, Some("s2"));
        let herdr = || {
            Ok(PanePromptResult::RuntimeError {
                code: "E".into(),
                message: "busy".into(),
            })
        };
        t.env.panes.push_reply(herdr());
        t.env.panes.push_reply(herdr());
        t.env
            .panes
            .push_reply(Err(CallError::Other("socket closed".into())));
        t.env.panes.push_reply(Ok(PanePromptResult::Paused));
        for _ in 0..4 {
            t.env.threads.sweep().await.expect("sweep");
        }
        assert_eq!(missed("E: busy"), 1);
        assert_eq!(missed("socket closed"), 1);
        assert_eq!(missed("the fleet is paused"), 2);
        assert_eq!(delivered(&t), 1);
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(delivered(&t), 0);
        assert!(t.env.log().contains(&format!(
            "thread t1: the answer to question {question} was typed"
        )));
        assert_eq!(prompt_ids(&t), vec!["s2"; 5]);
    });
}

fn record_answered(rig: &Rig, id: &str, from: &str) {
    rig.env
        .storage
        .record_question(&NewQuestion {
            id: id.into(),
            from: QuestionFrom::Thread(from.into()),
            project: Some("p1".into()),
            chain: from.into(),
            digest: id.into(),
            session_id: None,
            text: "?".into(),
            options: Vec::new(),
            created_at: "2026-10-17T00:00:00.000Z".into(),
        })
        .expect("record");
}

// it: names why an answer waits: its thread gone, failed, or working with no session; the sweep skips the gone and failed ones
#[test]
fn names_why_an_answer_waits_its_thread_gone_failed_or_working_with_no_session() {
    run(async {
        let t = rig();
        let reply = |id: &str, from: &str| {
            record_answered(&t, id, from);
            answer(&t, json!({ "id": id, "text": "x" }));
        };
        reply("g1", "ghost");
        thread(&t, "t1", None);
        set_state(&t, "t1", ThreadState::Working, None);
        reply("q1", "t1");
        thread(&t, "t2", Some("s2"));
        fail(&t, "t2");
        reply("q2", "t2");
        t.env.threads.stop().await;
        let waits = vec![
            "thread ghost: the answer to question g1 was not typed: the thread is gone".to_string(),
            "thread t1: the answer to question q1 was not typed: no open session; the question-answered wake is off".to_string(),
            "thread t2: the answer to question q2 was not typed: the thread is failed".to_string(),
        ];
        assert_eq!(t.env.log(), waits);
        let fresh = rig();
        thread(&fresh, "t1", None);
        set_state(&fresh, "t1", ThreadState::Working, None);
        record_answered(&fresh, "q1", "t1");
        fresh
            .env
            .storage
            .answer_question(
                "q1",
                &QuestionAnswer {
                    key: None,
                    text: Some("x".into()),
                    at: "2026-10-17T00:00:01.000Z".into(),
                },
            )
            .expect("answer");
        fresh.env.threads.sweep().await.expect("sweep");
        fresh.env.threads.sweep().await.expect("sweep");
        assert_eq!(
            fresh.env.log()[..2],
            [
                waits[1].clone(),
                "thread t1: its session was lost; relaunching it (1 of 2 in a day)".to_string()
            ]
        );
    });
}

// it: never types an answer the answer hook delivered while the sweep was busy with another thread
#[test]
fn never_types_an_answer_the_answer_hook_delivered_while_the_sweep_was_busy_with_another_thread() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t2", Some("s2"));
        let first = id_of(&asked(&t, "s1", "One?"));
        let second = id_of(&asked(&t, "s2", "Two?"));
        t.env.storage.set_paused(true).expect("pause");
        answer(&t, json!({ "id": first, "key": "a" }));
        t.env.storage.set_paused(false).expect("resume");
        wait_for(
            || {
                t.env
                    .log()
                    .iter()
                    .any(|line| line.ends_with("was not typed: the fleet is paused"))
            },
            10_000,
        )
        .await;
        let hold = Done::new();
        *t.env.panes.hold.borrow_mut() = Some(hold.clone());
        answer(&t, json!({ "id": second, "key": "a" }));
        let threads = Rc::clone(&t.env.threads);
        let sweeping = spawn_eager(async move {
            threads.sweep().await.expect("sweep");
        });
        wait_for(|| t.env.panes.prompts.borrow().len() == 2, 10_000).await;
        hold.finish();
        sweeping.wait().await;
        t.env.threads.stop().await;
        assert_eq!(prompt_ids(&t), vec!["s2", "s1"]);
        assert_eq!(delivered(&t), 0);
    });
}

// it: names the thread in the brief's changelog
#[test]
fn names_the_thread_in_the_briefs_changelog() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let question = id_of(&asked(&t, "s1", "Ship it?"));
        answer(&t, json!({ "id": question, "key": "a" }));
        assert_eq!(
            changelog(
                &t.env.storage,
                "2000-01-01T00:00:00.000Z",
                "2100-01-01T00:00:00.000Z"
            )
            .expect("changelog"),
            vec!["p1/s: answered — Ship it? → a".to_string()]
        );
    });
}

// it: skips a thread in flight, types nothing while stopping or paused, and reports a fatal storage error
#[test]
fn skips_a_thread_in_flight_types_nothing_while_stopping_or_paused_and_reports_a_fatal_storage_error()
 {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let first = id_of(&asked(&t, "s1", "One?"));
        let second = id_of(&asked(&t, "s1", "Two?"));
        let hold = Done::new();
        *t.env.panes.hold.borrow_mut() = Some(hold.clone());
        answer(&t, json!({ "id": first, "key": "a" }));
        answer(&t, json!({ "id": second, "key": "a" }));
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(t.env.panes.prompts.borrow().len(), 1);
        hold.finish();
        *t.env.panes.hold.borrow_mut() = None;
        wait_for(|| delivered(&t) == 1, 10_000).await;
        t.env.stopping.set(true);
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(t.env.panes.prompts.borrow().len(), 1);
        t.env.stopping.set(false);
        t.env.storage.set_paused(true).expect("pause");
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(t.env.panes.prompts.borrow().len(), 1);
        t.env.storage.set_paused(false).expect("resume");
        t.env.panes.push_reply(Err(storage_error()));
        let error = t.env.threads.sweep().await.expect_err("storage");
        assert!(matches!(error, CallError::Storage(_)));
        let third = id_of(&asked(&t, "s1", "Three?"));
        t.env.panes.push_reply(Err(storage_error()));
        answer(&t, json!({ "id": third, "key": "a" }));
        wait_for(|| t.env.fatal.borrow().len() == 1, 10_000).await;
        assert_eq!(t.env.fatal.borrow().len(), 1);
    });
}

// it: blocks a thread that asks, shows the question on the board, and types the owner's answer into its pane
#[test]
fn blocks_a_thread_that_asks_shows_the_question_on_the_board_and_types_the_owners_answer_into_its_pane()
 {
    run(async {
        let project_dir = support::keep_dir();
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = fixtures::bound_herdr(&fake.binary, &fake.dir);
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                node_path().display(),
                herdr.display(),
                harness.display()
            )),
            agents: files(&[("alpha.md", &agent_file_default("harness:\n  kind: claude"))]),
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {project_dir}\nthreadHarness:\n  kind: claude"
                )),
            )]),
        });
        let setup = Setup::with_fleet(fleet);
        let mut options = setup.options();
        options.interrupt_sweep_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let socket = setup.socket();
        let owner = |body: Value| {
            let socket = socket.clone();
            async move {
                tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, 30_000))
                    .await
                    .expect("join")
                    .expect("request")
            }
        };
        let started = owner(json!({
            "method": "thread-start",
            "params": { "project": "p1", "slug": "ask", "task": "Ask first." }
        }))
        .await;
        let id = started["result"]["thread"]
            .as_str()
            .expect("id")
            .to_string();
        let session = started["result"]["session"]
            .as_str()
            .expect("session")
            .to_string();
        let fleet_bin = setup
            .data_dir()
            .join("bin")
            .join("fleet")
            .to_string_lossy()
            .into_owned();
        let exec = |args: Vec<String>| {
            let (daemon, session, fleet_bin) = (&daemon, session.clone(), fleet_bin.clone());
            async move {
                let mut argv = vec![fleet_bin];
                argv.extend(args);
                daemon
                    .prompt_pane_session(
                        &session,
                        &format!("exec 0 {}", serde_json::to_string(&argv).expect("json")),
                        60_000,
                        true,
                    )
                    .await
                    .expect("prompt");
                serde_json::from_str::<Value>(
                    &daemon
                        .read_pane_session(&session, "recent", 1)
                        .await
                        .expect("read"),
                )
                .expect("output json")
            }
        };
        let files = Files::new();
        let refused = json!({
            "status": 1,
            "stdout": "",
            "stderr": format!("fleet: session {session} is thread {id}'s and runs no fleet agent\n")
        });
        let remembered = exec(argv(&["remember", "--text-file", &files.file("x")])).await;
        assert_eq!(remembered["status"], json!(0), "{remembered}");
        let stored: Value =
            serde_json::from_str(remembered["stdout"].as_str().expect("stdout")).expect("json");
        assert_eq!(stored["args"]["scope"], json!("project"), "{stored}");
        assert_eq!(
            exec(argv(&["ask", "alpha", "--request-file", &files.file("x")])).await,
            json!({
                "status": 1,
                "stdout": "",
                "stderr": format!(
                    "fleet: thread {id} may not ask alpha: project p1 does not list it in canAsk; use `fleet question`\n"
                )
            })
        );
        assert_eq!(
            exec(argv(&[
                "propose",
                "fake.post",
                "--args-file",
                &files.file("{}"),
                "--summary",
                "s"
            ]))
            .await,
            refused
        );
        let ran = exec(argv(&[
            "question",
            "--text-file",
            &files.file("Ship it?"),
            "--option",
            "a=Yes",
        ]))
        .await;
        let asked: Value =
            serde_json::from_str(ran["stdout"].as_str().expect("stdout")).expect("question json");
        assert_eq!(asked["from"], json!({ "thread": id }));
        let question = asked["id"].as_str().expect("question id").to_string();
        let hidden =
            Snapshot::from_value(owner(json!({ "method": "board" })).await["result"].clone())
                .expect("board shape");
        assert_eq!(need_entries(&hidden), Vec::new());
        let escalated = owner(json!({
            "method": "escalate",
            "params": { "id": question, "text": "Ship it?", "recommend": "a" }
        }))
        .await;
        assert_eq!(escalated["result"]["recommended"], "a", "{escalated}");
        let board =
            Snapshot::from_value(owner(json!({ "method": "board" })).await["result"].clone())
                .expect("board shape");
        assert_eq!(
            need_entries(&board),
            vec![Entry {
                kind: EntryKind::Question,
                id: question.clone(),
                name: "p1/ask".to_string(),
                session: None,
                group: 0,
            }]
        );
        let item = BoardItem::from_value(
            owner(json!({ "method": "item", "params": { "id": question } })).await["result"]
                .clone(),
        )
        .expect("item shape");
        let rows = render_detail(
            &item,
            &DetailOptions {
                width: 80,
                timezone: "Europe/Paris".into(),
            },
        )
        .expect("detail");
        assert_eq!(
            plain(&rows[0]),
            format!("question {question} · from p1/ask · open")
        );
        let title = "fleet: question for you · ask";
        wait_for(
            || {
                fake.notifications()
                    .iter()
                    .any(|shown| shown["title"] == json!(title))
            },
            10_000,
        )
        .await;
        assert_eq!(
            owner(json!({ "method": "jump" })).await,
            json!({ "ok": true, "result": { "session": session, "name": id } })
        );
        let states = || async {
            let board = owner(json!({ "method": "board" })).await;
            board["result"]["threads"]["items"]
                .as_array()
                .expect("items")
                .iter()
                .map(|thread| thread["state"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(states().await, vec![json!("blocked")]);
        let answered = owner(json!({
            "method": "answer-question",
            "params": { "id": question, "key": "a" }
        }))
        .await;
        assert_eq!(answered["ok"], true, "{answered}");
        assert_eq!(answered["result"]["status"], "answered");
        assert_eq!(states().await, vec![json!("working")]);
        let text = format!("Your question {question} was answered: a (Yes)\nQuestion: Ship it?");
        wait_for(
            || {
                fake.calls().iter().any(|call| {
                    call.len() > 3 && call[0] == "agent" && call[1] == "prompt" && call[3] == text
                })
            },
            10_000,
        )
        .await;
        daemon.stop().await.expect("stop");
    });
}

fn withdraw(rig: &Rig, session: &str, id: &str) -> Result<QuestionRecord, String> {
    rig.asks
        .withdraw_question(session, Some(&json!({ "id": id })))
        .map_err(|error| error.message().to_string())
}

fn record_other(rig: &Rig, id: &str, from: QuestionFrom, chain: &str) {
    rig.env
        .storage
        .record_question(&NewQuestion {
            id: id.into(),
            from,
            project: Some("p1".into()),
            chain: chain.into(),
            digest: id.into(),
            session_id: None,
            text: "Which?".into(),
            options: Vec::new(),
            created_at: "2026-10-17T00:00:00.000Z".into(),
        })
        .expect("question");
}

#[test]
fn withdraws_an_open_question_of_its_own_thread_and_unblocks_it_without_typing() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let id = id_of(&asked(&t, "s1", "Ship it?"));
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
        let withdrawn = withdraw(&t, "s1", &id).expect("withdraw");
        assert_eq!(withdrawn.status, QuestionStatus::Withdrawn);
        assert_eq!(withdrawn.id, id);
        assert_eq!(state_of(&t, "t1"), ThreadState::Working);
        assert_eq!(
            withdraw(&t, "s1", &id).expect_err("twice"),
            format!("question {id} is withdrawn")
        );
        t.env.threads.stop().await;
        assert!(prompt_ids(&t).is_empty());
    });
}

#[test]
fn keeps_the_thread_blocked_while_another_question_stays_open() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let first = id_of(&asked(&t, "s1", "First?"));
        let second = id_of(&asked(&t, "s1", "Second?"));
        withdraw(&t, "s1", &first).expect("withdraw");
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
        withdraw(&t, "s1", &second).expect("withdraw");
        assert_eq!(state_of(&t, "t1"), ThreadState::Working);
    });
}

#[test]
fn refuses_to_withdraw_a_breaker_answered_agent_or_foreign_question() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t2", Some("s2"));
        record_other(
            &t,
            "qb",
            QuestionFrom::Thread("t1".into()),
            "breaker:rotated",
        );
        record_other(&t, "qr", QuestionFrom::Thread("t1".into()), "relay:go:abc");
        record_other(&t, "qa", QuestionFrom::Agent("alpha".into()), "alpha");
        let foreign = id_of(&asked(&t, "s2", "Not yours?"));
        let done = id_of(&asked(&t, "s1", "Answered?"));
        answer(&t, json!({ "id": done, "key": "a" }));
        let refused = |why: &str| format!("withdraw-question refused: {why}");
        assert_eq!(
            withdraw(&t, "s1", "qb").expect_err("breaker"),
            refused("question qb is the owner's to answer")
        );
        assert_eq!(
            withdraw(&t, "s1", "qr").expect_err("relay"),
            refused("question qr is the owner's to answer")
        );
        assert_eq!(
            withdraw(&t, "s1", "qa").expect_err("agent"),
            refused("question qa is not a question of thread t1")
        );
        assert_eq!(
            withdraw(&t, "s1", &foreign).expect_err("foreign"),
            refused(&format!(
                "question {foreign} is not a question of thread t1"
            ))
        );
        assert_eq!(
            withdraw(&t, "s1", &done).expect_err("answered"),
            format!("question {done} is answered")
        );
        assert_eq!(
            withdraw(&t, "s1", "q-none").expect_err("unknown"),
            "unknown question q-none"
        );
        assert_eq!(
            t.env
                .storage
                .question("qb")
                .expect("read")
                .expect("q")
                .status,
            QuestionStatus::Open
        );
    });
}

#[test]
fn refuses_to_withdraw_for_a_replaced_ended_agent_or_unknown_session() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t2", Some("s2"));
        let id = id_of(&asked(&t, "s1", "Ship it?"));
        let other = id_of(&asked(&t, "s2", "Other?"));
        begin(&t, "s1b", "/w/p1/threads/t1", "t1");
        t.env
            .storage
            .begin_session(
                "sa",
                t.env.run_id,
                "claude",
                None,
                Some("alpha"),
                None,
                None,
            )
            .expect("agent session");
        let refused = |session: &str| {
            format!(
                "withdraw-question refused: session {session} is not the open session of a thread"
            )
        };
        for session in ["s1b", "sa", "nope"] {
            assert_eq!(
                withdraw(&t, session, &id).expect_err("refused"),
                refused(session)
            );
        }
        end(&t, "s2");
        assert_eq!(
            withdraw(&t, "s2", &other).expect_err("ended"),
            refused("s2")
        );
        assert_eq!(
            t.env
                .storage
                .question(&id)
                .expect("read")
                .expect("q")
                .status,
            QuestionStatus::Open
        );
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
    });
}

#[test]
fn reopens_a_withdrawn_question_asked_again_and_blocks_the_thread() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let id = id_of(&asked(&t, "s1", "Ship it?"));
        withdraw(&t, "s1", &id).expect("withdraw");
        assert_eq!(state_of(&t, "t1"), ThreadState::Working);
        begin(&t, "s2", "/w/p1/threads/t1", "t1");
        set_state(&t, "t1", ThreadState::Working, Some("s2"));
        let again = asked(&t, "s2", "Ship it?");
        assert_eq!(again["id"], json!(id));
        assert_eq!(again["status"], "open");
        assert_eq!(again["created"], false);
        assert_eq!(state_of(&t, "t1"), ThreadState::Blocked);
        let pane = t
            .env
            .storage
            .pane_questions("2999-01-01T00:00:00.000Z")
            .expect("pane questions")
            .into_iter()
            .find(|pane| pane.question.id == id)
            .expect("listed");
        assert_eq!(pane.session_id, "s2");
    });
}

fn escalate(rig: &Rig, params: Value) -> Result<QuestionRecord, String> {
    rig.asks
        .escalate(Some(&params))
        .map_err(|error| error.message().to_string())
}

// it: escalates a discussion's question and the interlocutor's own at creation, with its text
#[test]
fn escalates_a_discussions_question_and_the_interlocutors_own_at_creation() {
    run(async {
        let t = rig();
        t.env
            .storage
            .record_thread(&NewThread {
                id: "d1".into(),
                project: "p1".into(),
                slug: "talk".into(),
                repo: None,
                dir: "/w/p1/threads/d1".into(),
                task: "talk".into(),
                created_by: "owner".into(),
                kind: Some(fleet::storage::db::ThreadKind::Discussion),
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record");
        t.env.storage.prepare_thread("d1", None).expect("prepare");
        begin(&t, "sd", "/w/p1/threads/d1", "d1");
        set_state(&t, "d1", ThreadState::Working, Some("sd"));
        let discussion = asked(&t, "sd", "Which way?");
        assert_eq!(discussion["escalation"], "Which way?");
        assert!(discussion["escalatedAt"].is_string());
        let first = id_of(&discussion);
        withdraw(&t, "sd", &first).expect("withdraw");
        let again = asked(&t, "sd", "Which way?");
        assert_eq!(id_of(&again), first);
        assert_eq!(again["escalation"], "Which way?");
        assert!(again["escalatedAt"].is_string());
        assert!(
            t.env
                .storage
                .decider_questions(10)
                .expect("decider")
                .is_empty()
        );
        t.env
            .storage
            .begin_session(
                "sx",
                t.env.run_id,
                "claude",
                None,
                Some(fleet::daemon::exchange::INTERLOCUTOR),
                None,
                None,
            )
            .expect("session");
        let chief = asked(&t, "sx", "Which one?");
        assert_eq!(chief["escalation"], "Which one?");
        thread(&t, "t1", Some("s1"));
        let plain = asked(&t, "s1", "Ship it?");
        assert_eq!(plain.get("escalatedAt"), None);
    });
}

// it: escalates an open question with a rephrasing and a recommended option, refuses the rest
#[test]
fn escalates_an_open_question_with_a_recommendation_and_refuses_the_rest() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let id = id_of(&asked(&t, "s1", "Ship it?"));
        assert_eq!(
            escalate(&t, json!({ "id": id, "text": "" })).expect_err("empty"),
            "escalation text must be 1 to 2000 bytes"
        );
        assert_eq!(
            escalate(&t, json!({ "id": id, "text": "x".repeat(2001) })).expect_err("long"),
            "escalation text must be 1 to 2000 bytes"
        );
        assert!(
            escalate(&t, json!({ "id": id, "text": "Ship?", "recommend": "z" }))
                .expect_err("key")
                .starts_with("recommend must be one of the options")
        );
        let escalated =
            escalate(&t, json!({ "id": id, "text": "Ship?", "recommend": "a" })).expect("escalate");
        assert_eq!(escalated.escalation.as_deref(), Some("Ship?"));
        assert_eq!(escalated.recommended.as_deref(), Some("a"));
        assert!(escalated.escalated_at.is_some());
        assert_eq!(
            escalate(&t, json!({ "id": "nope", "text": "x" })).expect_err("unknown"),
            "unknown question nope"
        );
        let bare = t
            .env
            .storage
            .record_question(&NewQuestion {
                id: "qbare".into(),
                from: QuestionFrom::Agent("alpha".into()),
                project: None,
                chain: "c".into(),
                digest: "c".into(),
                session_id: None,
                text: "No options?".into(),
                options: Vec::new(),
                created_at: "2026-10-27T00:00:00.000Z".into(),
            })
            .expect("record");
        assert_eq!(
            escalate(
                &t,
                json!({ "id": bare.0.id, "text": "x", "recommend": "a" })
            )
            .expect_err("no options"),
            "question qbare has no options to recommend"
        );
        answer(&t, json!({ "id": id, "key": "a" }));
        assert_eq!(
            escalate(&t, json!({ "id": id, "text": "late" })).expect_err("answered"),
            format!("question {id} is not open")
        );
    });
}

#[test]
fn refuses_bare_and_ambiguous_escalations_without_changing_the_question() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let id = id_of(&asked(&t, "s1", "Ship it?"));
        for params in [
            json!({ "id": id, "text": "Ship?" }),
            json!({ "id": id, "text": "Ship?", "recommend": "a", "recommendText": "Wait" }),
        ] {
            assert!(
                escalate(&t, params)
                    .expect_err("recommendation required")
                    .contains("exactly one of --recommend or --recommend-text")
            );
            let stored = t
                .env
                .storage
                .question(&id)
                .expect("read")
                .expect("question");
            assert!(stored.escalated_at.is_none());
        }
    });
}

#[test]
fn persists_a_text_recommendation_and_accepts_it_as_the_owners_answer() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let question = t
            .asks
            .question("s1", Some(&json!({ "text": "What next?" })))
            .expect("ask");
        let id = id_of(&question);
        for text in [
            "".to_string(),
            " ".to_string(),
            "\u{200d}".to_string(),
            "\u{200b} \u{fe0f}".to_string(),
            "\u{e0100}".to_string(),
            "\u{034f}".to_string(),
            "\u{115f}".to_string(),
            "Wa\u{202e}it".to_string(),
            "x".repeat(2001),
        ] {
            assert!(
                escalate(
                    &t,
                    json!({ "id": id, "text": "What next?", "recommendText": text })
                )
                .is_err(),
                "invalid recommendation"
            );
        }
        let advice = "Wait until Monday";
        escalate(
            &t,
            json!({ "id": id, "text": "What next?", "recommendText": advice }),
        )
        .expect("text recommendation");
        let stored = t
            .env
            .storage
            .question(&id)
            .expect("read")
            .expect("question");
        assert_eq!(
            serde_json::to_value(stored).expect("json")["recommendedText"],
            advice
        );
        let answered = answer(&t, json!({ "id": id, "text": advice }));
        assert_eq!(
            answered.answer.expect("answer").text.as_deref(),
            Some(advice)
        );
        assert_eq!(answered.answered_by.as_deref(), Some("owner"));
    });
}

// it: records who answered: the owner, a coordinator thread, or the interlocutor
#[test]
fn records_who_answered() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        let handed = id_of(&asked(&t, "s2", "Which name?"));
        let by_coordinator = answer_worker(&t, "s1", &handed).expect("answer");
        assert_eq!(by_coordinator.answered_by.as_deref(), Some("thread:t1"));
        let own = id_of(&asked(&t, "s1", "Ship it?"));
        assert_eq!(
            answer(&t, json!({ "id": own, "key": "a" }))
                .answered_by
                .as_deref(),
            Some("owner")
        );
    });
}

#[test]
fn refuses_a_thread_answering_its_own_question_and_lets_another_coordinator_answer_it() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t3", Some("s3"));
        let own = id_of(&asked(&t, "s1", "Ship it?"));
        let by = |session: &str| {
            t.asks
                .answer_by(
                    &support::as_session(session),
                    Some(&json!({ "id": own, "key": "a" })),
                )
                .map_err(|error| error.message().to_string())
        };
        assert_eq!(
            by("s1").expect_err("own"),
            format!(
                "answer-question refused: question {own} is thread t1's own; the owner or the interlocutor answers it"
            )
        );
        assert_eq!(
            t.env
                .storage
                .question(&own)
                .expect("read")
                .expect("row")
                .status,
            QuestionStatus::Open
        );
        assert_eq!(
            by("s3").expect("other").answered_by.as_deref(),
            Some("thread:t3")
        );
    });
}

#[test]
fn gives_a_workers_question_to_the_decider_once_its_coordinator_failed() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        set_state(&t, "t1", ThreadState::Failed, None);
        let id = id_of(&asked(&t, "s2", "Which name?"));
        let question = t.env.storage.question(&id).expect("read").expect("row");
        assert!(!question.coordinator);
        let given: Vec<String> = t
            .env
            .storage
            .decider_questions(10)
            .expect("decider")
            .into_iter()
            .map(|question| question.id)
            .collect();
        assert_eq!(given, vec![id]);
    });
}

// it: lets the owner and the chief answer a question handed to a coordinator that has since resolved, and keeps an open coordinator's question to that coordinator
#[test]
fn lets_the_owner_and_the_chief_answer_an_orphan_workers_question() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        thread(&t, "t3", Some("s3"));
        worker(&t, "t4", "t3", "s4");
        let first = id_of(&hand(&t, "s2", "Which name?").expect("hand"));
        let second = id_of(&hand(&t, "s2", "Which color?").expect("hand"));
        let neighbor = id_of(&hand(&t, "s4", "Which size?").expect("hand"));
        end(&t, "s1");
        resolve(&t, "t1");
        assert!(
            t.env
                .storage
                .question(&first)
                .expect("read")
                .expect("row")
                .coordinator
        );
        assert_eq!(
            answer(&t, json!({ "id": first, "key": "a" }))
                .answered_by
                .as_deref(),
            Some("owner")
        );
        t.env
            .storage
            .begin_session(
                "chief",
                t.env.run_id,
                "claude",
                None,
                Some(fleet::daemon::exchange::INTERLOCUTOR),
                None,
                None,
            )
            .expect("chief");
        let by_chief = t
            .asks
            .answer_by(
                &support::as_session("chief"),
                Some(&json!({ "id": second, "key": "a" })),
            )
            .expect("chief answers");
        assert_eq!(by_chief.status, QuestionStatus::Answered);
        assert_eq!(
            answer_worker(&t, "s3", &neighbor)
                .expect("coordinator")
                .status,
            QuestionStatus::Answered
        );
    });
}

// it: refuses a coordinator's answer once it failed with its session still open, and still lets an open coordinator answer
#[test]
fn refuses_the_answer_of_a_failed_coordinator_with_an_open_session() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        thread(&t, "t3", Some("s3"));
        worker(&t, "t4", "t3", "s4");
        let handed = id_of(&hand(&t, "s2", "Which name?").expect("hand"));
        let neighbor = id_of(&hand(&t, "s4", "Which size?").expect("hand"));
        fail(&t, "t1");
        let refused = answer_worker(&t, "s1", &handed).expect_err("refused");
        assert!(refused.contains("fleet answer-question"), "{refused}");
        assert_eq!(
            t.env
                .storage
                .question(&handed)
                .expect("read")
                .expect("row")
                .status,
            QuestionStatus::Open
        );
        assert_eq!(
            answer_worker(&t, "s3", &neighbor).expect("open").status,
            QuestionStatus::Answered
        );
    });
}

// it: shows an orphan worker without its dead coordinator in the thread recall, and keeps the parent of a worker of an open coordinator
#[test]
fn recalls_an_orphan_worker_as_top_level() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        worker(&t, "t2", "t1", "s2");
        thread(&t, "t3", Some("s3"));
        worker(&t, "t4", "t3", "s4");
        resolve(&t, "t1");
        let recall = |id: &str| {
            fleet::daemon::routing::recall(
                &t.env.storage,
                &fleet::peer::caller::Caller::Owner,
                Some(&json!({ "thread": id })),
            )
            .expect("recall")
            .expect("some")
        };
        assert_eq!(recall("t2")["thread"]["parent"], Value::Null);
        assert_eq!(recall("t4")["thread"]["parent"], "t3");
    });
}

fn plan_ask(rig: &Rig, session: &str) -> Result<Value, String> {
    rig.asks
        .question(
            session,
            Some(&json!({
                "text": "Plan: edit a.rs",
                "options": [{ "key": "go", "label": "Go" }],
                "plan": true
            })),
        )
        .map_err(|error| error.message().to_string())
}

// it: escalates a plan question at creation to the owner, outside the coordinator and the decider, and refuses it from a thread without plan
#[test]
fn escalates_a_plan_question_at_creation_and_refuses_it_from_a_thread_without_plan() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t2", Some("s2"));
        t.env.storage.set_thread_plan("t1").expect("plan");
        assert_eq!(
            plan_ask(&t, "s2").unwrap_err(),
            "question refused: --plan is for a thread started with --plan"
        );
        let database = std::path::Path::new(&t.env.dir).join("fleet.sqlite");
        common::orders::carry(&database, "o1", "t1", "/r/a", "feat/y");
        assert_eq!(
            plan_ask(&t, "s1").unwrap_err(),
            "question refused: nobody approves the plan of order o1; write PLAN.md, then run `fleet order plan`"
        );
        common::orders::close(&database, "o1");
        let id = id_of(&plan_ask(&t, "s1").expect("plan question"));
        let question = t.env.storage.question(&id).expect("read").expect("row");
        assert!(question.escalated_at.is_some());
        assert_eq!(
            question.escalation.as_deref(),
            Some(format!("Plan review: {}", question.text).as_str())
        );
        assert!(!question.coordinator);
        assert!(
            t.env
                .storage
                .decider_questions(10)
                .expect("decider")
                .is_empty()
        );
    });
}

// it: refuses every non-owner answer to a plan question and accepts the owner's
#[test]
fn only_the_owner_answers_a_plan_question() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        thread(&t, "t3", Some("s3"));
        t.env.storage.set_thread_plan("t1").expect("plan");
        let id = id_of(&plan_ask(&t, "s1").expect("plan question"));
        let refused = t
            .asks
            .answer_by(
                &support::as_session("s3"),
                Some(&json!({ "id": id, "key": "go" })),
            )
            .expect_err("refused");
        assert_eq!(
            refused.message(),
            format!(
                "answer-question refused: question {id} is a plan review; only the owner answers it"
            )
        );
        assert_eq!(
            t.env
                .storage
                .question(&id)
                .expect("read")
                .expect("row")
                .status,
            QuestionStatus::Open
        );
        let answered = answer(&t, json!({ "id": id, "key": "go" }));
        assert_eq!(answered.answered_by.as_deref(), Some("owner"));
    });
}

// it: re-asking an answered ordinary question with --plan opens a new plan question and keeps the gate
#[test]
fn a_plan_reask_of_an_answered_question_does_not_launder_the_gate() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        t.env.storage.set_thread_plan("t1").expect("plan");
        let plain = t
            .asks
            .question(
                "s1",
                Some(&json!({
                    "text": "Plan: edit a.rs",
                    "options": [{ "key": "go", "label": "Go" }]
                })),
            )
            .expect("ordinary question");
        let plain_id = id_of(&plain);
        let answer = fleet::storage::db::QuestionAnswer {
            key: Some("go".into()),
            text: None,
            at: "2026-10-29T00:00:00.000Z".into(),
        };
        assert!(
            t.env
                .storage
                .answer_question_by(&plain_id, &answer, "interlocutor")
                .expect("answer")
        );
        let planned = id_of(&plan_ask(&t, "s1").expect("plan question"));
        assert_ne!(planned, plain_id);
        let question = t
            .env
            .storage
            .question(&planned)
            .expect("read")
            .expect("row");
        assert_eq!(question.status, QuestionStatus::Open);
        assert!(t.env.storage.is_plan_question(&planned).expect("plan"));
        assert!(!t.env.storage.is_plan_question(&plain_id).expect("plain"));
        assert!(!t.env.storage.plan_answered("t1").expect("gate"));
    });
}

fn owner_choice(t: &Rig, session: &str, text: &str) -> Value {
    let q = asked(t, session, text);
    escalate(t, json!({"id":q["id"],"text":text,"recommend":"a"})).unwrap();
    let v = fleet::daemon::routing::recall(
        &t.env.storage,
        &Caller::Owner,
        Some(&json!({"question":q["id"]})),
    )
    .unwrap()
    .unwrap();
    assert!(
        v["question"]["grouping"]
            .as_str()
            .unwrap()
            .contains("fleet question --group")
    );
    assert!(v["question"]["seen"].is_string(), "{v}");
    json!({"id":q["id"],"seen":v["question"]["seen"],"mode":"single"})
}

fn linked(t: &Rig) -> Value {
    thread(t, "root", Some("s1"));
    worker(t, "child", "root", "s2");
    let a = owner_choice(t, "s1", "Exporter ?");
    let b = owner_choice(t, "s1", "Infobulle ?");
    let mut c = owner_choice(t, "s2", "Contacts et Dossiers ?");
    c["mode"] = json!("multiple");
    c["min"] = json!(1);
    c["max"] = json!(2);
    json!({"request":"mcp-1","title":"Export","members":[a,b,c]})
}

#[test]
fn chief_links_open_escalations_once_in_one_mission() {
    use fleet::daemon::decisions::{index, register};
    run(async {
        let t = rig();
        let db = &t.env.storage;
        let input = linked(&t);
        let command = format!("fleet question --group '{input}'");
        assert!(fleet::harness::allow::allowed(
            &fleet::daemon::shows::chief_rules(),
            "Bash",
            &command,
            &[]
        ));
        db.begin_session(
            "oneshot",
            t.env.run_id,
            "claude",
            None,
            Some("chief-of-staff"),
            None,
            None,
        )
        .unwrap();
        let chief = support::as_session("oneshot");
        let register_as = |c: &Caller, v: &Value| register(db, c, Some(v.clone()));
        thread(&t, "other", Some("s3"));
        for c in ["s3", "s2", "unknown"] {
            assert!(register_as(&support::as_session(c), &input).is_err());
        }
        let mut bad = input.clone();
        bad["members"][2]["seen"] = json!("old");
        assert!(register_as(&chief, &bad).is_err());
        bad["members"][2] = input["members"][0].clone();
        assert!(register_as(&chief, &bad).is_err());
        bad["members"][2] = owner_choice(&t, "s3", "Different mission");
        assert!(register_as(&chief, &bad).is_err());
        let res = register_as(&chief, &input).unwrap();
        assert_eq!(register_as(&chief, &input).unwrap(), res);
        assert!(register_as(&chief, &bad).is_err());
        assert!(register_as(&Caller::Owner, &input).is_err());
        let rows = index(db, 0).unwrap();
        assert_eq!(rows["items"].as_array().unwrap().len(), 2);
        let item = rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == res["id"])
            .unwrap();
        assert_eq!(item["members"].as_array().unwrap().len(), 3);
        assert_eq!(item["text"], "Export");
        assert_eq!(item["actionable"], true);
    });
}

#[test]
fn no_group_if_the_minimum_answers_already_exceed_one_wake() {
    run(async {
        let t = rig();
        thread(&t, "root", Some("s1"));
        let mut members = vec![];
        for n in 0..5 {
            let choices = (0..10)
                .map(|k| json!({"key":format!("k{k}"),"label":"x".repeat(200)}))
                .collect::<Vec<_>>();
            let q = t
                .asks
                .question(
                    "s1",
                    Some(&json!({"text":format!("choice {n}"),"options":choices})),
                )
                .unwrap();
            let q = escalate(&t, json!({"id":q["id"],"text":"choose","recommend":"k1"})).unwrap();
            members.push(json!({"id":q.id,"seen":fleet::daemon::shows::question_seen(&q),"mode":"multiple","min":10,"max":10}));
        }
        let register = |members: &[Value]| {
            fleet::daemon::decisions::register(
                &t.env.storage,
                &Caller::Owner,
                Some(json!({"request":"m","title":"Choices","members":members})),
            )
        };
        assert!(
            register(&members)
                .unwrap_err()
                .message()
                .contains("too long")
        );
        register(&members[..3]).unwrap();
    });
}

fn prepare_decision(t: &Rig) -> Value {
    use fleet::daemon::decisions::{read, register};
    let input = linked(t);
    let db = &t.env.storage;
    let group = register(db, &Caller::Owner, Some(input)).unwrap();
    let epoch = db.journal_epoch().unwrap();
    let detail = read(db, Some(json!({"epoch":epoch,"id":group["id"]}))).unwrap();
    assert_eq!(detail["state"], "open");
    let q = &detail["questions"];
    json!({"operation":"op","id":group["id"],"epoch":epoch,"revision":detail["revision"],"answers":[
        {"id":q[0]["id"],"keys":["a"],"text":"Keep this note"},
        {"id":q[1]["id"],"keys":[],"text":"Tooltip"},
        {"id":q[2]["id"],"keys":["a","b"],"text":"Both"}
    ]})
}

#[test]
fn r07_atomic_submit_rolls_back_last_member_and_replay_never_dispatches_again() {
    use fleet::daemon::decisions::{read, submit};
    run(async {
        let t = rig();
        let data = prepare_decision(&t);
        let db = &t.env.storage;
        let sent = std::cell::RefCell::new(Vec::new());
        let send = |d: &Value| {
            submit(db, Some(d.clone()), |thread, q| {
                sent.borrow_mut().push((thread.to_string(), q.id.clone()));
                Ok(())
            })
        };
        let lookup = || read(db, Some(json!({"epoch":data["epoch"],"operation":"op"}))).unwrap();
        let a = data["answers"].as_array().unwrap();
        for bad in [
            json!({"keys":["a","a"]}),
            json!({"keys":["z"]}),
            json!({"keys":[]}),
            json!({"id":a[0]["id"]}),
        ] {
            let mut item = data.clone();
            for (key, value) in bad.as_object().unwrap() {
                item["answers"][2][key] = value.clone()
            }
            assert!(send(&item).is_err());
        }
        let mut partial = data.clone();
        partial["answers"].as_array_mut().unwrap().pop();
        assert!(send(&partial).is_err());
        let mut stale = data.clone();
        stale["revision"] = json!("earlier");
        assert_eq!(send(&stale).unwrap()["state"], "conflict");
        db.set_paused(true).unwrap();
        assert!(send(&data).is_err());
        db.set_paused(false).unwrap();
        let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
        raw.execute_batch("CREATE TRIGGER reject_last BEFORE UPDATE OF status ON questions WHEN OLD.from_thread='child' BEGIN SELECT RAISE(IGNORE); END;").unwrap();
        assert_eq!(send(&data).unwrap()["state"], "conflict");
        assert!(sent.borrow().is_empty());
        assert_eq!(lookup()["state"], "absent");
        for row in a {
            assert_eq!(
                db.question(&id_of(row)).unwrap().unwrap().status,
                QuestionStatus::Open
            );
        }
        raw.execute_batch("DROP TRIGGER reject_last").unwrap();
        let receipt = send(&data).unwrap();
        assert_eq!(receipt["state"], "committed");
        assert_eq!(receipt["recipients"].as_array().unwrap().len(), 2);
        assert_eq!(lookup(), receipt);
        db.set_paused(true).unwrap();
        assert_eq!(send(&data).unwrap(), receipt);
        assert_eq!(sent.borrow().len(), 2);
        let mut mismatch = data.clone();
        mismatch["answers"][1]["text"] = json!("different");
        assert!(send(&mismatch).is_err());
        assert_eq!(
            raw.query_row(
                "SELECT COUNT(*) FROM journal WHERE kind='question' AND text LIKE 'answered %'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            3
        );
    });
}

#[test]
fn r08_outside_answer_invalidates_the_whole_draft_and_leaves_singles() {
    use fleet::daemon::decisions::{index, read, submit};
    run(async {
        let t = rig();
        let data = prepare_decision(&t);
        let db = &t.env.storage;
        assert!(
            t.asks
                .answer_question(Some(&json!({"id":data["answers"][2]["id"],"key":"a"})))
                .unwrap_err()
                .message()
                .contains("Desktop")
        );
        let id = &data["answers"][0]["id"];
        let seen = fleet::daemon::shows::question_seen(
            &db.question(id.as_str().unwrap()).unwrap().unwrap(),
        );
        answer(&t, json!({"id":id,"seen":seen,"key":"b"}));
        let result = submit(db, Some(data.clone()), |_, _| panic!("stale")).unwrap();
        assert_eq!(result["state"], "conflict");
        assert_eq!(result["questions"][0]["answer"]["key"], "b");
        assert_eq!(index(db, 0).unwrap()["items"].as_array().unwrap().len(), 2);
        let survivor = &data["answers"][1]["id"];
        let single = read(db, Some(json!({"epoch":data["epoch"],"id":survivor}))).unwrap();
        assert_eq!(single["replaces"], data["id"]);
        assert_eq!(single["state"], "open");
        let request = json!({"epoch":data["epoch"],"id":survivor,"operation":"single","revision":single["revision"],"answers":[data["answers"][1]]});
        assert_eq!(
            submit(db, Some(request), |_, _| Ok(())).unwrap()["state"],
            "committed"
        );
    });
}

#[test]
fn r07_outbox_restarts_only_unconfirmed_recipients() {
    use fleet::daemon::decisions::{read, submit};
    run(async {
        let t = rig();
        let data = prepare_decision(&t);
        let db = &t.env.storage;
        submit(db, Some(data.clone()), |_, _| Ok(())).unwrap();
        let reopened = open_storage(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
        assert_eq!(reopened.undelivered_answers().unwrap().len(), 2);
        let q = &data["answers"];
        reopened.mark_delivered(&id_of(&q[2])).unwrap();
        reopened.close().unwrap();
        assert_eq!(db.undelivered_answers().unwrap().len(), 1);
        t.env.threads.sweep().await.unwrap();
        t.env.threads.sweep().await.unwrap();
        let prompts = t.env.panes.prompts.borrow();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].id, "s1");
        assert!(prompts[0].text.contains("Keep this note") && prompts[0].text.contains("Tooltip"));
        assert!(!prompts[0].text.contains("Both"));
        assert_eq!(
            db.thread("root").unwrap().unwrap().state,
            ThreadState::Working
        );
        for id in 0..3 {
            assert!(db.delivered(&id_of(&q[id])).unwrap())
        }
        let lookup = || read(db, Some(json!({"epoch":data["epoch"],"operation":"op"}))).unwrap();
        assert!(
            lookup()["recipients"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["state"] == "delivered")
        );
    });
}

#[test]
fn r07_live_batch_fits_exactly_and_receipts_outlive_retention() {
    use fleet::daemon::decisions::{read, submit};
    run(async {
        let t = rig();
        let db = &t.env.storage;
        let mut data = prepare_decision(&t);
        let frame = format!(
            "Fleet: owner answers. Read each question with fleet context --question <id>.\n{}: \n{}: \n",
            data["answers"][0]["id"].as_str().unwrap(),
            data["answers"][1]["id"].as_str().unwrap()
        );
        let last = "b".repeat(7800 - frame.len() - 3900);
        data["answers"][0]["keys"] = json!([]);
        data["answers"][0]["text"] = json!("🙂".repeat(1950));
        data["answers"][1]["text"] = json!(format!("{last}x"));
        let send = |data: &Value| {
            submit(db, Some(data.clone()), |id, q| {
                if id == "root" {
                    t.env.threads.answered(id, q)?;
                }
                Ok(())
            })
        };
        assert!(send(&data).unwrap_err().message().contains("too long"));
        data["answers"][1]["text"] = json!(last);
        send(&data).unwrap();
        wait_for(|| db.delivered(&id_of(&data["answers"][0])).unwrap(), 10000).await;
        assert!(
            t.env
                .panes
                .prompts
                .borrow()
                .iter()
                .any(|p| p.text.encode_utf16().count() == 7800 && p.text.contains(&last))
        );
        let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
        raw.execute_batch("UPDATE sessions SET ended_at='2024-01-01T00:00:00Z'; UPDATE threads SET state='resolved',resolved_at='2024-01-01T00:00:00Z',session_id=NULL").unwrap();
        let threads = db.thread_prune_page("", 5).unwrap().0;
        let removed = db
            .prune_threads(
                &threads,
                &["child".into()].into_iter().collect(),
                i64::MAX,
                false,
            )
            .unwrap();
        assert_eq!(removed.removed, ["child"], "{removed:?}");
        db.prune("2099-01-01T00:00:00Z").unwrap();
        assert!(db.question(&id_of(&data["answers"][0])).unwrap().is_none());
        let receipt = read(db, Some(json!({"epoch":data["epoch"],"operation":"op"}))).unwrap();
        assert_eq!(receipt["recipients"][0]["state"], "unreachable");
        assert_eq!(receipt["recipients"][1]["state"], "delivered");
        assert_eq!(
            submit(db, Some(data), |_, _| panic!("replay")).unwrap(),
            receipt
        );
    });
}

#[test]
fn r08_replacements_follow_real_escalation_and_withdrawal() {
    use fleet::daemon::decisions::{read, register, submit};
    run(async {
        let t = rig();
        let db = &t.env.storage;
        let old = prepare_decision(&t);
        let first = id_of(&old["answers"][0]);
        let second = id_of(&old["answers"][1]);
        let changed = escalate(
            &t,
            json!({"id":first,"text":"Masquer ou griser ?","recommend":"b"}),
        )
        .unwrap();
        let stale = submit(db, Some(old.clone()), |_, _| panic!("stale")).unwrap();
        assert_eq!(stale["state"], "conflict");
        assert_eq!(stale["questions"][0]["recommended"], "b");
        assert_eq!(
            stale["questions"][0]["seen"],
            fleet::daemon::shows::question_seen(&changed)
        );
        withdraw(&t, "s1", &first).unwrap();
        let new = t
            .asks
            .question(
                "s1",
                Some(&json!({"text":"Exporter ?","options":[
                    {"key":"a","label":"Avec icône"},{"key":"b","label":"No"}
                ]})),
            )
            .unwrap();
        assert_ne!(id_of(&new), first);
        let q = escalate(
            &t,
            json!({"id":new["id"],"text":"Exporter ?","recommend":"a"}),
        )
        .unwrap();
        let ctx =
            fleet::daemon::routing::recall(db, &Caller::Owner, Some(&json!({"question":q.id})))
                .unwrap()
                .unwrap();
        let replaces = &ctx["question"]["decisions"][0]["id"];
        assert_eq!(replaces, &old["id"]);
        let group = register(
            db,
            &Caller::Owner,
            Some(
                json!({"request":"mcp-2","title":"Revised","replaces":replaces,"members":[
                    {"id":q.id,"seen":ctx["question"]["seen"],"mode":"single"},
                    {"id":second,"seen":stale["questions"][1]["seen"],"mode":"single"}
                ]}),
            ),
        )
        .unwrap();
        let conflict = submit(db, Some(old.clone()), |_, _| panic!("stale")).unwrap();
        assert_eq!(conflict["questions"][0]["status"], "withdrawn");
        assert_eq!(conflict["successor"], group["id"]);
        let current = read(db, Some(json!({"epoch":old["epoch"],"id":group["id"]}))).unwrap();
        assert_eq!(current["state"], "open");
        assert_eq!(current["replaces"], old["id"]);
        assert_eq!(current["questions"][0]["options"][0]["label"], "Avec icône");
        assert_eq!(current["questions"][1]["status"], "open");
        assert_eq!(delivered(&t), 0);
    });
}

#[test]
fn r07_coordinator_can_group_but_cannot_reopen_an_answered_member() {
    use fleet::daemon::decisions::{read, register, submit};
    run(async {
        let t = rig();
        let db = &t.env.storage;
        let input = linked(&t);
        let id = register(db, &support::as_session("s1"), Some(input)).unwrap();
        let epoch = db.journal_epoch().unwrap();
        let detail = read(db, Some(json!({"epoch":epoch, "id":id["id"]}))).unwrap();
        let qs = detail["questions"].as_array().unwrap();
        let answers = qs
            .iter()
            .map(|q| json!({"id":q["id"], "keys":["a"]}))
            .collect::<Vec<_>>();
        let data = json!({"epoch":epoch, "id":id["id"], "revision":detail["revision"], "operation":"op", "answers":answers});
        submit(db, Some(data), |_, _| Ok(())).unwrap();
        for (i, text) in ["Exporter ?", "Infobulle ?"].iter().enumerate() {
            let again = asked(&t, "s1", text);
            assert_eq!(again["id"], qs[i]["id"]);
            assert_eq!(again["status"], "answered");
            assert!(withdraw(&t, "s1", &id_of(&again)).is_err());
        }
    });
}

#[test]
fn r08_a_former_coordinator_cannot_group_an_orphans_questions() {
    use fleet::daemon::decisions::register;
    run(async {
        let t = rig();
        thread(&t, "root", Some("s1"));
        worker(&t, "child", "root", "s2");
        let a = owner_choice(&t, "s2", "A ?");
        let b = owner_choice(&t, "s2", "B ?");
        resolve(&t, "root");
        let data = json!({"request":"orphan","title":"Export","members":[a,b]});
        let db = &t.env.storage;
        assert!(register(db, &support::as_session("s1"), Some(data.clone())).is_err());
        assert!(register(db, &Caller::Owner, Some(data)).is_ok());
    });
}

#[test]
fn r07_a_due_or_overdue_choice_stays_urgent_only_with_evidence() {
    use fleet::daemon::decisions::{index, register};
    run(async {
        let t = rig();
        let db = &t.env.storage;
        let group = register(db, &Caller::Owner, Some(linked(&t))).unwrap();
        let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
        let priority = |at| {
            let item = &index(db, at).unwrap()["items"][0];
            assert_eq!(item["id"], group["id"]);
            item["priority"].as_i64().unwrap()
        };
        assert_eq!(priority(0), 1);
        let epoch = db.journal_epoch().unwrap();
        let private = || {
            fleet::daemon::decisions::read(db, Some(json!({"epoch":epoch,"id":group["id"]})))
                .unwrap()
        };
        let initial = private();
        assert_eq!(initial["waiting"], json!(["root", "child"]));
        assert!(initial["deadline"].is_null());
        raw.execute_batch(
            "INSERT INTO desktop_watches
            (conversation,thread,label,deadline,source,action,checked,success,state)
            VALUES ('global','child','API',3600001,'Planning','Review',0,0,'active')",
        )
        .unwrap();
        assert_eq!(priority(0), 1);
        let waiting = &index(db, 0).unwrap()["items"][0];
        assert_eq!(waiting["priorityReason"], "blocked");
        assert_eq!(waiting["deadline"], 3600001);
        let due = private();
        assert_eq!(due["deadline"], 3600001);
        assert_ne!(due["revision"], initial["revision"]);
        assert!(due.get("priority").is_none());
        assert!(due.get("priorityReason").is_none());
        assert_eq!(priority(1), 0);
        assert_eq!(priority(3600002), 0);
        assert_eq!(
            index(db, 1).unwrap()["items"][0]["priorityReason"],
            "deadline"
        );
        raw.execute_batch(
            "INSERT INTO desktop_conversations(id,label,root,created) VALUES ('root','Export','root',0);
            INSERT INTO desktop_watches
            (conversation,thread,label,deadline,source,action,checked,success,state)
            VALUES ('root','root','API',3600002,'Planning','Review',0,0,'active')",
        )
        .unwrap();
        // An urgent first member must not hide an earlier deadline on the last one.
        assert_eq!(index(db, 2).unwrap()["items"][0]["deadline"], 3600001);
        raw.execute("UPDATE desktop_watches SET action=NULL", [])
            .unwrap();
        assert_eq!(priority(3600002), 1);
        let item = &index(&t.env.storage, 3600002).unwrap()["items"][0];
        assert_eq!(item["priorityReason"], "blocked");
        assert!(item["deadline"].is_null());
    });
}

#[test]
fn r08_a_reopened_single_reports_the_real_answer_before_another_escalation() {
    use fleet::daemon::decisions::{read, submit};
    run(async {
        let t = rig();
        let db = &t.env.storage;
        thread(&t, "a", Some("s1"));
        let id = id_of(&owner_choice(&t, "s1", "Exporter ?"));
        let epoch = db.journal_epoch().unwrap();
        let detail = || read(db, Some(json!({"epoch":epoch,"id":id}))).unwrap();
        let old = detail();
        withdraw(&t, "s1", &id).unwrap();
        assert_eq!(detail()["questions"][0]["status"], "withdrawn");
        assert_eq!(id_of(&asked(&t, "s1", "Exporter ?")), id);
        assert_eq!(detail()["state"], "conflict");
        assert_eq!(detail()["questions"][0]["canReview"], false);
        answer(&t, json!({"id":id,"key":"b"}));
        let input = json!({"operation":"old","id":id,"epoch":epoch,"revision":old["revision"],
            "answers":[{"id":id,"keys":["a"]}]});
        let conflict = submit(db, Some(input), |_, _| panic!("stale")).unwrap();
        assert_eq!(conflict, detail());
        assert_eq!(conflict["questions"][0]["answer"]["key"], "b");
    });
}

#[test]
fn r08_withdrawing_desktop_can_release_an_all_multiple_group() {
    use fleet::daemon::decisions::register;
    run(async {
        let t = rig();
        let mut data = linked(&t);
        for m in data["members"].as_array_mut().unwrap() {
            m["mode"] = json!("multiple");
            m["min"] = json!(1);
            m["max"] = json!(2);
        }
        let register_now = || register(&t.env.storage, &Caller::Owner, Some(data.clone())).unwrap();
        let original = register_now();
        assert_eq!(original["state"], "open");
        let id = &data["members"][0]["id"];
        let refuse = || {
            t.asks
                .answer_question(Some(&json!({"id":id,"key":"a"})))
                .unwrap_err()
        };
        assert!(refuse().message().contains("fleet escalate"));
        escalate(&t, json!({"id":id,"text":"Exporter ?","recommend":"a"})).unwrap();
        assert!(refuse().message().contains("Desktop"));
        escalate(
            &t,
            json!({"id":id,"text":"Exporter ? (réponse individuelle)","recommend":"a"}),
        )
        .unwrap();
        let replay = register_now();
        assert_eq!(replay["id"], original["id"]);
        assert_eq!(replay["state"], "closed");
        for m in data["members"].as_array().unwrap() {
            answer(&t, json!({"id":m["id"],"key":"b"}));
        }
    });
}

#[test]
fn r07_a_worker_inherits_only_a_live_coordinators_deadline() {
    use fleet::daemon::decisions::index;
    run(async {
        let t = rig();
        thread(&t, "root", Some("s1"));
        worker(&t, "child", "root", "s2");
        owner_choice(&t, "s2", "Exporter ?");
        let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
        raw.execute_batch(
            "INSERT INTO desktop_watches
            (conversation,thread,label,deadline,source,action,checked,success,state)
            VALUES ('global','root','API',3600001,'Planning','Review',0,0,'active')",
        )
        .unwrap();
        let priority = |at| {
            index(&t.env.storage, at).unwrap()["items"][0]["priority"]
                .as_i64()
                .unwrap()
        };
        assert_eq!(priority(0), 1);
        assert_eq!(priority(1), 0);
        assert_eq!(priority(3600002), 0);
        resolve(&t, "root");
        assert_eq!(priority(3600002), 1);
        let item = &index(&t.env.storage, 3600002).unwrap()["items"][0];
        assert_eq!(item["priorityReason"], "blocked");
        assert!(item["deadline"].is_null());
    });
}

#[test]
fn option_renders_belong_to_one_version_and_never_appear_in_the_index() {
    use base64::prelude::*;
    use fleet::daemon::decisions::{index, read, register};
    let pixel = |value| {
        let mut bytes = vec![];
        png::Encoder::new(&mut bytes, 1, 1)
            .write_header()
            .unwrap()
            .write_image_data(&[value])
            .unwrap();
        BASE64_STANDARD.encode(bytes)
    };
    run(async {
        let t = rig();
        let db = &t.env.storage;
        let mut input = linked(&t);
        let mut solo = input.clone();
        solo["members"].as_array_mut().unwrap().truncate(1);
        assert!(register(db, &Caller::Owner, Some(solo.clone())).is_err());
        let a = pixel(0);
        let b = pixel(255);
        input["members"][0]["renders"] = json!([{"key":"b","png":b},{"key":"a","png":a}]);
        let separate = rig();
        let mut solo = linked(&separate);
        solo["members"].as_array_mut().unwrap().truncate(1);
        solo["members"][0]["renders"] = input["members"][0]["renders"].clone();
        let single = register(&separate.env.storage, &Caller::Owner, Some(solo)).unwrap();
        assert_eq!(single["state"], "open");
        let create = |v| register(db, &Caller::Owner, Some(v));
        let mut duplicate = input.clone();
        duplicate["members"][1]["renders"] = input["members"][0]["renders"].clone();
        assert!(create(duplicate).is_err());
        for invalid in [
            json!({"key":"b","png":a}),
            json!({"key":"unknown","png":a}),
            json!({"key":"a","png":"xxxx"}),
        ] {
            let mut bad = input.clone();
            bad["members"][0]["renders"][1] = invalid;
            assert!(create(bad).is_err());
        }
        let group = create(input.clone()).unwrap();
        assert_eq!(create(input.clone()).unwrap(), group);
        input["members"][0]["renders"][1]["png"] = json!(pixel(127));
        assert!(create(input.clone()).is_err());
        let index = index(db, 0).unwrap();
        assert!(!index.to_string().contains(&a));
        let epoch = db.journal_epoch().unwrap();
        let detail = || read(db, Some(json!({"epoch":epoch,"id":group["id"]}))).unwrap();
        let current = detail();
        assert_eq!(current["questions"][0]["renders"][0]["key"], "b");
        assert_eq!(current["questions"][0]["renders"][1]["png"], a);
        assert!(current["questions"][1].get("renders").is_none());
        let q = id_of(&input["members"][0]);
        let stale = json!({"epoch":epoch,"id":group["id"],"revision":"old","operation":"stale","answers":[{"id":q,"keys":["a"]}]});
        let rejected =
            fleet::daemon::decisions::submit(db, Some(stale), |_, _| panic!("stale delivery"))
                .unwrap();
        assert_eq!(rejected["state"], "conflict");
        assert!(!rejected.to_string().contains(&a));
        withdraw(&t, "s1", &q).unwrap();
        let conflict = detail();
        assert_eq!(
            conflict["questions"][0]["renders"][0]["digest"],
            current["questions"][0]["renders"][0]["digest"]
        );
        assert_eq!(conflict["state"], "conflict");
        assert!(!conflict.to_string().contains(&a));
        assert_ne!(conflict["revision"], current["revision"]);
    });
}

// it: refuses a self-answer with who answers it, never with a withdrawal the daemon may refuse
#[test]
fn a_refused_self_answer_never_advises_a_withdrawal() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"));
        let from = || QuestionFrom::Thread("t1".into());
        record_other(&t, "qb", from(), "breaker:rotated");
        record_other(&t, "qr", from(), "relay:go:abc");
        let settled = id_of(&asked(&t, "s1", "Settled?"));
        answer(&t, json!({ "id": settled, "key": "a" }));
        for id in ["qb", "qr", settled.as_str()] {
            let refused = t
                .asks
                .answer_by(
                    &support::as_session("s1"),
                    Some(&json!({ "id": id, "text": "yes" })),
                )
                .expect_err("own");
            assert_eq!(
                refused.message(),
                format!(
                    "answer-question refused: question {id} is thread t1's own; the owner or the interlocutor answers it"
                )
            );
            withdraw(&t, "s1", id).expect_err("no withdrawal either");
        }
        // The one the message names still answers.
        assert_eq!(
            answer(&t, json!({ "id": "qr", "text": "go" })).status,
            QuestionStatus::Answered
        );
    });
}
