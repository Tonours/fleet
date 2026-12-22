mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{FleetSpec, ProjectSpec};
use fleet::daemon::asks::{Asks, AsksOptions, create_asks};
use fleet::daemon::panes::PaneStatus;
use fleet::daemon::socket::CallError;
use fleet::daemon::threads::ask_prompt;
use fleet::harness::run::AbortSignal;
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewSlackPost, NewThread, PaneFields, Resolved, SessionEnd, SessionOutcome, SlackInboxKind,
    SlackInboxRow, SlackInboxState, SlackKind, ThreadFields, ThreadResolution, ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::rc::Rc;
use support::{Env, project_with, setup};

struct Rig {
    env: Env,
    asks: Rc<Asks>,
}

fn rig() -> Rig {
    let spec: ProjectSpec = project_with(|_| {});
    let env = setup(vec![spec.clone()]);
    env.panes.start_with.set("paused");
    let asks = create_asks(AsksOptions::new(
        Rc::clone(&env.storage),
        FleetSpec {
            timezone: "Europe/Paris".into(),
            agents: Vec::new(),
            projects: vec![spec].into(),
        },
    ));
    env.storage
        .begin_session(
            "x1",
            env.run_id,
            "claude",
            Some(&PaneFields {
                agent_name: "chief-of-staff".into(),
                cwd: "/x".into(),
                thread: None,
            }),
            Some("chief-of-staff"),
            None,
            None,
        )
        .expect("x1");
    env.storage
        .begin_session("a1", env.run_id, "claude", None, Some("scout"), None, None)
        .expect("a1");
    Rig { env, asks }
}

fn thread(rig: &Rig, id: &str, session: Option<&str>, harness: &str) {
    thread_under(rig, id, session, harness, None);
}

fn thread_under(rig: &Rig, id: &str, session: Option<&str>, harness: &str, parent: Option<&str>) {
    thread_named(rig, ("p1", id), id, session, harness, parent);
}

fn thread_named(
    rig: &Rig,
    (project, slug): (&str, &str),
    id: &str,
    session: Option<&str>,
    harness: &str,
    parent: Option<&str>,
) {
    let env = &rig.env;
    env.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: project.into(),
            slug: slug.into(),
            repo: None,
            dir: format!("/w/p1/threads/{id}"),
            task: "do it".into(),
            created_by: "owner".into(),
            kind: None,
            parent: parent.map(String::from),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record");
    env.storage.prepare_thread(id, None).expect("prepare");
    let Some(session) = session else { return };
    env.storage
        .begin_session(
            session,
            env.run_id,
            harness,
            Some(&PaneFields {
                agent_name: id.into(),
                cwd: format!("/w/p1/threads/{id}"),
                thread: Some(id.into()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
    env.storage
        .set_thread_state(
            id,
            ThreadState::Working,
            &ThreadFields {
                session_id: Some(session.into()),
                error: None,
            },
        )
        .expect("working");
}

async fn ask_as(rig: &Rig, session: &str, thread: &str, request: &str) -> Result<Value, String> {
    rig.asks
        .ask_thread(
            session,
            Some(&json!({ "thread": thread, "request": request })),
            &AbortSignal::default(),
        )
        .await
        .map_err(|error| error.message().to_string())
}

async fn ask(rig: &Rig, thread: &str, request: &str) -> Result<Value, String> {
    ask_as(rig, "x1", thread, request).await
}

fn pane(rig: &Rig, sessions: &[&str], state: PaneStatus, screen: &str) {
    for session in sessions {
        rig.env.panes.set_state(session, state);
        rig.env.panes.set_screen(session, screen);
    }
}

fn typed(rig: &Rig) -> Vec<(String, String)> {
    rig.env
        .panes
        .prompts
        .borrow()
        .iter()
        .map(|prompt| (prompt.id.clone(), prompt.text.clone()))
        .collect()
}

// it: is the exchange's alone, for a live thread, and stays out of agent delivery
#[test]
fn is_the_exchanges_alone_for_a_live_thread_and_stays_out_of_agent_delivery() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "codex");
        thread(&t, "t2", Some("s2"), "codex");
        t.env
            .storage
            .set_thread_state(
                "t2",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("boom".into()),
                },
            )
            .expect("fail");
        let refused = "ask thread refused: only chief-of-staff, the thread's specialist or its coordinator asks a thread; a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context`";
        for session in ["a1", "s1"] {
            assert_eq!(
                ask_as(&t, session, "t1", "hi").await.expect_err("refused"),
                refused
            );
        }
        assert!(
            ask(&t, "t9", "How far are you?")
                .await
                .expect_err("unknown")
                .contains("unknown thread t9")
        );
        assert!(
            ask(&t, "t2", "How far are you?")
                .await
                .expect_err("failed")
                .contains("thread t2 is failed: it answers nothing")
        );
        assert!(
            ask(&t, "t1", "")
                .await
                .expect_err("empty")
                .contains("ask request must be 1 to")
        );
        let first = ask(&t, "t1", "How far are you?").await.expect("ask");
        assert_eq!(first["from"], "chief-of-staff");
        assert_eq!(first["to"], "thread:t1");
        assert_eq!(first["status"], "open");
        assert_eq!(first["created"], true);
        let again = ask(&t, "t1", "How far are you?").await.expect("ask");
        assert_eq!(again["id"], first["id"]);
        assert_eq!(again["created"], false);
        assert!(
            t.env
                .storage
                .deliverable_asks(&iso_string(now_ms()))
                .expect("deliverable")
                .is_empty()
        );
        t.env
            .storage
            .end_session(
                "x1",
                &SessionEnd {
                    outcome: SessionOutcome::Ended,
                    exit_code: None,
                    tokens: None,
                },
            )
            .expect("end");
        assert_eq!(ask(&t, "t1", "again").await.expect_err("refused"), refused);
    });
}

// it: types the ask once into the thread's idle pane with an empty input box, and takes the answer from that thread only
#[test]
fn types_the_ask_once_into_the_threads_idle_pane_and_takes_the_answer_from_that_thread_only() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "codex");
        thread(&t, "t2", Some("s2"), "codex");
        let id = ask(&t, "t1", "How far are you?").await.expect("ask")["id"]
            .as_str()
            .expect("id")
            .to_string();
        pane(
            &t,
            &["s1", "s2"],
            PaneStatus::Agent(AgentStatus::Working),
            "›",
        );
        t.env.threads.sweep().await.expect("sweep");
        assert!(typed(&t).is_empty());
        pane(
            &t,
            &["s1", "s2"],
            PaneStatus::Agent(AgentStatus::Idle),
            "› half typed",
        );
        t.env.threads.sweep().await.expect("sweep");
        assert!(typed(&t).is_empty());
        assert!(t.env.log().contains(&format!(
            "thread t1: ask {id} waits: the input box is not empty"
        )));
        pane(&t, &["s1", "s2"], PaneStatus::Agent(AgentStatus::Idle), "›");
        t.env.threads.sweep().await.expect("sweep");
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(
            typed(&t),
            vec![(
                "s1".to_string(),
                format!(
                    "fleet: ask {id} from chief-of-staff:\nHow far are you?\nAnswer it with `fleet answer {id} --text <text>` (`--file <path>` for a long text), then go on."
                )
            )]
        );
        assert!(t.env.log().contains(&format!("thread t1: ask {id} typed")));
        for session in ["s2", "x1", "a1"] {
            let error = t
                .asks
                .answer(session, Some(&json!({ "id": id, "answer": "half" })))
                .expect_err("refused");
            assert!(
                error
                    .message()
                    .contains(&format!("only thread:t1 may answer {id}"))
            );
        }
        let answered = t
            .asks
            .answer("s1", Some(&json!({ "id": id, "answer": "Half done." })))
            .expect("answer");
        assert_eq!(answered["recorded"], true);
        assert_eq!(answered["ask"]["status"], "answered");
        assert_eq!(answered["ask"]["answer"], "Half done.");
    });
}

// it: types into a Pi thread once idle with an empty editor, and holds the ask over a draft
#[test]
fn types_into_a_pi_thread_once_idle_with_an_empty_editor() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "pi");
        pane(
            &t,
            &["s1"],
            PaneStatus::Agent(AgentStatus::Idle),
            "────\n \x1b[0mdraft\x1b[7m \x1b[0m\n────",
        );
        ask(&t, "t1", "How far are you?").await.expect("ask");
        t.env.threads.sweep().await.expect("sweep");
        assert!(t.env.panes.prompt_ids().is_empty());
        pane(
            &t,
            &["s1"],
            PaneStatus::Agent(AgentStatus::Idle),
            support::PI_EDITOR,
        );
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(t.env.panes.prompt_ids(), vec!["s1"]);
    });
}

// it: wakes a sleeping thread with the ask, once
#[test]
fn wakes_a_sleeping_thread_with_the_ask_once() {
    run(async {
        let t = rig();
        thread(&t, "t1", None, "codex");
        t.env
            .storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        let id = ask(&t, "t1", "How far are you?").await.expect("ask")["id"]
            .as_str()
            .expect("id")
            .to_string();
        t.env.threads.sweep().await.expect("sweep");
        t.env.threads.sweep().await.expect("sweep");
        let wakes = t.env.storage.pending_wakes("t1").expect("wakes");
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].key, format!("t1:asked:{id}"));
        assert_eq!(wakes[0].rule.as_str(), "asked");
        assert_eq!(
            wakes[0].event,
            format!(
                "fleet: ask {id} from chief-of-staff: read it with `fleet ask-result {id}`, then answer it with `fleet answer {id} --text <text>` (`--file <path>` for a long text)."
            )
        );
        assert!(
            t.env
                .storage
                .ask(&id)
                .expect("ask")
                .expect("exists")
                .typed_at
                .is_some()
        );
    });
}

// it: cuts a long request to its start and points at ask-result
#[test]
fn cuts_a_long_request_to_its_start_and_points_at_ask_result() {
    let long = "é".repeat(6001);
    let text = ask_prompt("ask:x", "chief-of-staff", &long);
    assert!(text.contains(&format!(
        "{}… (cut: read it whole with `fleet ask-result ask:x`)",
        "é".repeat(2000)
    )));
    assert!(!text.contains(&"é".repeat(2001)));
    let fits = "é".repeat(6000);
    assert!(ask_prompt("ask:x", "chief-of-staff", &fits).contains(&fits));
}

// it: finds the thread by its id first, else by project/slug or a live slug, kept ones included, and names the ambiguous ones
#[test]
fn finds_the_thread_by_its_id_first_else_by_project_slug_or_a_live_slug_kept_ones_included() {
    run(async {
        let t = rig();
        thread_named(&t, ("p1", "login"), "ta", Some("sa"), "codex", None);
        thread_named(&t, ("p2", "login"), "tb", Some("sb"), "codex", None);
        thread_named(&t, ("p1", "z"), "t7", Some("s7"), "codex", None);
        thread_named(&t, ("p1", "t7"), "tz", Some("sz"), "codex", None);
        thread_named(&t, ("p1", "done"), "tk", None, "codex", None);
        t.env
            .storage
            .set_thread_state("tk", ThreadState::Working, &ThreadFields::default())
            .expect("working");
        t.env
            .storage
            .resolve_thread(
                "tk",
                &Resolved {
                    resolution: ThreadResolution::Owner,
                    head: None,
                    kept: Some("folder kept".into()),
                },
            )
            .expect("resolve")
            .expect("resolved");
        thread_named(&t, ("p1", "gone"), "tg", None, "codex", None);
        t.env
            .storage
            .set_thread_state("tg", ThreadState::Working, &ThreadFields::default())
            .expect("working");
        t.env
            .storage
            .resolve_thread(
                "tg",
                &Resolved {
                    resolution: ThreadResolution::Owner,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve")
            .expect("resolved");
        let ambiguous = "thread login is ambiguous: p1/login (ta), p2/login (tb)";
        assert_eq!(ask(&t, "login", "x").await, Err(ambiguous.to_string()));
        assert_eq!(
            ask(&t, "nothing", "x").await,
            Err("unknown thread nothing; `fleet context` lists the live threads".into())
        );
        assert_eq!(
            ask(&t, "p3/login", "x").await,
            Err("unknown thread p3/login; `fleet context` lists the live threads".into())
        );
        assert_eq!(
            ask(&t, "gone", "x").await,
            Err("unknown thread gone; `fleet context` lists the live threads".into())
        );
        assert_eq!(
            ask(&t, "p1/done", "x").await,
            Err("thread tk is resolved: it answers nothing".into())
        );
        assert_eq!(
            ask(&t, "p1/login", "x").await.expect("ask")["to"],
            "thread:ta"
        );
        assert_eq!(
            ask(&t, "p2/login", "x").await.expect("ask")["to"],
            "thread:tb"
        );
        assert_eq!(ask(&t, "t7", "x").await.expect("ask")["to"], "thread:t7");
    });
}

fn coordinator_rig() -> Rig {
    let t = rig();
    thread(&t, "t1", Some("s1"), "codex");
    thread_under(&t, "w1", Some("sw1"), "codex", Some("t1"));
    thread(&t, "t3", Some("s3"), "codex");
    t
}

fn context_asks(rig: &Rig, session: &str) -> Value {
    rig.asks
        .context(
            &Caller::Session {
                session_id: session.into(),
            },
            Some(&json!({})),
        )
        .expect("context")["self"]["asks"]
        .clone()
}

// it: lets a coordinator ask its own worker, types it, takes the worker's answer and lists it in its context
#[test]
fn lets_a_coordinator_ask_its_own_worker_and_lists_the_answer_in_its_context() {
    run(async {
        let t = coordinator_rig();
        let asked = ask_as(&t, "s1", "w1", "How far are you?")
            .await
            .expect("ask");
        let id = asked["id"].as_str().expect("id").to_string();
        assert_eq!(asked["from"], "thread:t1");
        assert_eq!(asked["to"], "thread:w1");
        assert_eq!(context_asks(&t, "s1")[0]["id"], id.as_str());
        assert_eq!(context_asks(&t, "s1")[0]["status"], "open");
        pane(&t, &["sw1"], PaneStatus::Agent(AgentStatus::Idle), "›");
        t.env.threads.sweep().await.expect("sweep");
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(
            typed(&t),
            vec![(
                "sw1".to_string(),
                ask_prompt(&id, "p1/t1", "How far are you?")
            )]
        );
        let error = t
            .asks
            .answer("s1", Some(&json!({ "id": id, "answer": "me" })))
            .expect_err("only the worker");
        assert!(error.message().contains("only thread:w1 may answer"));
        assert!(matches!(error, CallError::Refused(_)), "{error:?}");
        let malformed = t
            .asks
            .answer("sw1", Some(&json!({ "id": id, "answer": "" })))
            .expect_err("empty answer");
        assert!(matches!(malformed, CallError::Range(_)), "{malformed:?}");
        t.asks
            .answer("sw1", Some(&json!({ "id": id, "answer": "Half done." })))
            .expect("answer");
        let listed = context_asks(&t, "s1");
        assert_eq!(listed.as_array().expect("array").len(), 1);
        assert_eq!(listed[0]["id"], id.as_str());
        assert_eq!(listed[0]["to"], "thread:w1");
        assert_eq!(listed[0]["status"], "answered");
        assert_eq!(listed[0]["answer"], "Half done.");
        assert_eq!(context_asks(&t, "sw1"), json!([]));
        let result = t
            .asks
            .ask_result(Some(&json!({ "id": id })))
            .expect("result");
        assert_eq!(result.answer.as_deref(), Some("Half done."));
    });
}

// it: lets the chief's one-shot of the owner's own Slack message ask a thread wherever they wrote it (DM, configured channel, mention elsewhere, reply under a fleet post), never an agentless mention, an asked chief, the decider, another agent's Slack run or a thread without an owner message to the chief
#[test]
fn lets_the_chiefs_slack_one_shot_ask_a_thread() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        for (id, agent, chain, stack) in [
            ("slack", Some("chief-of-staff"), "slack:D1:1.0", None),
            ("mention", None, "slack:D1:2.0", None),
            (
                "asked",
                Some("chief-of-staff"),
                "slack:D1:3.0",
                Some(vec!["scout".to_string(), "chief-of-staff".to_string()]),
            ),
            ("decider", Some("chief-of-staff"), "decider", None),
            ("addressee", Some("scout"), "slack:D1:5.0", None),
            ("channel", Some("chief-of-staff"), "slack:C1:6.0", None),
            (
                "mention-elsewhere",
                Some("chief-of-staff"),
                "slack:C2:11.0",
                None,
            ),
            ("reply", Some("chief-of-staff"), "slack:C3:12.0", None),
            (
                "other-thread",
                Some("chief-of-staff"),
                "slack:C3:13.0",
                None,
            ),
            ("under-fleet", Some("chief-of-staff"), "slack:D1:7.0", None),
            ("under-topo", Some("chief-of-staff"), "slack:D1:9.0", None),
        ] {
            t.env
                .storage
                .begin_session(
                    id,
                    t.env.run_id,
                    "claude",
                    None,
                    agent,
                    Some(chain),
                    stack.as_deref(),
                )
                .expect(id);
        }
        for (channel, ts, thread, kind) in [
            ("D1", "1.0", None, SlackInboxKind::Chief),
            ("D1", "2.0", None, SlackInboxKind::Chief),
            ("D1", "3.0", None, SlackInboxKind::Chief),
            ("D1", "5.0", None, SlackInboxKind::Chief),
            ("C1", "6.0", None, SlackInboxKind::Chief),
            ("C2", "11.0", None, SlackInboxKind::Mention),
            ("C3", "12.1", Some("12.0"), SlackInboxKind::Chief),
            ("C3", "14.1", Some("14.0"), SlackInboxKind::Chief),
            ("D1", "9.0", None, SlackInboxKind::Topo),
        ] {
            t.env
                .storage
                .insert_slack_inbox(&SlackInboxRow {
                    channel: channel.into(),
                    ts: ts.into(),
                    thread_ts: thread.map(str::to_string),
                    kind,
                    target: None,
                    text: "Owner message".into(),
                    state: SlackInboxState::Done,
                    created_at: "2026-01-01T00:00:00.000Z".into(),
                })
                .expect("owner root");
        }
        for (channel, ts) in [("D1", "7.0"), ("C3", "12.0"), ("C3", "13.0")] {
            t.env
                .storage
                .insert_slack_post(&NewSlackPost {
                    channel: channel.into(),
                    ts: ts.into(),
                    kind: SlackKind::Event,
                    item: "feedback:1".into(),
                    thread: None,
                    generation: "g".into(),
                    posted_at: "2026-01-01T00:00:00.000Z".into(),
                })
                .expect("fleet root");
        }
        for session in ["slack", "channel", "mention-elsewhere", "reply"] {
            let asked = ask_as(&t, session, "t1", "Status?")
                .await
                .unwrap_or_else(|error| panic!("{session}: {error}"));
            assert_eq!(asked["from"], "chief-of-staff", "{session}");
        }
        let refused = "ask thread refused: only chief-of-staff, the thread's specialist or its coordinator asks a thread; a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context`";
        for session in [
            "mention",
            "asked",
            "decider",
            "addressee",
            "other-thread",
            "under-fleet",
            "under-topo",
        ] {
            assert_eq!(
                ask_as(&t, session, "t1", "Status?").await.err().as_deref(),
                Some(refused),
                "{session}"
            );
        }
    });
}

// it: refuses a coordinator that asks a thread that is not its worker, a worker that asks its coordinator, and a replaced coordinator session
#[test]
fn refuses_everyone_but_the_exchange_and_the_threads_open_coordinator() {
    run(async {
        let t = coordinator_rig();
        let refused = "ask thread refused: only chief-of-staff, the thread's specialist or its coordinator asks a thread; a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context`";
        assert_eq!(
            ask_as(&t, "s1", "t3", "hi")
                .await
                .expect_err("not a worker"),
            refused
        );
        assert_eq!(
            ask_as(&t, "sw1", "t1", "hi").await.expect_err("worker"),
            refused
        );
        assert_eq!(
            ask_as(&t, "s3", "w1", "hi").await.expect_err("stranger"),
            refused
        );
        t.env
            .storage
            .begin_session(
                "s1b",
                t.env.run_id,
                "codex",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: "/w/p1/threads/t1".into(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("replacement");
        t.env
            .storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s1b".into()),
                    error: None,
                },
            )
            .expect("replaced");
        assert_eq!(
            ask_as(&t, "s1", "w1", "hi").await.expect_err("replaced"),
            refused
        );
        assert!(ask_as(&t, "s1b", "w1", "hi").await.is_ok());
        assert!(ask_as(&t, "x1", "w1", "hi").await.is_ok());
    });
}

#[test]
fn claude_owner_asks_steer_working_but_never_blocked_unknown_or_nonempty_input() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        let sent = fleet::daemon::routing::steer(
            &t.env.storage,
            &Caller::Owner,
            Some(&json!({"id":"t1","request":"Change direction"})),
        )
        .expect("owner steer");
        let id = t
            .env
            .storage
            .source_links(Some(sent["event"].as_str().expect("event")), None)
            .expect("links")[0]["ask"]
            .as_str()
            .expect("ask")
            .to_string();
        for (state, screen) in [
            (AgentStatus::Blocked, "❯"),
            (AgentStatus::Unknown, "❯"),
            (AgentStatus::Working, "❯ half typed"),
        ] {
            pane(&t, &["s1"], PaneStatus::Agent(state), screen);
            t.env.threads.sweep().await.expect("sweep");
            assert!(typed(&t).is_empty());
        }
        pane(&t, &["s1"], PaneStatus::Agent(AgentStatus::Working), "❯");
        t.env.threads.sweep().await.expect("steer");
        t.env.threads.sweep().await.expect("dedup");
        assert_eq!(typed(&t).len(), 1);
        assert!(typed(&t)[0].1.contains(&id));
    });
}

#[test]
fn a_replaced_thread_session_cannot_answer_a_durable_owner_request() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        let event = fleet::daemon::routing::steer(
            &t.env.storage,
            &Caller::Owner,
            Some(&json!({"id":"t1","request":"New direction"})),
        )
        .expect("steer");
        let id = t
            .env
            .storage
            .source_links(Some(event["event"].as_str().expect("event")), None)
            .expect("links")[0]["ask"]
            .as_str()
            .expect("ask")
            .to_string();
        t.env
            .storage
            .begin_session(
                "s2",
                t.env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: "/tmp/t1".into(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("new session");
        t.env
            .storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s2".into()),
                    error: None,
                },
            )
            .expect("replace session");
        assert!(
            t.asks
                .answer("s1", Some(&json!({"id":id,"answer":"old"})))
                .is_err()
        );
        assert_eq!(
            t.asks
                .answer("s2", Some(&json!({"id":id,"answer":"current"})))
                .expect("current")["recorded"],
            true
        );
    });
}

#[test]
fn chief_requests_keep_idle_delivery_and_do_not_steer_a_working_thread() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        ask(&t, "t1", "Status?").await.expect("ask");
        pane(&t, &["s1"], PaneStatus::Agent(AgentStatus::Working), "❯");
        t.env.threads.sweep().await.expect("working");
        assert!(typed(&t).is_empty());
        pane(&t, &["s1"], PaneStatus::Agent(AgentStatus::Idle), "❯");
        t.env.threads.sweep().await.expect("idle");
        assert_eq!(typed(&t).len(), 1);
    });
}

#[test]
fn private_wakes_only_direct_the_recipient_to_the_inbox() {
    run(async {
        for sleeping in [false, true] {
            let t = rig();
            thread(&t, "t1", (!sleeping).then_some("s1"), "codex");
            if sleeping {
                t.env
                    .storage
                    .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
                    .unwrap();
            } else {
                pane(&t, &["s1"], PaneStatus::Agent(AgentStatus::Idle), "›");
            }
            let request = "Read and reply with fleet inbox op";
            let asked = ask(&t, "t1", request).await.unwrap();
            let id = asked["id"].as_str().unwrap();
            let db = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
            db.execute("INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent)
                        VALUES ('op',?1,'t1','t1','v1','Private body',1)", [id]).unwrap();
            t.env.threads.sweep().await.unwrap();
            if sleeping {
                let wakes = t.env.storage.pending_wakes("t1").unwrap();
                assert_eq!(wakes.len(), 1);
                assert_eq!(wakes[0].event, request);
            } else {
                assert_eq!(typed(&t), vec![("s1".into(), request.into())]);
            }
        }
    });
}
