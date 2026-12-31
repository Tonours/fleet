mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::{run, tables_with};
use fleet::config::schema::{FleetSpec, ProjectSpec};
use fleet::daemon::asks::{Asks, AsksOptions, create_asks};
use fleet::daemon::panes::{PanePromptResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::Done;
use fleet::daemon::threads::ask_prompt;
use fleet::harness::run::AbortSignal;
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewQuestion, NewSlackPost, NewThread, PaneFields, QuestionAnswer, QuestionFrom, Resolved,
    SessionEnd, SessionOutcome, SlackInboxKind, SlackInboxRow, SlackInboxState, SlackKind,
    ThreadFields, ThreadResolution, ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;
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
            Err("unknown thread nothing".into())
        );
        assert_eq!(
            ask(&t, "p3/login", "x").await,
            Err("unknown thread p3/login".into())
        );
        assert_eq!(
            ask(&t, "gone", "x").await,
            Err("unknown thread gone".into())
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

/// What the asks and the wakes keep of an owner message.
fn reference(operation: &str) -> String {
    format!("Private owner message. Read with fleet inbox {operation}.")
}

/// The whole message, as an agent finds it in its pane.
fn whole(operation: &str, body: &str) -> String {
    whole_with(operation, body, "")
}

fn whole_with(operation: &str, body: &str, question: &str) -> String {
    let end = format!("REPLY_{}", operation.chars().take(8).collect::<String>());
    format!(
        "fleet: private message {operation} from the owner. Answer it before you go on.\n\n\
         {body}\n\n\
         {question}Answer with this one command, the owner reads it in Fleet Desktop. Never write {end} in your answer, it would end there:\n\
         fleet inbox {operation} --file /dev/stdin <<'{end}'\n\
         <your answer>\n\
         {end}\n\
         Do not copy this exchange anywhere else: no Slack, Linear, GitHub, note, memory, question or handover."
    )
}

fn database(t: &Rig) -> rusqlite::Connection {
    rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).expect("database")
}

/// Records an owner message as Fleet Desktop does, and returns its ask.
fn message(t: &Rig, thread: &str, operation: &str, body: &str) -> String {
    let sent = fleet::daemon::routing::steer(
        &t.env.storage,
        &Caller::Owner,
        Some(&json!({"id": thread, "request": reference(operation)})),
    )
    .expect("reference");
    let ask = t
        .env
        .storage
        .source_links(Some(sent["event"].as_str().expect("event")), None)
        .expect("links")[0]["ask"]
        .as_str()
        .expect("ask")
        .to_string();
    let row = t.env.thread(thread);
    let generation = fleet::json::sha256_hex(
        &json!([row.id, row.created_at, row.project, row.parent]).to_string(),
    );
    database(t)
        .execute(
            "INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent)
             VALUES (?1,?2,?3,?3,?4,?5,1)",
            rusqlite::params![operation, ask, thread, generation, body],
        )
        .expect("message");
    ask
}

/// Whether Fleet counts the message as given to the agent, its ask as typed.
fn given(t: &Rig, operation: &str) -> (bool, bool) {
    database(t)
        .query_row(
            "SELECT m.received IS NOT NULL, a.typed_at IS NOT NULL
             FROM desktop_agent_messages m JOIN asks a ON a.id = m.wake WHERE m.operation = ?1",
            [operation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("message row")
}

/// What two messages leave in the pane.
fn first_then_second() -> Vec<(String, String)> {
    [("first", "One"), ("second", "Two")]
        .map(|(operation, body)| ("s1".into(), whole(operation, body)))
        .into()
}

/// A pass that waits inside the first text it types, until its gate opens.
async fn held_pass(t: &Rig) -> (Done, tokio::task::JoinHandle<()>) {
    let gate = Done::new();
    *t.env.panes.hold.borrow_mut() = Some(gate.clone());
    let threads = Rc::clone(&t.env.threads);
    let pass = tokio::task::spawn_local(async move { threads.sweep().await.unwrap() });
    while typed(t).is_empty() {
        tokio::task::yield_now().await;
    }
    (gate, pass)
}

fn inbox(t: &Rig, session: &str, request: Value) -> Result<Value, String> {
    t.asks
        .private_inbox(session, Some(&request))
        .map_err(|error| error.message().to_string())
}

const FREE: PaneStatus = PaneStatus::Agent(AgentStatus::Idle);
const BUSY: PaneStatus = PaneStatus::Agent(AgentStatus::Working);

#[test]
fn a_sleeping_agent_is_only_directed_to_the_inbox() {
    run(async {
        let t = rig();
        thread(&t, "t1", None, "codex");
        t.env
            .storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .unwrap();
        let ask = message(&t, "t1", "op", "Private body");
        t.env.threads.messaged("t1");
        t.env.threads.sweep().await.unwrap();
        let wakes = t.env.storage.pending_wakes("t1").unwrap();
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].event, reference("op"));
        assert_eq!(
            wakes[0].key,
            format!("t1:asked:{ask}"),
            "`RETURN_UPDATE` reads it"
        );
        assert_eq!(given(&t, "op"), (false, true));
        assert!(typed(&t).is_empty());
    });
}

#[test]
fn an_agent_that_read_a_message_and_slept_without_an_answer_is_woken_for_it() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        message(&t, "t1", "op", "Private body");
        inbox(&t, "s1", json!({"operation": "op"})).unwrap();
        t.env
            .storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .unwrap();
        t.env.threads.sweep().await.unwrap();
        let wakes = t.env.storage.pending_wakes("t1").unwrap();
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].event, reference("op"));
        assert!(typed(&t).is_empty());
    });
}

#[test]
fn a_live_agent_gets_the_whole_message_at_once_and_only_its_table_keeps_it() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "codex");
        pane(&t, &["s1"], FREE, "›");
        let body = "SECRETBODY?\n\n\tindented\n/help\n!ls\n#note\n@notes.md";
        message(&t, "t1", "12345678-90", body);
        t.env.threads.messaged("t1");
        assert_eq!(typed(&t), vec![("s1".into(), whole("12345678-90", body))]);
        assert_eq!(given(&t, "12345678-90"), (true, true));
        // The pass every 10 s finds nothing left.
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t).len(), 1);
        let reply = json!({"operation": "12345678-90", "reply": "SECRETREPLY"});
        assert_eq!(inbox(&t, "s1", reply).unwrap()["answered"], true);
        for word in ["SECRETBODY", "SECRETREPLY"] {
            assert_eq!(
                tables_with(&database(&t), word),
                ["desktop_agent_messages"],
                "{word}"
            );
            assert!(!t.env.log().join("\n").contains(word), "{:?}", t.env.log());
        }
    });
}

#[test]
fn a_typed_message_loses_the_characters_that_are_keys_and_keeps_them_in_store() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "codex");
        pane(&t, &["s1"], FREE, "›");
        let body = "a\x1b[201~b\0c\x03d\r\n\te\u{9b}f\x7fg";
        message(&t, "t1", "op", body);
        t.env.threads.sweep().await.unwrap();
        assert_eq!(
            typed(&t),
            vec![("s1".into(), whole("op", "a[201~bcd\n\tefg"))]
        );
        let kept = inbox(&t, "s1", json!({"operation": "op"})).unwrap();
        assert_eq!(kept["message"], body);
    });
}

#[test]
fn a_message_too_long_for_a_pane_keeps_the_reference() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        // 6,000 characters while staying within agent::send's 8,192-byte limit.
        let fits = format!("{}{}", "é".repeat(2000), "x".repeat(4000));
        message(&t, "t1", "fits", &fits);
        message(&t, "t1", "long", &"x".repeat(6001));
        t.env.threads.sweep().await.unwrap();
        assert_eq!(
            typed(&t),
            vec![
                ("s1".into(), whole("fits", &fits)),
                ("s1".into(), reference("long")),
            ]
        );
        assert_eq!(given(&t, "fits"), (true, true));
        assert_eq!(given(&t, "long"), (false, true));
    });
}

#[test]
fn an_owner_message_waits_for_a_pane_that_can_take_it() {
    run(async {
        for (harness, state, screen, takes) in [
            ("claude", FREE, "❯", true),
            ("claude", BUSY, "❯", true),
            ("claude", FREE, "❯ half typed", false),
            ("claude", BUSY, "❯ half typed", false),
            (
                "claude",
                PaneStatus::Agent(AgentStatus::Blocked),
                "❯",
                false,
            ),
            (
                "claude",
                PaneStatus::Agent(AgentStatus::Unknown),
                "❯",
                false,
            ),
            ("codex", FREE, "›", true),
            ("codex", BUSY, "›", false),
            ("codex", FREE, "› half typed", false),
            ("pi", BUSY, support::PI_EDITOR, false),
        ] {
            let what = format!("{harness} {state:?} {screen}");
            let t = rig();
            thread(&t, "t1", Some("s1"), harness);
            pane(&t, &["s1"], state, screen);
            message(&t, "t1", "op", "Private body");
            t.env.threads.messaged("t1");
            assert_eq!(typed(&t).len(), usize::from(takes), "{what}");
            assert_eq!(given(&t, "op"), (takes, takes), "{what}");
            pane(
                &t,
                &["s1"],
                FREE,
                match harness {
                    "claude" => "❯",
                    "pi" => support::PI_EDITOR,
                    _ => "›",
                },
            );
            t.env.threads.sweep().await.unwrap();
            assert_eq!(typed(&t), vec![("s1".into(), whole("op", "Private body"))]);
            assert_eq!(given(&t, "op"), (true, true), "{what}");
        }
    });
}

#[test]
fn an_owner_message_waits_for_the_pause_a_wake_and_its_own_runtime() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        message(&t, "t1", "op", "Private body");
        let waits = |why: &str| {
            t.env.threads.messaged("t1");
            assert!(typed(&t).is_empty(), "{why}");
            assert_eq!(given(&t, "op"), (false, false), "{why}");
        };
        t.env.storage.set_paused(true).unwrap();
        waits("paused");
        t.env.storage.set_paused(false).unwrap();
        t.env.panes.foreign.set(true);
        waits("another runtime");
        t.env.panes.foreign.set(false);
        database(&t)
            .execute(
                "INSERT INTO wakes(thread,key,rule,event,created_at) VALUES ('t1','k','worker','x','2026')",
                [],
            )
            .unwrap();
        waits("a wake");
        database(&t).execute("DELETE FROM wakes", []).unwrap();
        t.env.threads.messaged("t1");
        assert_eq!(typed(&t).len(), 1);
    });
}

#[test]
fn a_new_session_takes_the_message_the_old_one_never_got() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯ half typed");
        message(&t, "t1", "op", "Private body");
        t.env.threads.sweep().await.unwrap();
        t.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        t.env.session("s2", "t1", "t1");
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
            .unwrap();
        pane(&t, &["s2"], FREE, "❯");
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t), vec![("s2".into(), whole("op", "Private body"))]);
    });
}

#[test]
fn a_session_that_ends_without_an_answer_leaves_the_reference_to_the_next_one() {
    run(async {
        let t = rig();
        t.env.panes.start_with.set("started");
        thread(&t, "t1", Some("old"), "claude");
        pane(&t, &["old", "s1"], FREE, "❯");
        message(&t, "t1", "op", "SECRETBODY");
        t.env.threads.messaged("t1");
        assert_eq!(typed(&t).len(), 1);
        t.env.end_session("old", SessionOutcome::Gone);
        t.env
            .storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .unwrap();
        database(&t)
            .execute(
                "INSERT INTO wakes(thread,key,rule,event,created_at) VALUES ('t1','k','worker','x','2026')",
                [],
            )
            .unwrap();
        t.env.threads.sweep().await.unwrap();
        let (session, note) = typed(&t).pop().unwrap();
        assert_eq!(session, "s1");
        assert!(note.contains(&reference("op")), "{note}");
        assert!(!note.contains("SECRETBODY"), "{note}");
        // The agent was given the message once, and its next session can read it.
        assert_eq!(given(&t, "op"), (true, true));
        let read = inbox(&t, "s1", json!({"operation": "op"})).unwrap();
        assert_eq!(read["message"], "SECRETBODY");
    });
}

#[test]
fn two_messages_reach_the_agent_in_the_order_they_were_sent() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        message(&t, "t1", "first", "One");
        message(&t, "t1", "second", "Two");
        // The input box empties between the two asks of one pass.
        t.env.panes.set_state("s1", BUSY);
        for screen in ["❯ half typed", "❯", "❯", "❯"] {
            t.env
                .panes
                .screens
                .borrow_mut()
                .push_back(Ok(screen.into()));
        }
        t.env.threads.sweep().await.unwrap();
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t), first_then_second());
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t).len(), 2);
    });
}

#[test]
fn the_oldest_waiting_message_goes_first_at_once_too() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], BUSY, "❯ half typed");
        for (operation, body) in [("expired", "Zero"), ("first", "One")] {
            message(&t, "t1", operation, body);
            t.env.threads.messaged("t1");
        }
        // Nobody will type this one any more, so it holds nothing back.
        database(&t)
            .execute("UPDATE asks SET deadline_at='2020' WHERE id=(SELECT wake FROM desktop_agent_messages WHERE operation='expired')", [])
            .unwrap();
        pane(&t, &["s1"], BUSY, "❯");
        message(&t, "t1", "second", "Two");
        t.env.threads.messaged("t1");
        assert_eq!(typed(&t), first_then_second());
    });
}

#[test]
fn a_message_sent_while_another_is_typed_follows_it_at_once() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], BUSY, "❯");
        let gate = Done::new();
        *t.env.panes.hold.borrow_mut() = Some(gate.clone());
        for (operation, body) in [("first", "One"), ("second", "Two")] {
            message(&t, "t1", operation, body);
            t.env.threads.messaged("t1");
        }
        assert_eq!(typed(&t).len(), 1);
        gate.finish();
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        assert_eq!(typed(&t), first_then_second());
    });
}

#[test]
fn a_message_sent_while_the_pass_holds_its_agent_follows_at_once() {
    run(async {
        let mut t = rig();
        t.env.threads = (t.env.restart)(&|deps| deps.busy_wait_ms = Some(5_000));
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], BUSY, "❯");
        message(&t, "t1", "first", "One");
        let (gate, pass) = held_pass(&t).await;
        message(&t, "t1", "second", "Two");
        t.env.threads.messaged("t1");
        assert_eq!(typed(&t).len(), 1);
        gate.finish();
        pass.await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while typed(&t).len() < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the second message is typed before the next pass");
        assert_eq!(typed(&t), first_then_second());
    });
}

#[test]
fn the_pass_and_the_immediate_call_type_a_message_once() {
    run(async {
        // The call comes while the pass types.
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        message(&t, "t1", "op", "Private body");
        let (gate, pass) = held_pass(&t).await;
        t.env.threads.messaged("t1");
        gate.finish();
        pass.await.unwrap();
        assert_eq!(typed(&t).len(), 1);

        // The call types while the pass still holds the list it read before.
        let t = rig();
        thread(&t, "t0", Some("s0"), "claude");
        thread_named(&t, ("p1", "other"), "t1", Some("s1"), "claude", None);
        pane(&t, &["s0", "s1"], FREE, "❯");
        message(&t, "t0", "slow", "For the first agent");
        message(&t, "t1", "op", "Private body");
        let (gate, pass) = held_pass(&t).await;
        *t.env.panes.hold.borrow_mut() = None;
        t.env.threads.messaged("t1");
        assert_eq!(typed(&t).len(), 2);
        gate.finish();
        pass.await.unwrap();
        assert_eq!(typed(&t).len(), 2, "{:?}", typed(&t));
    });
}

#[test]
fn a_message_the_agent_read_while_its_pane_was_checked_is_not_typed() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        message(&t, "t1", "op", "Private body");
        let asks = Rc::clone(&t.asks);
        *t.env.panes.state_hook.borrow_mut() = Some(Rc::new(move |_| {
            asks.private_inbox("s1", Some(&json!({"operation": "op"})))
                .expect("read");
            Box::pin(async { Some(Ok(FREE)) })
        }));
        t.env.threads.messaged("t1");
        assert!(typed(&t).is_empty());
    });
}

#[test]
fn a_reply_to_a_text_the_runtime_lost_track_of_names_the_command_to_run_first() {
    run(async {
        for pass_first in [true, false] {
            let t = rig();
            thread(&t, "t1", Some("s1"), "claude");
            pane(&t, &["s1"], FREE, "❯");
            message(&t, "t1", "op", "SECRETBODY");
            // A runtime can quote the text it could not confirm.
            t.env.panes.push_reply(Ok(PanePromptResult::RuntimeError {
                code: "timeout".into(),
                message: format!("no answer to {}", whole("op", "SECRETBODY")),
            }));
            t.env.threads.messaged("t1");
            assert_eq!(given(&t, "op"), (false, false));
            let log = t.env.log().join("\n");
            assert!(log.contains("waits: timeout"), "{log}");
            assert!(!log.contains("SECRETBODY"), "{log}");

            let mut copies = vec![("s1".to_string(), whole("op", "SECRETBODY"))];
            if pass_first {
                t.env.threads.sweep().await.unwrap();
                copies.push(("s1".into(), reference("op")));
                assert_eq!(typed(&t), copies);
            }
            let reply = json!({"operation": "op", "reply": "Private reply"});
            assert_eq!(
                inbox(&t, "s1", reply.clone()).unwrap_err(),
                "Read this message first with `fleet inbox op`, then send the reply again"
            );
            let read = inbox(&t, "s1", json!({"operation": "op"})).unwrap();
            assert_eq!(read["message"], "SECRETBODY");
            t.env.threads.sweep().await.unwrap();
            assert_eq!(inbox(&t, "s1", reply).unwrap()["answered"], true);
            t.env.threads.sweep().await.unwrap();
            assert_eq!(typed(&t), copies);
            let stored: String = database(&t)
                .query_row("SELECT reply FROM desktop_agent_messages", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(stored, "Private reply");
        }
    });
}

#[test]
fn a_message_goes_whole_until_a_write_of_it_can_have_reached_the_pane() {
    run(async {
        let lost = || {
            Ok(PanePromptResult::RuntimeError {
                code: "timeout".into(),
                message: String::new(),
            })
        };
        let paused = || Ok(PanePromptResult::Paused);
        let changed = || Err(CallError::refused("the thread session changed"));
        let (text, line) = (whole("op", "Private body"), reference("op"));
        for (results, copies) in [
            // Nothing was written.
            (vec![paused()], vec![&text, &text]),
            (vec![changed()], vec![&text, &text]),
            // The first write left a doubt, whatever comes next.
            (vec![lost(), lost()], vec![&text, &line, &line]),
            (vec![lost(), paused()], vec![&text, &line, &line]),
            (vec![lost(), changed()], vec![&text, &line, &line]),
        ] {
            for restarts in [false, true] {
                let mut t = rig();
                thread(&t, "t1", Some("s1"), "claude");
                pane(&t, &["s1"], FREE, "❯");
                message(&t, "t1", "op", "Private body");
                let what = format!("{results:?}, restarts: {restarts}");
                for result in results.clone() {
                    t.env.panes.push_reply(result);
                }
                // One pass more than it takes: the last one finds nothing left.
                for _ in 0..=copies.len() {
                    t.env.threads.sweep().await.unwrap();
                    if restarts {
                        t.env.threads = (t.env.restart)(&|_| {});
                    }
                }
                let typed: Vec<String> = typed(&t).into_iter().map(|(_, text)| text).collect();
                assert_eq!(typed.iter().collect::<Vec<_>>(), copies, "{what}");
            }
        }
    });
}

#[test]
fn a_daemon_that_stops_while_it_types_a_message_leaves_the_reference_to_the_next_one() {
    run(async {
        let mut t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        message(&t, "t1", "op", "SECRETBODY");
        let (_gate, pass) = held_pass(&t).await;
        pass.abort();
        assert!(pass.await.unwrap_err().is_cancelled());
        assert_eq!(given(&t, "op"), (false, false));

        *t.env.panes.hold.borrow_mut() = None;
        t.env.threads = (t.env.restart)(&|_| {});
        t.env.threads.sweep().await.unwrap();
        let copies = vec![
            ("s1".to_string(), whole("op", "SECRETBODY")),
            ("s1".to_string(), reference("op")),
        ];
        assert_eq!(typed(&t), copies);
        let read = inbox(&t, "s1", json!({"operation": "op"})).unwrap();
        assert_eq!(read["message"], "SECRETBODY");
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t), copies);
    });
}

#[test]
fn an_agent_that_waits_for_the_owner_is_told_how_to_settle_its_own_question() {
    run(async {
        for (plan, chain, line) in [
            (
                false,
                "t1",
                "If this settles your own question, run `fleet withdraw-question q1` first.\n",
            ),
            // Only the owner's own answer opens a plan.
            (true, "t1", ""),
            // The daemon asks this one about the agent.
            (false, "breaker:rotated:t1", ""),
        ] {
            let t = rig();
            thread(&t, "t1", Some("s1"), "claude");
            pane(&t, &["s1"], FREE, "❯");
            t.env
                .storage
                .record_question(&NewQuestion {
                    id: "q1".into(),
                    from: QuestionFrom::Thread("t1".into()),
                    project: Some("p1".into()),
                    chain: chain.into(),
                    digest: "d".into(),
                    session_id: Some("s1".into()),
                    text: "Which way?".into(),
                    options: Vec::new(),
                    created_at: iso_string(now_ms()),
                })
                .unwrap();
            database(&t)
                .execute("UPDATE questions SET plan=?1", [plan])
                .unwrap();
            message(&t, "t1", "op", "Take the first way.");
            t.env.threads.messaged("t1");
            assert_eq!(
                typed(&t),
                vec![("s1".into(), whole_with("op", "Take the first way.", line))]
            );
        }
    });
}

/// Steers as the socket method does, and gives the ask it records.
fn steer_as(t: &Rig, caller: &Caller, thread: &str, request: &str) -> String {
    let id = record_steer(t, caller, thread, request);
    t.env.threads.steered(thread);
    id
}

fn record_steer(t: &Rig, caller: &Caller, thread: &str, request: &str) -> String {
    let params = json!({"id": thread, "request": request});
    let sent = fleet::daemon::routing::steer(&t.env.storage, caller, Some(&params)).expect("steer");
    let event = sent["event"].as_str().expect("event");
    t.env
        .storage
        .source_links(Some(event), None)
        .expect("links")[0]["ask"]
        .as_str()
        .expect("ask")
        .to_string()
}

fn steer(t: &Rig, thread: &str, request: &str) -> String {
    steer_as(t, &Caller::Owner, thread, request)
}

/// Lets what a steer started go as far as it can without a pass.
async fn turns() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// The session and the request of each steer typed so far.
fn steers(t: &Rig) -> Vec<(String, String)> {
    typed(t)
        .into_iter()
        .filter_map(|(session, text)| Some((session, text.lines().nth(1)?.to_string())))
        .collect()
}

fn to(session: &str, requests: &[&str]) -> Vec<(String, String)> {
    requests
        .iter()
        .map(|request| (session.to_string(), (*request).to_string()))
        .collect()
}

#[test]
fn a_steer_is_typed_at_once_after_the_caller_has_its_answer() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        let id = steer(&t, "t1", "Turn left");
        assert!(typed(&t).is_empty(), "the caller does not wait");
        turns().await;
        assert_eq!(steers(&t), to("s1", &["Turn left"]));
        assert!(t.env.storage.ask(&id).unwrap().unwrap().typed_at.is_some());
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t).len(), 1);
    });
}

#[test]
fn a_steer_follows_the_older_asks_of_its_thread() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], BUSY, "❯");
        ask(&t, "t1", "How far are you?").await.expect("ask");
        // The owner's steer could enter this working pane, the older ask cannot.
        steer(&t, "t1", "Turn left");
        turns().await;
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
        pane(&t, &["s1"], FREE, "❯");
        steer(&t, "t1", "Then stop");
        turns().await;
        let order = ["How far are you?", "Turn left", "Then stop"];
        assert_eq!(steers(&t), to("s1", &order));
    });
}

#[test]
fn two_steers_sent_together_are_typed_once_each_in_order() {
    run(async {
        let mut t = rig();
        t.env.threads = (t.env.restart)(&|deps| deps.busy_wait_ms = Some(5_000));
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        let gate = Done::new();
        *t.env.panes.hold.borrow_mut() = Some(gate.clone());
        steer(&t, "t1", "One");
        steer(&t, "t1", "Two");
        turns().await;
        assert_eq!(steers(&t), to("s1", &["One"]));
        gate.finish();
        turns().await;
        // Longer than the second call waits between two looks at the thread.
        tokio::time::sleep(Duration::from_millis(200)).await;
        t.env.threads.sweep().await.unwrap();
        assert_eq!(steers(&t), to("s1", &["One", "Two"]));
    });
}

#[test]
fn a_steer_leaves_an_answer_that_waits_to_the_pass_which_types_it_first() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        t.env
            .storage
            .record_question(&NewQuestion {
                id: "q1".into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "t1".into(),
                digest: "d".into(),
                session_id: Some("s1".into()),
                text: "Which way?".into(),
                options: Vec::new(),
                created_at: iso_string(now_ms()),
            })
            .unwrap();
        t.env
            .storage
            .answer_question(
                "q1",
                &QuestionAnswer {
                    key: None,
                    text: Some("The first way".into()),
                    at: iso_string(now_ms()),
                },
            )
            .unwrap();
        steer(&t, "t1", "Turn left");
        turns().await;
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
        t.env.threads.sweep().await.unwrap();
        let texts = typed(&t);
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(texts[0].1.contains("The first way"), "{texts:?}");
        assert!(texts[1].1.contains("Turn left"), "{texts:?}");
    });
}

#[test]
fn the_pass_and_a_steer_type_it_once() {
    run(async {
        // The pass types into the thread, for longer than the steer waits or not.
        for busy_wait_ms in [0, 5_000] {
            let mut t = rig();
            t.env.threads = (t.env.restart)(&|deps| deps.busy_wait_ms = Some(busy_wait_ms));
            thread(&t, "t1", Some("s1"), "claude");
            pane(&t, &["s1"], FREE, "❯");
            record_steer(&t, &Caller::Owner, "t1", "Turn left");
            let (gate, pass) = held_pass(&t).await;
            t.env.threads.steered("t1");
            turns().await;
            gate.finish();
            pass.await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(steers(&t), to("s1", &["Turn left"]), "{busy_wait_ms}");
        }

        // The steer is typed while the pass still holds the list it read before.
        let t = rig();
        thread(&t, "t0", Some("s0"), "claude");
        thread_named(&t, ("p1", "other"), "t1", Some("s1"), "claude", None);
        pane(&t, &["s0", "s1"], FREE, "❯");
        record_steer(&t, &Caller::Owner, "t0", "For the slow one");
        record_steer(&t, &Caller::Owner, "t1", "Turn left");
        let (gate, pass) = held_pass(&t).await;
        *t.env.panes.hold.borrow_mut() = None;
        t.env.threads.steered("t1");
        turns().await;
        assert_eq!(typed(&t).len(), 2);
        gate.finish();
        pass.await.unwrap();
        assert_eq!(typed(&t).len(), 2, "{:?}", typed(&t));
    });
}

#[test]
fn a_paused_fleet_types_no_steer_even_when_the_pause_comes_after_it() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        t.env.storage.set_paused(true).unwrap();
        steer(&t, "t1", "Turn left");
        turns().await;
        assert!(typed(&t).is_empty(), "paused before");
        t.env.storage.set_paused(false).unwrap();

        t.env.threads.steered("t1");
        t.env.storage.set_paused(true).unwrap();
        turns().await;
        assert!(typed(&t).is_empty(), "paused before the call starts");
        t.env.storage.set_paused(false).unwrap();

        let storage = Rc::clone(&t.env.storage);
        *t.env.panes.state_hook.borrow_mut() = Some(Rc::new(move |_| {
            storage.set_paused(true).unwrap();
            Box::pin(async { Some(Ok(FREE)) })
        }));
        t.env.threads.steered("t1");
        turns().await;
        assert!(typed(&t).is_empty(), "paused while the pane is read");

        *t.env.panes.state_hook.borrow_mut() = None;
        t.env.storage.set_paused(false).unwrap();
        t.env.threads.sweep().await.unwrap();
        assert_eq!(steers(&t), to("s1", &["Turn left"]));
    });
}

#[test]
fn only_the_owners_steer_enters_a_working_claude_pane_at_once() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "codex");
        thread_under(&t, "w1", Some("sw1"), "claude", Some("t1"));
        let coordinator = Caller::Session {
            session_id: "s1".into(),
        };
        pane(&t, &["sw1"], BUSY, "❯");
        steer_as(&t, &coordinator, "w1", "From the coordinator");
        turns().await;
        assert!(typed(&t).is_empty(), "a working pane");
        pane(&t, &["sw1"], FREE, "❯ half typed");
        t.env.threads.steered("w1");
        turns().await;
        assert!(typed(&t).is_empty(), "a filled input box");
        pane(&t, &["sw1"], FREE, "❯");
        t.env.threads.steered("w1");
        turns().await;
        assert_eq!(steers(&t), to("sw1", &["From the coordinator"]));
        pane(&t, &["sw1"], BUSY, "❯");
        steer(&t, "w1", "From the owner");
        turns().await;
        let both = ["From the coordinator", "From the owner"];
        assert_eq!(steers(&t), to("sw1", &both));
    });
}

#[test]
fn steers_wake_a_sleeping_thread_at_once_in_one_session() {
    run(async {
        let mut t = rig();
        t.env.threads = (t.env.restart)(&|deps| deps.busy_wait_ms = Some(5_000));
        t.env.panes.start_with.set("started");
        thread(&t, "t1", None, "claude");
        t.env
            .storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .unwrap();
        let gate = Done::new();
        *t.env.panes.hold.borrow_mut() = Some(gate.clone());
        let first = steer(&t, "t1", "One");
        turns().await;
        assert_eq!(t.env.panes.starts.borrow().len(), 1);
        let second = steer(&t, "t1", "Two");
        t.env.threads.sweep().await.unwrap();
        assert_eq!(t.env.panes.starts.borrow().len(), 1);
        gate.finish();
        turns().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        t.env.threads.sweep().await.unwrap();
        assert_eq!(t.env.panes.starts.borrow().len(), 1);
        for id in [first, second] {
            let copies = typed(&t)
                .iter()
                .filter(|(_, text)| text.contains(&id))
                .count();
            assert_eq!(copies, 1, "{:?}", typed(&t));
        }
    });
}

#[test]
fn a_runtime_that_does_not_answer_for_one_thread_holds_no_other() {
    run(async {
        let t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        thread_named(&t, ("p1", "other"), "t2", Some("s2"), "claude", None);
        pane(&t, &["s1", "s2"], FREE, "❯");
        *t.env.panes.state_hook.borrow_mut() = Some(Rc::new(|id| {
            Box::pin(async move {
                if id == "s1" {
                    std::future::pending::<()>().await;
                }
                None
            })
        }));
        steer(&t, "t1", "Never read");
        turns().await;
        steer(&t, "t2", "Turn left");
        turns().await;
        assert_eq!(steers(&t), to("s2", &["Turn left"]));
        record_steer(&t, &Caller::Owner, "t2", "Then stop");
        t.env.threads.sweep().await.unwrap();
        assert_eq!(steers(&t), to("s2", &["Turn left", "Then stop"]));
    });
}

#[test]
fn a_steer_recorded_before_a_restart_is_typed_by_the_next_pass() {
    run(async {
        let mut t = rig();
        thread(&t, "t1", Some("s1"), "claude");
        pane(&t, &["s1"], FREE, "❯");
        steer(&t, "t1", "Turn left");
        t.env.stopping.set(true);
        turns().await;
        assert!(typed(&t).is_empty());
        t.env.stopping.set(false);
        t.env.threads = (t.env.restart)(&|_| {});
        t.env.threads.sweep().await.unwrap();
        t.env.threads.sweep().await.unwrap();
        assert_eq!(steers(&t), to("s1", &["Turn left"]));
    });
}

const CODEX: &str = "\n›\n";

/// The session of each wait for rest, and whether Fleet still waits.
fn waits(t: &Rig) -> Vec<(String, bool)> {
    let waits = t.env.panes.waits.borrow();
    waits
        .iter()
        .map(|wait| (wait.session.clone(), !wait.end.is_closed()))
        .collect()
}

/// Ends the last wait for rest as the pane runtime does.
async fn rested(t: &Rig, said: bool) {
    let wait = t.env.panes.waits.borrow_mut().pop().expect("a wait");
    wait.end.send(said).expect("Fleet waits");
    turns().await;
}

fn busy_thread() -> Rig {
    let t = rig();
    thread(&t, "t1", Some("s1"), "codex");
    pane(&t, &["s1"], BUSY, CODEX);
    t
}

#[test]
fn what_waits_for_a_working_agent_is_typed_in_order_once_it_rests() {
    run(async {
        let t = busy_thread();
        t.env.threads.sweep().await.unwrap();
        assert!(waits(&t).is_empty(), "nothing to type");
        ask(&t, "t1", "How far are you?").await.expect("ask");
        steer(&t, "t1", "Turn left");
        turns().await;
        steer(&t, "t1", "Then stop");
        turns().await;
        t.env.threads.sweep().await.unwrap();
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
        assert_eq!(waits(&t), [("s1".into(), true)], "one for the thread");
        pane(&t, &["s1"], FREE, CODEX);
        rested(&t, true).await;
        let order = ["How far are you?", "Turn left", "Then stop"];
        assert_eq!(steers(&t), to("s1", &order));
        t.env.threads.sweep().await.unwrap();
        assert_eq!(typed(&t).len(), 3);
        assert!(waits(&t).is_empty(), "nothing waits any more");
    });
}

#[test]
fn an_agent_that_starts_again_at_once_gets_it_after_that_turn() {
    run(async {
        let t = busy_thread();
        steer(&t, "t1", "Turn left");
        turns().await;
        tokio::time::sleep(Duration::from_millis(1_050)).await;
        rested(&t, true).await;
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
        assert_eq!(waits(&t), [("s1".into(), true)], "the next turn");
        pane(&t, &["s1"], FREE, CODEX);
        rested(&t, true).await;
        assert_eq!(steers(&t), to("s1", &["Turn left"]));
    });
}

#[test]
fn a_wait_that_ends_at_once_for_a_working_agent_is_left_to_the_pass() {
    run(async {
        let t = busy_thread();
        t.env.panes.rests_at_once.set(true);
        steer(&t, "t1", "Turn left");
        for pass in 1..4 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            steer(&t, "t1", "Then stop");
            turns().await;
            assert_eq!(waits(&t).len(), pass, "one wait for each pass");
            t.env.threads.sweep().await.unwrap();
            turns().await;
        }
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
        t.env.panes.rests_at_once.set(false);
        t.env.threads.sweep().await.unwrap();
        pane(&t, &["s1"], FREE, CODEX);
        rested(&t, true).await;
        assert_eq!(steers(&t)[0], ("s1".into(), "Turn left".into()));
    });
}

#[test]
fn the_pass_and_a_rest_at_the_same_moment_type_it_once() {
    run(async {
        for busy_wait_ms in [0, 5_000] {
            let mut t = busy_thread();
            t.env.threads = (t.env.restart)(&|deps| deps.busy_wait_ms = Some(busy_wait_ms));
            steer(&t, "t1", "Turn left");
            turns().await;
            pane(&t, &["s1"], FREE, CODEX);
            let (gate, pass) = held_pass(&t).await;
            rested(&t, true).await;
            gate.finish();
            pass.await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(steers(&t), to("s1", &["Turn left"]), "{busy_wait_ms}");
        }
    });
}

#[test]
fn only_a_working_agent_is_waited_for_and_a_failed_wait_is_left_to_the_pass() {
    run(async {
        let t = busy_thread();
        steer(&t, "t1", "Turn left");
        turns().await;
        for status in [AgentStatus::Blocked, AgentStatus::Unknown] {
            pane(&t, &["s1"], PaneStatus::Agent(status), CODEX);
            if !waits(&t).is_empty() {
                rested(&t, true).await;
            }
            t.env.threads.sweep().await.unwrap();
            assert!(waits(&t).is_empty(), "{status:?}");
        }
        pane(&t, &["s1"], BUSY, CODEX);
        t.env.threads.sweep().await.unwrap();
        for _ in 0..2 {
            rested(&t, false).await;
            assert!(waits(&t).is_empty(), "no wait before the next pass");
            t.env.threads.sweep().await.unwrap();
            assert_eq!(waits(&t), [("s1".into(), true)]);
        }
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
    });
}

#[test]
fn a_wait_ends_with_a_pause_the_steer_the_session_and_the_daemon() {
    run(async {
        let mut t = busy_thread();
        let asked = steer(&t, "t1", "Turn left");
        turns().await;
        t.env.storage.set_paused(true).unwrap();
        t.env.threads.sweep().await.unwrap();
        turns().await;
        assert_eq!(waits(&t), [("s1".into(), false)], "paused");
        t.env.storage.set_paused(false).unwrap();

        t.env.threads.sweep().await.unwrap();
        t.env.storage.set_paused(true).unwrap();
        pane(&t, &["s1"], FREE, CODEX);
        rested(&t, true).await;
        assert!(typed(&t).is_empty(), "a rest during a pause");
        t.env.storage.set_paused(false).unwrap();

        pane(&t, &["s1"], BUSY, CODEX);
        t.env.threads.sweep().await.unwrap();
        assert!(waits(&t)[1].1);
        t.env.threads.stop().await;
        turns().await;
        assert!(!waits(&t)[1].1, "the daemon stops");
        t.env.threads = (t.env.restart)(&|_| {});
        t.env.threads.sweep().await.unwrap();
        assert_eq!(waits(&t)[2], ("s1".into(), true), "it started again");

        let place = PaneFields {
            agent_name: "t1".into(),
            cwd: "/w/p1/threads/t1".into(),
            thread: Some("t1".into()),
        };
        let run_id = t.env.run_id;
        let storage = &t.env.storage;
        storage
            .begin_session("s2", run_id, "codex", Some(&place), None, None, None)
            .unwrap();
        let fields = ThreadFields {
            session_id: Some("s2".into()),
            error: None,
        };
        storage
            .set_thread_state("t1", ThreadState::Working, &fields)
            .unwrap();
        pane(&t, &["s2"], BUSY, CODEX);
        t.env.threads.sweep().await.unwrap();
        turns().await;
        assert_eq!(waits(&t)[2..], [("s1".into(), false), ("s2".into(), true)]);

        t.env
            .storage
            .mark_ask_typed(&asked, &iso_string(now_ms()))
            .unwrap();
        t.env.threads.sweep().await.unwrap();
        turns().await;
        assert!(!waits(&t)[3].1, "nothing waits any more");
        assert!(typed(&t).is_empty(), "{:?}", typed(&t));
    });
}
