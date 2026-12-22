mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{FleetSpec, HarnessKind, ProjectSpec};
use fleet::daemon::asks::{AsksOptions, create_asks};
use fleet::daemon::exchange::{INTERLOCUTOR, actor, actor_label};
use fleet::daemon::panes::PaneStatus;
use fleet::daemon::routing::controls_thread;
use fleet::harness::run::AbortSignal;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, QuestionFrom, SessionEnd, SessionOutcome, ThreadFields,
    ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::rc::Rc;
use support::{Env, as_session, git, owner, params, project_with, repos, setup};

const BACKEND: &str = "acmeco-backend";
const FRONTEND: &str = "acmeco-frontend";
const DAY_MS: i64 = 24 * 60 * 60_000;

/// Specialists `acmeco-backend` (sessions `f1`, `f2`) and `acmeco-frontend`
/// (`g1`); `scout` (`n1`) is an agent that is no specialist.
fn rig() -> Env {
    let env = setup(vec![project_with(|spec: &mut ProjectSpec| {
        spec.thread_harness.kind = HarnessKind::Claude;
    })]);
    env.storage.set_specialists([
        (BACKEND.to_string(), Vec::new()),
        (FRONTEND.to_string(), Vec::new()),
    ]);
    for (id, agent) in [
        ("f1", BACKEND),
        ("f2", BACKEND),
        ("g1", FRONTEND),
        ("n1", "scout"),
    ] {
        env.storage
            .begin_session(id, env.run_id, "claude", None, Some(agent), None, None)
            .expect("session");
    }
    env
}

async fn start(env: &Env, session: &str, slug: &str) -> Result<String, String> {
    env.threads
        .start(
            &as_session(session),
            Some(&params(&[("slug", json!(slug))])),
        )
        .await
        .map(|started| started.thread)
        .map_err(|error| error.message().to_string())
}

fn end(env: &Env, session: &str) {
    env.storage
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

fn label(env: &Env, session: &str) -> Result<String, String> {
    actor(&env.storage, &as_session(session), "act", "acts")
        .map(|actor| actor_label(&actor))
        .map_err(|error| error.message().to_string())
}

fn controls(env: &Env, session: &str, thread: &str) -> bool {
    controls_thread(&env.storage, &as_session(session), &env.thread(thread)).is_ok()
}

const REFUSED: &str =
    "act refused: only the owner, chief-of-staff, a specialist or a coordinator thread acts";

#[test]
fn acts_as_a_specialist_only_from_an_open_session_of_one() {
    run(async {
        let env = rig();
        assert_eq!(label(&env, "f1"), Ok(format!("specialist:{BACKEND}")));
        assert_eq!(label(&env, "n1"), Err(REFUSED.to_string()));
        end(&env, "f2");
        assert_eq!(label(&env, "f2"), Err(REFUSED.to_string()));
        env.storage.set_specialists([]);
        assert_eq!(label(&env, "f1"), Err(REFUSED.to_string()));
    });
}

#[test]
fn starts_a_top_level_thread_that_coordinates_nothing() {
    run(async {
        let env = rig();
        let id = start(&env, "f1", "login").await.expect("start");
        let thread = env.thread(&id);
        assert_eq!(thread.parent, None);
        assert_eq!(thread.created_by, "f1");
        assert_eq!(
            env.storage.specialist_of(&thread).expect("read"),
            Some(BACKEND.to_string())
        );
        assert!(
            start(&env, "n1", "other")
                .await
                .expect_err("not a specialist")
                .contains("only the owner or chief-of-staff starts a thread")
        );
        let pane = thread.session_id.clone().expect("its pane");
        let handoff: String = env
            .panes
            .prompts
            .borrow()
            .iter()
            .filter(|prompt| prompt.id == pane)
            .map(|prompt| prompt.text.clone())
            .collect();
        assert!(
            handoff.contains(&format!("Specialist {BACKEND} started you")),
            "{handoff}"
        );
        assert!(!handoff.contains("You coordinate this thread"), "{handoff}");
        assert!(
            handoff.contains("`fleet question` hands it your question"),
            "{handoff}"
        );
        assert_eq!(
            start(&env, &pane, "child").await,
            Err(format!(
                "thread start refused: thread {id} was started by specialist {BACKEND} and starts no thread; ask with `fleet question`"
            ))
        );
        assert_eq!(label(&env, &pane), Err(REFUSED.to_string()));
        let lead = env
            .threads
            .start(
                &as_session("f1"),
                Some(&params(&[("slug", json!("lead")), ("plan", json!(true))])),
            )
            .await
            .expect("a planned second")
            .thread;
        assert!(env.thread(&lead).parent.is_none());
        assert!(env.thread(&lead).plan);
        end(&env, "f2");
        assert!(
            start(&env, "f2", "late")
                .await
                .expect_err("an ended session")
                .contains("only the owner or chief-of-staff starts a thread")
        );
    });
}

#[test]
fn starts_more_than_eight_open_threads_for_one_specialist() {
    run(async {
        let env = rig();
        // One session alone goes past eight open threads.
        for n in 0..12 {
            start(&env, "f1", &format!("t{n}"))
                .await
                .expect("no open-thread cap");
        }
        start(&env, "g1", "front")
            .await
            .expect("another specialist");
    });
}

#[test]
fn starts_more_than_twenty_threads_for_one_specialist_in_a_day() {
    run(async {
        let env = rig();
        for n in 0..22 {
            let id = format!("old{n}");
            env.storage
                .record_thread(&NewThread {
                    id: id.clone(),
                    project: "p1".into(),
                    slug: id.clone(),
                    repo: None,
                    dir: format!("{}/threads/{id}", env.dir),
                    task: "Do it.".into(),
                    created_by: "f1".into(),
                    kind: None,
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                })
                .expect("record");
            env.storage
                .set_thread_state(&id, ThreadState::Failed, &ThreadFields::default())
                .expect("fail");
        }
        start(&env, "f1", "more").await.expect("no daily cap");
        start(&env, "f2", "other").await.expect("no daily cap");
    });
}

#[test]
fn controls_asks_and_hands_over_only_the_threads_its_sessions_started() {
    run(async {
        let env = rig();
        let id = start(&env, "f1", "login").await.expect("start");
        let mine = env.thread(&id);
        assert!(
            mine.repo.is_none(),
            "creator access also covers threads without a repo"
        );
        end(&env, "f1");
        assert!(
            controls(&env, "f2", &id),
            "a later session of the same specialist"
        );
        assert!(!controls(&env, "g1", &id), "another specialist");
        assert!(!controls(&env, "n1", &id), "not a specialist");
        let owned = start_owned(&env).await;
        assert!(!controls(&env, "f2", &owned), "the owner's thread");
        assert_eq!(
            env.threads
                .handover(
                    &as_session("g1"),
                    Some(&json!({"id": id, "step": "Next.", "harness": "pi"})),
                )
                .await
                .map(|_| ())
                .map_err(|error| error.message().to_string()),
            Err(format!(
                "thread handover refused: specialist {FRONTEND} hands over only the threads it started"
            ))
        );
        let pane = mine.session_id.clone().expect("its pane");
        env.panes.set_screen(&pane, "❯");
        let handed = env
            .threads
            .handover(
                &as_session("f2"),
                Some(&json!({"id": id, "step": "Next.", "harness": "pi"})),
            )
            .await
            .expect("its own thread");
        assert_eq!(handed.to_value()["harness"], "pi");
        let asks = create_asks(AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
        ));
        let ask = |session: &'static str, thread: String| {
            let asks = Rc::clone(&asks);
            async move {
                asks.ask_thread(
                    session,
                    Some(&json!({ "thread": thread, "request": "How far?" })),
                    &AbortSignal::default(),
                )
                .await
                .map_err(|error| error.message().to_string())
            }
        };
        let asked = ask("f2", mine.id.clone()).await.expect("its own thread");
        assert_eq!(asked["from"], BACKEND);
        let refused = "ask thread refused: only chief-of-staff, the thread's specialist or its coordinator asks a thread; a thread asks its coordinator or the owner with `fleet question` and reads other threads in `fleet context`";
        assert_eq!(
            ask("g1", mine.id.clone()).await.err().as_deref(),
            Some(refused)
        );
        assert_eq!(ask("f2", owned).await.err().as_deref(), Some(refused));
    });
}

#[test]
fn lets_the_chief_ask_and_steer_a_thread_a_specialist_started() {
    run(async {
        let env = rig();
        let id = start(&env, "f1", "login").await.expect("start");
        let fields = PaneFields {
            agent_name: "exchange".into(),
            cwd: "/w".into(),
            thread: None,
        };
        env.storage
            .begin_session(
                "exchange",
                env.run_id,
                "claude",
                Some(&fields),
                Some(INTERLOCUTOR),
                None,
                None,
            )
            .expect("exchange");
        let asks = create_asks(AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
        ));
        let asked = asks
            .ask_thread(
                "exchange",
                Some(&json!({ "thread": id, "request": "How far?" })),
                &AbortSignal::default(),
            )
            .await
            .expect("the chief asks a specialist's thread");
        assert_eq!(asked["from"], INTERLOCUTOR);
        let steer = |session: &str, thread: &str| {
            fleet::daemon::routing::steer(
                &env.storage,
                &as_session(session),
                Some(&json!({ "id": thread, "request": "Continue" })),
            )
            .map_err(|error| error.message().to_string())
        };
        assert_eq!(
            steer("exchange", &id).expect("the chief steers a specialist's thread")["queued"],
            true
        );
        assert_eq!(
            steer("f1", &id).expect("the specialist that started it steers")["queued"],
            true
        );
        let other = start(&env, "f1", "other").await.expect("other");
        let thread_session = env.thread(&id).session_id.expect("its session");
        assert!(
            steer(&thread_session, &other)
                .expect_err("a thread does not steer another thread")
                .contains("steers it")
        );
    });
}

async fn start_owned(env: &Env) -> String {
    env.threads
        .start(&owner(), Some(&params(&[("slug", json!("owned"))])))
        .await
        .expect("owner start")
        .thread
}

#[test]
fn keeps_the_ended_session_that_started_a_live_thread() {
    run(async {
        let env = rig();
        let id = start(&env, "f1", "login").await.expect("start");
        end(&env, "f1");
        end(&env, "n1");
        env.storage
            .prune(&iso_string(now_ms() + DAY_MS))
            .expect("prune");
        assert!(env.storage.session("f1").expect("read").is_some());
        assert!(env.storage.session("n1").expect("read").is_none());
        assert_eq!(
            env.storage.specialist_of(&env.thread(&id)).expect("read"),
            Some(BACKEND.to_string())
        );
    });
}

#[test]
fn refuses_a_specialist_that_answers_its_own_question() {
    run(async {
        let env = rig();
        for (id, from) in [("q1", BACKEND), ("q2", FRONTEND)] {
            env.storage
                .ask_question(
                    &NewQuestion {
                        id: id.into(),
                        from: QuestionFrom::Agent(from.into()),
                        project: Some("p1".into()),
                        chain: id.into(),
                        digest: id.into(),
                        session_id: None,
                        text: "Ship it?".into(),
                        options: Vec::new(),
                        created_at: iso_string(now_ms()),
                    },
                    false,
                    false,
                )
                .expect("question");
        }
        let asks = create_asks(AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
        ));
        let answer = |id: &str| {
            asks.answer_by(&as_session("f1"), Some(&json!({"id": id, "text": "yes"})))
                .map(|_| ())
                .map_err(|error| error.message().to_string())
        };
        assert_eq!(
            answer("q1"),
            Err(format!(
                "answer-question refused: question q1 is specialist {BACKEND}'s own; the owner or the interlocutor answers it: end your turn and wait"
            ))
        );
        answer("q2").expect("another specialist's question");
    });
}

#[test]
fn lets_the_chief_start_a_code_thread_on_a_specialists_repo() {
    run(async {
        let server = repos();
        let other = repos();
        let url = "https://github.com/Acme/Server.git";
        git(&server.clone, &["remote", "set-url", "origin", url]);
        git(
            &server.clone,
            &["config", &format!("url.{}.insteadOf", server.origin), url],
        );
        let paths = vec![server.clone.clone(), other.clone.clone()];
        let env = setup(vec![project_with(move |spec: &mut ProjectSpec| {
            spec.thread_harness.kind = HarnessKind::Claude;
            spec.repos = paths;
        })]);
        env.storage
            .set_specialists([(BACKEND.to_string(), vec!["acme/server".to_string()])]);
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
            .expect("chief");
        env.storage
            .begin_session("f1", env.run_id, "claude", None, Some(BACKEND), None, None)
            .expect("specialist");
        let start_on = |caller: fleet::peer::caller::Caller, slug: &str, repo: Option<&str>| {
            let mut fields = vec![("slug", json!(slug))];
            match repo {
                Some(repo) => fields.push(("repo", json!(repo))),
                None => fields.push(("discussion", json!(true))),
            }
            let threads = Rc::clone(&env.threads);
            let params = params(&fields);
            async move {
                threads
                    .start(&caller, Some(&params))
                    .await
                    .map(|_| ())
                    .map_err(|error| error.message().to_string())
            }
        };
        start_on(as_session("x1"), "fix", Some(&server.clone))
            .await
            .expect("the chief on a specialist's repo");
        start_on(as_session("x1"), "elsewhere", Some(&other.clone))
            .await
            .expect("another repo");
        start_on(as_session("x1"), "talk", None)
            .await
            .expect("a discussion");
        start_on(owner(), "mine", Some(&server.clone))
            .await
            .expect("the owner");
        start_on(as_session("f1"), "its-own", Some(&server.clone))
            .await
            .expect("the specialist");
    });
}

#[test]
fn hands_its_threads_questions_to_the_specialist_which_answers_them() {
    run(async {
        let env = rig();
        let id = start(&env, "f1", "login").await.expect("start");
        let pane = env.thread(&id).session_id.clone().expect("its pane");
        let owned = start_owned(&env).await;
        let owned_pane = env.thread(&owned).session_id.clone().expect("its pane");
        let asks = create_asks(AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
        ));
        let ask = |session: &str| {
            asks.question(
                session,
                Some(
                    &json!({ "text": "Which API?", "options": [{ "key": "a", "label": "REST" }] }),
                ),
            )
            .expect("question")
        };
        let handed = ask(&pane);
        assert_eq!(handed["coordinator"], true);
        assert_eq!(handed.get("escalatedAt"), None);
        assert_eq!(
            ask(&owned_pane).get("coordinator"),
            None,
            "an owner's thread"
        );
        let qid = handed["id"].as_str().expect("id").to_string();
        let answer = |session: &str| {
            asks.answer_worker(session, Some(&json!({ "id": qid, "key": "a" })))
                .map(|record| record.answered_by)
                .map_err(|error| error.message().to_string())
        };
        for session in ["g1", "n1", owned_pane.as_str()] {
            assert_eq!(
                answer(session),
                Err(format!(
                    "answer-worker refused: session {session} is not the coordinator of thread {id}"
                ))
            );
        }
        end(&env, "f1");
        assert_eq!(
            answer("f2"),
            Ok(Some(format!("specialist:{BACKEND}"))),
            "a later session of the same specialist"
        );
    });
}

fn domain_asks() -> (Env, Rc<fleet::daemon::asks::Asks>, String) {
    domain_asks_kind(None)
}

fn domain_asks_kind(
    kind: Option<fleet::storage::db::ThreadKind>,
) -> (Env, Rc<fleet::daemon::asks::Asks>, String) {
    let env = rig();
    env.storage.set_specialists([
        (BACKEND.into(), vec!["acme/server".into()]),
        (FRONTEND.into(), vec!["acme/app".into()]),
    ]);
    let repo = format!("{}/domain-repo", env.dir);
    std::fs::create_dir_all(&repo).expect("repo dir");
    git(&repo, &["init", "--quiet"]);
    git(
        &repo,
        &[
            "config",
            "remote.origin.url",
            "https://github.com/Acme/App.git",
        ],
    );
    env.record("leader", "p1");
    env.storage
        .record_thread(&NewThread {
            id: "domain-worker".into(),
            project: "p1".into(),
            slug: "domain-worker".into(),
            repo: Some(repo.clone()),
            dir: format!("{}/worker", env.dir),
            task: "Do it.".into(),
            created_by: "owner".into(),
            kind,
            parent: Some("leader".into()),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("worker");
    env.session("worker-session", "domain-worker", "worker");
    env.storage
        .set_thread_state(
            "domain-worker",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some("worker-session".into()),
                error: None,
            },
        )
        .expect("working");
    let asks = create_asks(AsksOptions::new(
        Rc::clone(&env.storage),
        FleetSpec {
            timezone: "UTC".into(),
            agents: Vec::new(),
            projects: Vec::new().into(),
        },
    ));
    (env, asks, repo)
}

async fn domain_ask(
    asks: &fleet::daemon::asks::Asks,
    session: &str,
) -> Result<serde_json::Value, String> {
    asks.ask_thread(
        session,
        Some(&json!({"thread": "domain-worker", "request": "What remains?"})),
        &AbortSignal::default(),
    )
    .await
    .map_err(|e| e.message().to_string())
}

#[test]
fn repository_specialist_can_ask_an_existing_worker_without_controlling_it() {
    run(async {
        let (env, asks, _) = domain_asks();
        assert!(!controls(&env, "g1", "domain-worker"));
        let ask = domain_ask(&asks, "g1")
            .await
            .expect("repository specialist asks legacy worker");
        assert_eq!(ask["from"], FRONTEND);
        assert_eq!(ask["to"], "thread:domain-worker");
        let id = ask["id"].as_str().expect("ask id");
        asks.answer(
            "worker-session",
            Some(&json!({"id": id, "answer": "Review remains."})),
        )
        .expect("worker answer");
        let answered = asks
            .ask_result_by(&as_session("g1"), Some(&json!({"id": id})))
            .expect("read own ordinary ask");
        assert_eq!(answered.answer.as_deref(), Some("Review remains."));
        assert!(!controls(&env, "g1", "domain-worker"));
        assert!(
            env.threads
                .handover(
                    &as_session("g1"),
                    Some(&json!({
                        "id": "domain-worker", "step": "Next.", "harness": "pi",
                    }))
                )
                .await
                .expect_err("domain does not grant handover")
                .message()
                .contains("hands over only the threads it started")
        );
        assert!(
            fleet::daemon::routing::steer(
                &env.storage,
                &as_session("g1"),
                Some(&json!({
                    "id": "domain-worker", "request": "Continue",
                }))
            )
            .expect_err("domain does not grant steer")
            .message()
            .contains("steers it")
        );
        env.session("leader-session", "leader", "leader");
        env.storage
            .set_thread_state(
                "leader",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("leader-session".into()),
                    error: None,
                },
            )
            .expect("leader working");
        let question = asks
            .question(
                "worker-session",
                Some(&json!({"text": "Continue?", "options": [{"key":"y","label":"Yes"}]})),
            )
            .expect("worker question");
        assert_eq!(question["coordinator"], true);
        assert!(
            asks.answer_worker("g1", Some(&json!({"id": question["id"], "key": "y"})))
                .expect_err("domain does not grant answer-worker")
                .message()
                .contains("is not the coordinator")
        );
        asks.answer_worker(
            "leader-session",
            Some(&json!({"id": question["id"], "key": "y"})),
        )
        .expect("real coordinator still answers");
    });
}

#[test]
fn repository_asks_refuse_other_callers_and_non_domain_origins_without_recording() {
    run(async {
        let (env, asks, repo) = domain_asks();
        for session in ["f1", "n1", "missing"] {
            assert!(domain_ask(&asks, session).await.is_err(), "{session}");
        }
        for origin in [
            "https://github.com/acme/server.git",
            "https://example.com/acme/app.git",
            "bad-origin",
        ] {
            git(&repo, &["config", "remote.origin.url", origin]);
            assert!(domain_ask(&asks, "g1").await.is_err(), "{origin}");
        }
        git(&repo, &["config", "--unset", "remote.origin.url"]);
        assert!(domain_ask(&asks, "g1").await.is_err());
        git(
            &repo,
            &["config", "remote.origin.url", "git@github.com:ACME/APP.git"],
        );
        domain_ask(&asks, "g1")
            .await
            .expect("neighboring accepted control");
        end(&env, "g1");
        assert!(domain_ask(&asks, "g1").await.is_err());
        assert_eq!(env.storage.asks_from(FRONTEND, 100).expect("asks").len(), 1);
        assert!(
            env.storage
                .asks_from(BACKEND, 100)
                .expect("asks")
                .is_empty()
        );
    });
}

#[test]
fn repository_asks_accept_ssh_origins_and_live_worker_states() {
    run(async {
        for state in [
            ThreadState::Working,
            ThreadState::Blocked,
            ThreadState::Sleeping,
        ] {
            let (env, asks, repo) = domain_asks();
            git(
                &repo,
                &["config", "remote.origin.url", "git@github.com:ACME/APP.git"],
            );
            env.storage
                .set_thread_state("domain-worker", state, &ThreadFields::default())
                .expect("state");
            domain_ask(&asks, "g1").await.expect("live worker");
        }
    });
}

#[test]
fn repository_asks_use_current_deterministic_roster_and_keep_other_rights_private() {
    run(async {
        let (env, asks, _) = domain_asks();
        env.storage.set_specialists([
            (BACKEND.into(), vec!["acme/app".into()]),
            (FRONTEND.into(), vec!["acme/app".into()]),
        ]);
        assert!(
            domain_ask(&asks, "g1").await.is_err(),
            "first specialist by name owns shared repo"
        );
        domain_ask(&asks, "f1").await.expect("selected specialist");
        assert!(!controls(&env, "f1", "domain-worker"));
        assert!(
            !fleet::daemon::routing::can_read_thread(
                &env.storage,
                &as_session("f1"),
                "domain-worker"
            )
            .expect("read policy")
        );
        env.storage.set_specialists([]);
        assert!(domain_ask(&asks, "f1").await.is_err(), "removed specialist");
    });
}

#[test]
fn repository_asks_refuse_paused_and_terminal_workers() {
    run(async {
        let (env, asks, _) = domain_asks();
        env.storage.set_paused(true).expect("pause");
        assert!(domain_ask(&asks, "g1").await.is_err());
        env.storage.set_paused(false).expect("resume");
        for state in [ThreadState::Starting, ThreadState::Failed] {
            env.storage
                .set_thread_state("domain-worker", state, &ThreadFields::default())
                .expect("state");
            assert!(domain_ask(&asks, "g1").await.is_err(), "{state}");
        }
        env.storage
            .resolve_thread(
                "domain-worker",
                &fleet::storage::db::Resolved {
                    resolution: fleet::storage::db::ThreadResolution::Done,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve");
        assert!(domain_ask(&asks, "g1").await.is_err());
        assert!(
            env.storage
                .asks_from(FRONTEND, 100)
                .expect("asks")
                .is_empty()
        );
    });
}

#[test]
fn repository_asks_do_not_trust_pr_urls_worktree_origins_or_discussions() {
    run(async {
        let (env, asks, repo) = domain_asks();
        env.storage
            .set_thread_pr(
                "domain-worker",
                Some(&fleet::storage::db::ThreadPr {
                    number: 1,
                    url: "https://github.com/acme/app/pull/1".into(),
                    state: fleet::storage::db::PrState::Open,
                    waiting: None,
                }),
            )
            .expect("PR");
        let worktree = env.thread("domain-worker").dir;
        std::fs::create_dir_all(&worktree).expect("worktree");
        git(&worktree, &["init", "--quiet"]);
        git(
            &worktree,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/acme/app.git",
            ],
        );
        git(
            &repo,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/acme/server.git",
            ],
        );
        assert!(
            domain_ask(&asks, "g1").await.is_err(),
            "PR/worktree cannot override persisted repo origin"
        );
        assert!(
            env.storage
                .asks_from(FRONTEND, 100)
                .expect("asks")
                .is_empty()
        );
        let (env, asks, _) = domain_asks_kind(Some(fleet::storage::db::ThreadKind::Discussion));
        assert!(
            domain_ask(&asks, "g1").await.is_err(),
            "no domain grant for discussions"
        );
        assert!(
            env.storage
                .asks_from(FRONTEND, 100)
                .expect("asks")
                .is_empty()
        );
    });
}

#[test]
fn repository_asks_recheck_identity_roster_pause_and_target_after_git_lookup() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;
    run(async {
        for change in [
            "none",
            "ended",
            "identity",
            "removed",
            "reassigned",
            "paused",
            "failed",
            "resolved",
            "repo",
            "kind",
        ] {
            let (env, _, _) = domain_asks();
            let script = format!("{}/slow git", env.dir);
            std::fs::write(&script, "#!/bin/sh\nprintf ready > \"$0.ready\"\nwhile [ ! -e \"$0.release\" ]; do /bin/sleep 0.01; done\nexec /usr/bin/git \"$@\"\n").expect("script");
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
                .expect("permissions");
            let mut options = AsksOptions::new(
                Rc::clone(&env.storage),
                FleetSpec {
                    timezone: "UTC".into(),
                    agents: Vec::new(),
                    projects: Vec::new().into(),
                },
            );
            options.git = script.clone();
            let asks = create_asks(options);
            let mutate = async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    while !std::path::Path::new(&format!("{script}.ready")).exists() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("configured git was invoked");
                match change {
                    "none" => {}
                    "ended" => end(&env, "g1"),
                    "removed" => env.storage.set_specialists([]),
                    "reassigned" => env.storage.set_specialists([
                        (BACKEND.into(), vec!["acme/app".into()]),
                        (FRONTEND.into(), Vec::new()),
                    ]),
                    "paused" => env.storage.set_paused(true).expect("pause"),
                    "failed" => {
                        env.storage
                            .set_thread_state(
                                "domain-worker",
                                ThreadState::Failed,
                                &ThreadFields::default(),
                            )
                            .expect("fail");
                    }
                    "resolved" => {
                        env.storage
                            .resolve_thread(
                                "domain-worker",
                                &fleet::storage::db::Resolved {
                                    resolution: fleet::storage::db::ThreadResolution::Done,
                                    head: None,
                                    kept: None,
                                },
                            )
                            .expect("resolve");
                    }
                    _ => {
                        let db = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir))
                            .expect("fixture db");
                        let sql = match change {
                            "identity" => {
                                "UPDATE sessions SET agent = 'acmeco-backend' WHERE id = 'g1'"
                            }
                            "repo" => {
                                "UPDATE threads SET repo = '/other/repo' WHERE id = 'domain-worker'"
                            }
                            "kind" => {
                                "UPDATE threads SET kind = 'discussion' WHERE id = 'domain-worker'"
                            }
                            _ => unreachable!(),
                        };
                        db.execute(sql, []).expect("fixture metadata change");
                    }
                }
                std::fs::write(format!("{script}.release"), "go").expect("release");
            };
            let (result, ()) = tokio::join!(domain_ask(&asks, "g1"), mutate);
            assert_eq!(result.is_ok(), change == "none", "{change}: {result:?}");
            assert_eq!(
                env.storage.asks_from(FRONTEND, 100).expect("asks").len(),
                usize::from(change == "none"),
                "{change}"
            );
        }
    });
}

#[test]
fn repository_asks_fail_closed_when_configured_git_fails() {
    run(async {
        let (env, _, _) = domain_asks();
        let mut options = AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
        );
        options.git = "/missing/fleet-git".into();
        let asks = create_asks(options);
        assert!(domain_ask(&asks, "g1").await.is_err());
        assert!(
            env.storage
                .asks_from(FRONTEND, 100)
                .expect("asks")
                .is_empty()
        );
    });
}

#[test]
fn repository_asks_refuse_an_origin_inherited_from_a_parent_repository() {
    run(async {
        let (env, asks, repo) = domain_asks();
        git(&env.dir, &["init", "--quiet"]);
        git(
            &env.dir,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/acme/app.git",
            ],
        );
        std::fs::remove_dir_all(std::path::Path::new(&repo).join(".git"))
            .expect("remove base metadata");
        assert!(
            domain_ask(&asks, "g1").await.is_err(),
            "plain directory must not inherit a parent's domain"
        );
        assert!(
            env.storage
                .asks_from(FRONTEND, 100)
                .expect("asks")
                .is_empty()
        );
        git(&repo, &["init", "--quiet"]);
        git(
            &repo,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/acme/app.git",
            ],
        );
        domain_ask(&asks, "g1")
            .await
            .expect("actual repository root accepted");
    });
}

#[test]
fn repository_asks_refuse_an_origin_inherited_from_global_config() {
    use std::os::unix::fs::PermissionsExt;
    run(async {
        let (env, _, repo) = domain_asks();
        git(&repo, &["config", "--unset", "remote.origin.url"]);
        let script = format!("{}/global git", env.dir);
        std::fs::write(
            format!("{script}.global"),
            "[remote \"origin\"]\nurl = https://github.com/acme/app.git\n",
        )
        .expect("global config");
        std::fs::write(
            &script,
            "#!/bin/sh\nexport GIT_CONFIG_GLOBAL=\"$0.global\"\nexec /usr/bin/git \"$@\"\n",
        )
        .expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let mut options = AsksOptions::new(
            Rc::clone(&env.storage),
            FleetSpec {
                timezone: "UTC".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
        );
        options.git = script;
        let asks = create_asks(options);
        assert!(
            domain_ask(&asks, "g1").await.is_err(),
            "global config cannot assign an unrelated repo"
        );
        assert!(
            env.storage
                .asks_from(FRONTEND, 100)
                .expect("asks")
                .is_empty()
        );
        git(
            &repo,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/acme/app.git",
            ],
        );
        domain_ask(&asks, "g1")
            .await
            .expect("local origin accepted");
    });
}

#[test]
fn repository_specialist_can_ask_a_worker_started_by_another_specialist() {
    run(async {
        let (env, asks, _) = domain_asks();
        let db =
            rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("fixture db");
        db.execute(
            "UPDATE threads SET created_by = 'f1' WHERE id = 'domain-worker'",
            [],
        )
        .expect("specialist creator");
        assert_eq!(
            env.storage
                .specialist_of(&env.thread("domain-worker"))
                .expect("creator"),
            Some(BACKEND.into())
        );
        domain_ask(&asks, "g1").await.expect("repo specialist asks");
        domain_ask(&asks, "f2")
            .await
            .expect("creator specialist retains access");
    });
}

#[test]
fn repository_asks_follow_a_worktrees_origin_instead_of_the_common_origin() {
    run(async {
        let (env, asks, repo) = domain_asks();
        git(&repo, &["commit", "--allow-empty", "-qm", "init"]);
        git(
            &repo,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/acme/server.git",
            ],
        );
        let worktree = format!("{}/configured-worktree", env.dir);
        git(&repo, &["worktree", "add", "--detach", &worktree]);
        git(&repo, &["config", "extensions.worktreeConfig", "true"]);
        git(
            &worktree,
            &[
                "config",
                "--worktree",
                "remote.origin.url",
                "https://github.com/acme/app.git",
            ],
        );
        let db =
            rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("fixture db");
        db.execute(
            "UPDATE threads SET repo = ? WHERE id = 'domain-worker'",
            [&worktree],
        )
        .expect("configured base is a worktree");
        domain_ask(&asks, "g1")
            .await
            .expect("effective worktree specialist");
        assert!(
            domain_ask(&asks, "f1").await.is_err(),
            "common origin does not assign this worktree"
        );
        assert!(
            env.storage
                .asks_from(BACKEND, 100)
                .expect("asks")
                .is_empty()
        );
    });
}

const STEER_REFUSED: &str = "thread steer refused: only the owner, chief-of-staff, the specialist that started the thread or its coordinator steers it; ask with `fleet question`";

fn steer(env: &Env, session: &str, thread: &str) -> Result<Value, String> {
    fleet::daemon::routing::steer(
        &env.storage,
        &as_session(session),
        Some(&json!({ "id": thread, "request": "Take the other route" })),
    )
    .map_err(|error| error.message().to_string())
}

fn receipt(env: &Env, sent: &Value) -> (String, Option<String>) {
    let event = sent["event"].as_str().expect("event");
    let links = env.storage.source_links(Some(event), None).expect("links");
    let ask = links[0]["ask"].as_str().expect("ask");
    (
        env.storage.ask(ask).expect("read").expect("recorded").from,
        env.storage
            .source_event(event)
            .expect("read")
            .expect("event")
            .decision,
    )
}

fn typed_texts(env: &Env) -> Vec<String> {
    env.panes
        .prompts
        .borrow()
        .iter()
        .map(|prompt| prompt.text.clone())
        .filter(|text| text.contains("Take the other route"))
        .collect()
}

fn work(env: &Env, thread: &str, session: &str) {
    env.session(session, thread, thread);
    env.storage
        .set_thread_state(
            thread,
            ThreadState::Working,
            &ThreadFields {
                session_id: Some(session.into()),
                error: None,
            },
        )
        .expect("working");
}

fn coordinated() -> Env {
    let (env, _, _) = domain_asks();
    work(&env, "leader", "leader-session");
    env.record("other", "p1");
    work(&env, "other", "other-session");
    env
}

#[test]
fn a_specialist_steers_a_thread_it_started_signed_with_its_name() {
    run(async {
        let env = rig();
        let id = start(&env, "f1", "login").await.expect("start");
        let sent = steer(&env, "f1", &id).expect("the specialist steers");
        assert_eq!(
            receipt(&env, &sent),
            (
                format!("specialist:{BACKEND}"),
                Some(format!("specialist:{BACKEND} steer"))
            )
        );
        let later = steer(&env, "f2", &id).expect("a later session of the same specialist");
        assert_eq!(receipt(&env, &later).0, format!("specialist:{BACKEND}"));
    });
}

#[test]
fn a_coordinator_steers_its_own_worker_signed_with_its_thread() {
    run(async {
        let env = coordinated();
        let sent = steer(&env, "leader-session", "domain-worker").expect("the coordinator steers");
        assert_eq!(
            receipt(&env, &sent),
            (
                "thread:leader".to_string(),
                Some("thread:leader steer".to_string())
            )
        );
    });
}

#[test]
fn a_specialist_does_not_steer_a_thread_it_did_not_start_even_on_its_repos() {
    run(async {
        let env = coordinated();
        assert_eq!(
            steer(&env, "g1", "domain-worker"),
            Err(STEER_REFUSED.into())
        );
        let id = start(&env, "f1", "login").await.expect("start");
        assert_eq!(steer(&env, "g1", &id), Err(STEER_REFUSED.into()));
        let owned = start_owned(&env).await;
        assert_eq!(steer(&env, "f1", &owned), Err(STEER_REFUSED.into()));
    });
}

#[test]
fn a_coordinator_does_not_steer_another_thread() {
    run(async {
        let env = coordinated();
        assert_eq!(
            steer(&env, "other-session", "domain-worker"),
            Err(STEER_REFUSED.into())
        );
    });
}

#[test]
fn a_coordinator_does_not_steer_itself() {
    run(async {
        let env = coordinated();
        assert_eq!(
            steer(&env, "leader-session", "leader"),
            Err(STEER_REFUSED.into())
        );
    });
}

#[test]
fn a_worker_does_not_steer_even_its_own_thread() {
    run(async {
        let env = coordinated();
        assert_eq!(
            steer(&env, "worker-session", "domain-worker"),
            Err(STEER_REFUSED.into())
        );
        assert_eq!(
            steer(&env, "worker-session", "leader"),
            Err(STEER_REFUSED.into())
        );
    });
}

#[test]
fn a_controllers_steer_is_not_recorded_while_the_fleet_is_paused() {
    run(async {
        let env = coordinated();
        let id = start(&env, "f1", "login").await.expect("start");
        env.storage.set_paused(true).expect("pause");
        assert_eq!(steer(&env, "f1", &id), Err("fleet is paused".into()));
        assert_eq!(
            steer(&env, "leader-session", "domain-worker"),
            Err("fleet is paused".into())
        );
        assert!(
            env.storage
                .source_links(None, Some(&id))
                .expect("links")
                .is_empty()
        );
        env.storage.set_paused(false).expect("resume");
        steer(&env, "f1", &id).expect("steers once resumed");
    });
}

#[test]
fn a_specialist_named_owner_signs_its_steer_as_a_specialist_and_waits_for_a_restful_pane() {
    run(async {
        let env = rig();
        env.storage
            .set_specialists([("owner".to_string(), Vec::new())]);
        env.storage
            .begin_session("o1", env.run_id, "claude", None, Some("owner"), None, None)
            .expect("session");
        let id = start(&env, "o1", "login").await.expect("start");
        let pane = env.thread(&id).session_id.expect("its pane");
        let sent = steer(&env, "o1", &id).expect("steer");
        assert_eq!(
            receipt(&env, &sent),
            (
                "specialist:owner".to_string(),
                Some("specialist:owner steer".to_string())
            )
        );
        env.panes
            .set_state(&pane, PaneStatus::Agent(AgentStatus::Working));
        env.panes.set_screen(&pane, "❯");
        env.threads.sweep().await.expect("working");
        assert!(typed_texts(&env).is_empty());
    });
}

#[test]
fn a_controllers_steer_waits_for_a_restful_pane_even_a_working_claude_one() {
    run(async {
        let env = coordinated();
        let id = start(&env, "f1", "login").await.expect("start");
        let pane = env.thread(&id).session_id.expect("its pane");
        steer(&env, "f1", &id).expect("specialist steer");
        steer(&env, "leader-session", "domain-worker").expect("coordinator steer");
        let screen = |state: AgentStatus| {
            for session in [pane.as_str(), "worker-session"] {
                env.panes.set_state(session, PaneStatus::Agent(state));
                env.panes.set_screen(session, "❯");
            }
        };
        screen(AgentStatus::Working);
        env.threads.sweep().await.expect("working");
        assert!(typed_texts(&env).is_empty());
        screen(AgentStatus::Idle);
        env.threads.sweep().await.expect("idle");
        env.threads.sweep().await.expect("dedup");
        let typed = typed_texts(&env);
        assert_eq!(typed.len(), 2, "{typed:?}");
        assert!(
            typed
                .iter()
                .any(|text| text.contains(&format!("from specialist:{BACKEND}:")))
        );
        assert!(typed.iter().any(|text| text.contains("from p1/s:")));
    });
}
