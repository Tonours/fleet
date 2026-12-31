//! What another Fleet asks of this one: `machine-read`, `machine-start`,
//! `machine-settle`, `machine-call` and `machine-view`.

mod common;
#[cfg(target_os = "linux")]
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/machines.rs"]
mod machines;
#[cfg(target_os = "linux")]
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
#[cfg(target_os = "linux")]
use common::temp_dir;
use fleet::config::schema::{HarnessKind, ProjectSpec};
use fleet::daemon::machine::Machine;
use fleet::daemon::panes::PaneStatus;
use fleet::daemon::socket::CallError;
use fleet::runtime::AgentStatus;
#[cfg(target_os = "linux")]
use fleet::storage::db::{NewQuestion, PrState, QuestionFrom, Storage, ThreadPr};
use fleet::storage::db::{SessionOutcome, ThreadFields, ThreadState};
use machines::{machine, web};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use support::{Env, as_session, git, owner, params, setup};

fn ask(env: &Env, dispatch: &str, more: &[(&str, Value)]) -> Value {
    let mut all = vec![
        ("dispatch", json!(dispatch)),
        ("fleet", json!(env.storage.journal_epoch().unwrap())),
        ("discussion", json!(true)),
    ];
    all.extend(more.iter().cloned());
    params(&all)
}

fn threads(env: &Env) -> i64 {
    env.storage.live_threads(None, 100).unwrap().total
}

fn known(env: &Env, here: &Machine, dispatch: &str) -> Value {
    let fleet = env.storage.journal_epoch().unwrap();
    let settled = here.settle(Some(&json!({ "fleet": fleet, "dispatches": [dispatch] })));
    let threads = settled.unwrap()["threads"].take();
    threads.get(dispatch).expect("an answer").clone()
}

/// A question that `thread` asked, handed to the owner or not.
#[cfg(target_os = "linux")]
fn question(db: &Storage, id: &str, thread: &str, escalated: bool) {
    let at = "2026-12-31T00:00:00.000Z";
    db.record_question(&NewQuestion {
        id: id.into(),
        from: QuestionFrom::Thread(thread.into()),
        project: Some("p1".into()),
        chain: thread.into(),
        digest: id.into(),
        session_id: None,
        text: "Which one?".into(),
        options: Vec::new(),
        created_at: at.into(),
    })
    .unwrap();
    if escalated {
        assert!(db.escalate_question(id, "Which one?", None, at).unwrap());
    }
}

/// A proposal of `agent`, handed to the owner or not.
#[cfg(target_os = "linux")]
fn proposal(
    db: &std::path::Path,
    id: &str,
    agent: &str,
    status: &str,
    decided: bool,
    expires: &str,
) {
    let at = decided.then_some("2026-12-31T00:00:00.000Z");
    let added = rusqlite::Connection::open(db).unwrap().execute(
        "INSERT INTO proposals (id, agent, project, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at, decider_at)
         SELECT ?1, ?2, 'p1', ?1, ?1, session_id, 'gh.comment', '{}', 'Say hi', '[]', ?3, '2026-12-31T00:00:00.000Z', ?5 || '-01-01T00:00:00.000Z', ?4 FROM threads LIMIT 1",
        rusqlite::params![id, agent, status, at, expires],
    );
    assert_eq!(added.unwrap(), 1);
}

// it: tells what the machine has left, what runs on it and the repos of the project
#[test]
fn tells_what_the_machine_has_left_what_runs_on_it_and_the_repos_of_the_project() {
    run(async {
        let (project, _) = web();
        let env = setup(vec![project.clone()]);
        let here = machine(&env, vec![project]);
        let started = here.start(Some(&ask(&env, "d1", &[]))).await.unwrap();
        let id = started["started"]["thread"].as_str().unwrap().to_string();
        let target = async |project: &str| {
            let read = here.read(Some(&json!({ "project": project }))).await;
            read.unwrap()["target"].clone()
        };
        let read = target("p1").await;
        assert_eq!(read["memoryAvailableMb"], 8192);
        assert_eq!(read["memoryPressure"], 1.5);
        assert_eq!(read["paused"], false);
        assert_eq!(read["running"], 1);
        assert_eq!(read["projects"], json!({"p1": ["acme/web"]}));
        assert!(read["cpus"].as_u64().unwrap() > 0);
        assert!(read["diskFreeMb"].as_u64().unwrap() > 0);
        assert_eq!(target("p9").await["projects"], json!({}));

        let fields = ThreadFields::default();
        env.storage
            .set_thread_state(&id, ThreadState::Sleeping, &fields)
            .unwrap();
        assert_eq!(target("p1").await["running"], 0, "a sleeping one");
        assert!(here.read(None).await.is_err(), "a project is needed");
    });
}

// it: offers no repo that Claude Code would ask to trust, and offers it once trusted
#[test]
fn offers_no_repo_that_claude_code_would_ask_to_trust_and_offers_it_once_trusted() {
    run(async {
        let (mut project, _) = web();
        let env = setup(vec![project.clone()]);
        let asked = json!({ "project": "p1" });
        let file = Path::new(&env.dir).join(".claude.json");
        let trusted = |repo: &str, yes: bool| {
            let config = json!({ "projects": { repo: { "hasTrustDialogAccepted": yes } } });
            fs::write(&file, config.to_string()).unwrap();
        };
        let repo = fs::canonicalize(&project.repos[0]).unwrap();
        let repo = repo.display().to_string();
        for (kind, on, yes, repos) in [
            (HarnessKind::Claude, "/elsewhere", true, json!([])),
            (HarnessKind::Claude, &repo, false, json!([])),
            (HarnessKind::Codex, &repo, false, json!(["acme/web"])),
            (HarnessKind::Claude, &repo, true, json!(["acme/web"])),
        ] {
            trusted(on, yes);
            project.thread_harness.kind = kind;
            let here = machine(&env, vec![project.clone()]);
            let read = here.read(Some(&asked)).await.unwrap();
            assert_eq!(read["target"]["projects"], json!({ "p1": repos }));
        }
        for unread in [None, Some("{")] {
            let here = machine(&env, vec![project.clone()]);
            match unread {
                Some(text) => fs::write(&file, text).unwrap(),
                None => fs::remove_file(&file).unwrap(),
            }
            let read = here.read(Some(&asked)).await.unwrap();
            assert_eq!(
                read["target"]["projects"],
                json!({ "p1": [] }),
                "{unread:?}"
            );
        }
    });
}

// it: says what the agent of a thread does and since when it waits for a key, while its session is open
#[test]
fn says_what_the_agent_of_a_thread_does_while_its_session_is_open() {
    run(async {
        let (project, _) = web();
        let env = setup(vec![project.clone()]);
        let mut here = machine(&env, vec![project]);
        let started = here.start(Some(&ask(&env, "d1", &[]))).await.unwrap();
        let id = started["started"]["thread"].as_str().unwrap();
        let session = env.storage.thread(id).unwrap().unwrap().session_id.unwrap();
        let fleet = env.storage.journal_epoch().unwrap();
        let asked = json!({ "fleet": fleet, "dispatches": ["d1"] });
        let said = async |here: &Machine| {
            let view = here.view(Some(&asked)).await.unwrap();
            let thread = &view["threads"]["d1"];
            json!([thread["pane"], thread["blocked"]])
        };
        let waits = session.clone();
        here.blocked_since = Rc::new(move |one| (one == waits).then_some(0));
        for (status, expected) in [
            (AgentStatus::Working, json!(["working", null])),
            (AgentStatus::Idle, json!(["idle", null])),
            (
                AgentStatus::Blocked,
                json!(["blocked", "1970-01-01T00:00:00.000Z"]),
            ),
        ] {
            here.pane_state =
                Rc::new(move |_| Box::pin(async move { Ok(PaneStatus::Agent(status)) }));
            assert_eq!(said(&here).await, expected);
        }
        env.end_session(&session, SessionOutcome::Ended);
        assert_eq!(said(&here).await, json!([null, null]));
    });
}

// it: starts one thread for a dispatch asked again, later or at the same time
#[test]
fn starts_one_thread_for_a_dispatch_asked_again_later_or_at_the_same_time() {
    run(async {
        let (project, _) = web();
        let env = setup(vec![project.clone()]);
        let here = machine(&env, vec![project]);
        let code = [
            ("discussion", json!(false)),
            ("repo", json!("acme/web")),
            ("slug", json!("both")),
        ];
        let both = ask(&env, "d1", &code);
        let (first, second) = tokio::join!(here.start(Some(&both)), here.start(Some(&both)));
        let thread_of = |answer: &Value| {
            let said = answer.get("started").or(answer.get("receipt"));
            said.expect("a thread")["thread"].clone()
        };
        let (first, second) = (first.unwrap(), second.unwrap());
        assert_eq!(thread_of(&first), thread_of(&second));
        let started = [&first, &second].map(|answer| answer.get("started").is_some());
        assert!(started.contains(&true), "{first} {second}");
        assert!(started.contains(&false), "{first} {second}");
        assert_eq!(threads(&env), 1);

        let again = here.start(Some(&both)).await.unwrap();
        assert_eq!(again["receipt"]["thread"], thread_of(&first));
        assert_eq!(again["receipt"]["held"], true);
        assert_eq!(again["receipt"]["state"], "working");
        assert_eq!(again["receipt"], known(&env, &here, "d1"));
        assert_eq!(threads(&env), 1);
    });
}

// it: says why there is no thread, and refuses for good a start it was asked about first
#[test]
fn says_why_there_is_no_thread_and_refuses_for_good_a_start_it_was_asked_about_first() {
    run(async {
        let (project, _) = web();
        let env = setup(vec![project.clone()]);
        let here = machine(&env, vec![project]);
        here.start(Some(&ask(&env, "d1", &[("slug", json!("taken"))])))
            .await
            .unwrap();
        for (dispatch, more, why) in [
            (
                "d2",
                vec![("slug", json!("taken"))],
                "already a live thread",
            ),
            ("d3", vec![("project", json!("p9"))], "unknown project p9"),
            (
                "d4",
                vec![("discussion", json!(false)), ("repo", json!("acme/api"))],
                "no repo of project p1 has origin acme/api",
            ),
        ] {
            let answer = here.start(Some(&ask(&env, dispatch, &more))).await.unwrap();
            let refused = answer["refused"].as_str().unwrap();
            assert!(refused.contains(why), "{refused}");
            let again = ask(&env, dispatch, &[("slug", json!("free"))]);
            let again = here.start(Some(&again)).await.unwrap();
            let again = again["refused"].as_str().unwrap();
            assert!(again.contains("already settled"), "{again}");
            assert_eq!(known(&env, &here, dispatch), Value::Null);
        }
        assert_eq!(threads(&env), 1);
        assert_eq!(known(&env, &here, "d5"), Value::Null);
        let late = ask(&env, "d5", &[("slug", json!("late"))]);
        let refused = here.start(Some(&late)).await.unwrap();
        let refused = refused["refused"].as_str().unwrap();
        assert!(refused.contains("already settled"), "{refused}");
        let stranger = json!({ "fleet": "f0", "dispatches": ["d6"] });
        let refused = here.settle(Some(&stranger)).unwrap_err();
        assert!(refused.message().contains("not the Fleet that was read"));
        assert_eq!(threads(&env), 1);
        let branch = ask(&env, "d6", &[("branch", json!("feat/x"))]);
        let error = here.start(Some(&branch)).await.unwrap_err();
        assert_eq!(error.message(), "machine-start does not take branch");
    });
}

// it: gives the receipt of a thread whose start failed
#[test]
fn gives_the_receipt_of_a_thread_whose_start_failed() {
    run(async {
        let (project, ssh) = web();
        let env = setup(vec![project.clone()]);
        let here = machine(&env, vec![project.clone()]);
        fs::remove_file(&ssh).unwrap();
        let clone = project.repos[0].clone();
        git(&clone, &["update-ref", "-d", "refs/remotes/origin/main"]);
        let code = [("discussion", json!(false)), ("repo", json!("acme/web"))];
        let answer = here.start(Some(&ask(&env, "d1", &code))).await.unwrap();
        assert_eq!(answer["receipt"]["state"], "failed", "{answer}");
        assert_eq!(answer["receipt"]["held"], true);
        assert!(answer["receipt"]["error"].is_string(), "{answer}");
        assert_eq!(known(&env, &here, "d1"), answer["receipt"]);
    });
}

// it: reports a storage failure as such, not as a refusal
#[test]
fn reports_a_storage_failure_as_such_not_as_a_refusal() {
    run(async {
        let (project, _) = web();
        let env = setup(vec![project.clone()]);
        let here = machine(&env, vec![project]);
        rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir))
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER broken BEFORE INSERT ON dispatch_receipts
                 BEGIN SELECT RAISE(ABORT, 'broken'); END",
            )
            .unwrap();
        let error = here.start(Some(&ask(&env, "d1", &[]))).await.unwrap_err();
        assert!(matches!(error, CallError::Storage(_)), "{error}");
        assert_eq!(threads(&env), 0);
    });
}

// it: refuses a start that its own project would queue or relay
#[test]
fn refuses_a_start_that_its_own_project_would_queue_or_relay() {
    run(async {
        let (project, _) = web();
        let queued = ProjectSpec {
            queue: Some("one".into()),
            ..project
        };
        let env = setup(vec![queued.clone()]);
        let here = machine(&env, vec![queued]);
        let answer = here.start(Some(&ask(&env, "d1", &[]))).await.unwrap();
        let refused = answer["refused"].as_str().unwrap();
        assert!(refused.contains("has a queue"), "{refused}");
        assert_eq!(threads(&env), 0);
    });
}

// it: lets a thread placed here start no other one, now or in a queue
#[test]
fn lets_a_thread_placed_here_start_no_other_one_now_or_in_a_queue() {
    run(async {
        let (project, _) = web();
        let env = setup(vec![project.clone()]);
        let here = machine(&env, vec![project]);
        let own = params(&[("slug", json!("own"))]);
        let own = env.threads.start(&owner(), Some(&own)).await.unwrap();
        let code = [
            ("discussion", json!(false)),
            ("repo", json!("acme/web")),
            ("slug", json!("placed")),
        ];
        let placed = here.start(Some(&ask(&env, "d1", &code))).await.unwrap();
        let placed = env.thread(placed["started"]["thread"].as_str().unwrap());
        let child = |slug: &str| params(&[("slug", json!(slug))]);
        let queued = params(&[("slug", json!("c")), ("queue", json!("q"))]);

        let pane = as_session(placed.session_id.as_deref().unwrap());
        let why = format!(
            "thread start refused: thread {} was placed here by another machine and starts no thread; do the work in it",
            placed.id
        );
        let told = |alone: &str, coordinates: &str| {
            let prompts = env.panes.prompts.borrow();
            prompts
                .iter()
                .map(|prompt| {
                    (
                        prompt.text.contains(alone),
                        prompt.text.contains(coordinates),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            told("you start no other one", "You coordinate this thread"),
            [(false, true), (true, false)],
            "what each is told to do"
        );
        let now = env.threads.start(&pane, Some(&child("a"))).await;
        assert_eq!(now.unwrap_err().message(), why);
        let later = env.threads.enqueue(&pane, Some(&queued)).await;
        assert_eq!(later.unwrap_err().message(), why);
        assert_eq!(threads(&env), 2);

        let pane = as_session(own.session.as_deref().unwrap());
        env.threads.start(&pane, Some(&child("b"))).await.unwrap();
        assert_eq!(threads(&env), 3);
        env.threads.enqueue(&pane, Some(&queued)).await.unwrap();
    });
}

// it: runs the owner's commands on the thread placed here and on its questions, and on nothing else
#[cfg(target_os = "linux")]
#[test]
fn runs_the_owners_commands_on_the_thread_placed_here_and_on_its_questions_and_on_nothing_else() {
    use fleet::daemon::daemon::start_daemon;
    use machines::{installed, request};
    run(async {
        let (root, herdr) = (temp_dir(), platform::fake_herdr());
        let setup = installed(root.path(), &herdr, "", &web().0.repos[0]);
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db_file = setup.data_dir().join("fleet.sqlite");
        let db = common::database::open_storage(db_file.clone()).unwrap();
        let fleet = db.journal_epoch().unwrap();
        let start = async |dispatch: &str, slug: &str| {
            let asked = params(&[
                ("fleet", json!(fleet)),
                ("dispatch", json!(dispatch)),
                ("repo", json!("acme/web")),
                ("slug", json!(slug)),
            ]);
            let started = request(&socket, "machine-start", asked).await;
            let thread = started["result"]["started"]["thread"].as_str();
            thread.unwrap_or_else(|| panic!("{started}")).to_string()
        };
        let (mine, other) = (start("d1", "mine").await, start("d2", "other").await);
        for (id, from, escalated) in [
            ("q-mine", &mine, true),
            ("q-early", &mine, false),
            ("q-other", &other, true),
        ] {
            question(&db, id, from, escalated);
        }
        for (id, agent, decided) in [
            ("p-mine", mine.as_str(), true),
            ("p-more", &mine, true),
            ("p-early", &mine, false),
            ("p-other", &other, true),
            ("p-local", "publisher", true),
        ] {
            proposal(&db_file, id, agent, "pending", decided, "2099");
        }
        let whole = |method: &str, asked: Value| json!({ "fleet": fleet, "dispatch": "d1", "method": method, "params": asked });
        let call = async |asked: Value| request(&socket, "machine-call", asked).await;
        let steers = || db.recent_source_events(20).unwrap().len();

        let steer = |id: &str| json!({ "id": id, "request": "Go on." });
        let mut stranger = whole("thread-steer", steer(&mine));
        stranger["fleet"] = json!("another");
        let mut unknown = whole("thread-steer", steer(&mine));
        unknown["dispatch"] = json!("d9");
        let mut more = whole("thread-steer", steer(&mine));
        more["machine"] = json!("mini");
        let mut reused = whole("thread-steer", steer("other"));
        reused["dispatch"] = json!("d3");
        rusqlite::Connection::open(setup.data_dir().join("fleet.sqlite"))
            .unwrap()
            .execute(
                "INSERT INTO dispatch_receipts VALUES ('d3', 'other', '2026-12-31')",
                [],
            )
            .unwrap();
        let context = |asked: Value| whole("context", asked);
        let (elsewhere, shape) = (
            "is not of the thread of this start",
            "machine-call reads the context of one thread, one question or one proposal",
        );
        let refused = [
            (stranger, "this is not the Fleet that was read"),
            (unknown, "this start has no thread here"),
            (reused, "this start has no thread here"),
            (more, "machine-call does not take machine"),
            (whole("thread-steer", steer(&other)), elsewhere),
            (whole("thread-steer", steer("mine")), elsewhere),
            (whole("thread-steer", steer("p1/mine")), elsewhere),
            (whole("thread-start", json!({ "id": mine })), "does not run"),
            (whole("machine-call", json!({ "id": mine })), "does not run"),
            (whole("thread-resolve", json!({ "id": other })), elsewhere),
            (whole("thread-cost", json!({})), "id must be a string"),
            (context(json!({})), shape),
            (context(json!({ "project": "p1" })), shape),
            (context(json!({ "thread": mine, "memory": true })), shape),
            (
                context(json!({ "thread": null })),
                "thread must be a string",
            ),
            (
                context(json!({ "thread": [mine] })),
                "thread must be a string",
            ),
            (context(json!({ "thread": other })), elsewhere),
            (context(json!({ "question": "q-other" })), elsewhere),
            (whole("item", json!({ "id": "q-other" })), elsewhere),
            (
                whole("answer-question", json!({ "id": "q-other", "text": "b" })),
                elsewhere,
            ),
            (
                whole("answer-question", json!({ "id": "q-early", "text": "b" })),
                elsewhere,
            ),
        ];
        let decisions = ["p-early", "p-other", "p-local"]
            .into_iter()
            .flat_map(|id| {
                [
                    context(json!({ "proposal": id })),
                    whole("item", json!({ "id": id })),
                    whole("approve", json!({ "id": id })),
                    whole("reject", json!({ "id": id, "reason": "style" })),
                    whole("settle", json!({ "id": id, "outcome": "done" })),
                ]
                .map(|asked| (asked, elsewhere))
            });
        for (asked, why) in refused.into_iter().chain(decisions) {
            let reply = call(asked.clone()).await;
            let said = reply["error"].as_str().unwrap_or_default();
            assert!(
                reply["ok"] == false && said.contains(why),
                "{asked} {reply}"
            );
        }
        assert_eq!(steers(), 0);
        assert_eq!(db.live_threads(None, 9).unwrap().total, 2);
        assert_eq!(db.question("q-other").unwrap().unwrap().answer, None);

        let done = async |method: &str, asked: Value| {
            let reply = call(whole(method, asked)).await;
            assert_eq!(reply["ok"], true, "{method} {reply}");
            reply["result"].clone()
        };
        assert_eq!(done("thread-steer", steer(&mine)).await["queued"], true);
        assert_eq!(steers(), 1);
        done("thread-cost", json!({ "id": mine })).await;
        let seen = done("context", json!({ "thread": mine })).await.to_string();
        assert!(seen.contains(&mine) && !seen.contains(&other), "{seen}");
        done("context", json!({ "question": "q-mine" })).await;
        let item = done("item", json!({ "id": "q-mine" })).await;
        assert_eq!(item["question"]["id"], "q-mine");
        let answer = json!({ "id": "q-mine", "text": "the first" });
        done("answer-question", answer).await;
        let answered = db.question("q-mine").unwrap().unwrap();
        assert_eq!(answered.answer.unwrap().text.as_deref(), Some("the first"));
        let seen = done("context", json!({ "proposal": "p-mine" })).await;
        assert_eq!(seen["proposal"]["id"], "p-mine", "{seen}");
        done("approve", json!({ "id": "p-mine" })).await;
        let decision = |id: &str| db.proposal(id).unwrap().unwrap().decision;
        assert!(decision("p-mine").is_some());
        done("thread-resolve", json!({ "id": mine, "noReport": true })).await;
        done("reject", json!({ "id": "p-more", "reason": "style" })).await;
        assert!(decision("p-more").is_some(), "its thread is over");
        for none in ["p-early", "p-other", "p-local"] {
            assert!(decision(none).is_none(), "{none}");
        }
        let state = |id: &str| db.thread(id).unwrap().unwrap().state;
        assert_eq!(state(&mine), ThreadState::Resolved);
        assert_eq!(state(&other), ThreadState::Working);
        let gone = call(whole("thread-sleep", json!({ "id": mine }))).await;
        assert!(
            gone["error"]
                .as_str()
                .unwrap()
                .contains("only a working thread sleeps")
        );
        daemon.stop().await.unwrap();
    });
}

// it: shows the threads placed here to their owner, settles nothing and names what does not fit
#[cfg(target_os = "linux")]
#[test]
fn shows_the_threads_placed_here_to_their_owner_settles_nothing_and_names_what_does_not_fit() {
    use fleet::daemon::daemon::start_daemon;
    use fleet::daemon::machine_link::MAX_REPLY;
    use machines::{installed, request};
    run(async {
        let (root, herdr) = (temp_dir(), platform::fake_herdr());
        let setup = installed(root.path(), &herdr, "", &web().0.repos[0]);
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let file = setup.data_dir().join("fleet.sqlite");
        let raw = rusqlite::Connection::open(&file).unwrap();
        let db = common::database::open_storage(file.clone()).unwrap();
        let fleet = db.journal_epoch().unwrap();
        let start = async |dispatch: &str, slug: &str| {
            let asked = params(&[
                ("fleet", json!(fleet)),
                ("dispatch", json!(dispatch)),
                ("repo", json!("acme/web")),
                ("slug", json!(slug)),
            ]);
            let started = request(&socket, "machine-start", asked).await;
            let thread = started["result"]["started"]["thread"].as_str();
            thread.unwrap_or_else(|| panic!("{started}")).to_string()
        };
        let mine = start("d1", "mine").await;
        let other = start("d2", "other").await;
        let last = start("d3", "last").await;
        let ask = async |more: Value| {
            let mut asked = json!({ "fleet": fleet, "dispatches": ["d1", "d9"] });
            let more = more.as_object().unwrap().clone();
            asked.as_object_mut().unwrap().extend(more);
            request(&socket, "machine-view", asked).await
        };
        let view = async |more: Value| {
            let reply = ask(more).await;
            assert_eq!(reply["ok"], true, "{reply}");
            reply["result"].clone()
        };

        let quiet = view(json!({})).await;
        let thread = &quiet["threads"]["d1"];
        assert_eq!(thread["id"], mine);
        assert_eq!(thread["state"], "working");
        assert_eq!(thread["open"], true);
        for none in ["note", "pr", "error", "checks", "review", "kept"] {
            assert_eq!(thread[none], Value::Null, "{none}");
        }
        assert_eq!(thread["questions"], json!([]));
        assert_eq!(quiet["threads"].as_object().unwrap().len(), 2);
        assert_eq!(quiet["threads"].get("d9"), Some(&Value::Null));
        assert_eq!(quiet["cut"], json!([]));
        assert_eq!(quiet["proposals"], json!({ "items": [], "total": 0 }));
        assert_eq!(quiet.get("item"), None);
        start("d9", "later").await;

        question(&db, "q-mine", &mine, true);
        question(&db, "q-early", &mine, false);
        question(&db, "q-other", &other, true);
        let note = "n".repeat(64 * 1024);
        db.set_thread_note(&mine, Some((&note, "2026-12-31T00:00:00.000Z")))
            .unwrap();
        let pr = |waiting: &str| ThreadPr {
            number: 7,
            url: "https://github.com/acme/web/pull/7".into(),
            state: PrState::Open,
            waiting: Some(waiting.into()),
        };
        db.set_thread_pr(&mine, Some(&pr("checks failed"))).unwrap();
        raw.execute(
            "INSERT INTO decision_groups VALUES ('g', 'a', 'r', 'd', ?1, NULL, '{\"request\":\"r\",\"title\":\"T\",\"members\":[{\"id\":\"q-mine\",\"seen\":\"s\",\"mode\":\"text\"}]}', 1)",
            [&mine],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO decision_members VALUES ('g', 'q-mine', ?1)",
            [&mine],
        )
        .unwrap();
        let grouped = view(json!({})).await;
        assert_eq!(grouped["threads"]["d1"]["questions"][0]["grouped"], true);
        raw.execute("UPDATE decision_groups SET active = 0", [])
            .unwrap();
        let busy = view(json!({})).await;
        let thread = &busy["threads"]["d1"];
        assert_eq!(thread["note"], note);
        assert_eq!(thread["pr"]["url"], "https://github.com/acme/web/pull/7");
        assert_eq!(thread["checks"], "failed");
        let asked = thread["questions"].as_array().unwrap();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(asked[0]["id"], "q-mine");
        assert_eq!(asked[0]["text"], "Which one?");
        assert_eq!(asked[0].get("grouped"), None);
        let seen = asked[0]["seen"].clone();
        for path in ["dir", "repo"] {
            assert_eq!(thread.get(path), None, "{path}");
        }
        let said = busy.to_string();
        for path in [root.path(), setup.data_dir().as_ref()] {
            assert!(!said.contains(path.to_str().unwrap()), "{path:?}");
        }
        db.set_thread_pr(&mine, Some(&pr("awaiting review")))
            .unwrap();
        let reviewed = view(json!({})).await;
        assert_eq!(reviewed["threads"]["d1"]["review"], "awaiting");

        let route = async |id: &str| {
            let answer = view(json!({ "item": id })).await;
            answer.get("item").expect("an answer").clone()
        };
        let open = json!({ "dispatch": "d1", "status": "open" });
        assert_eq!(route("q-mine").await, open);
        let another = json!({ "dispatch": "d2", "status": "open" });
        assert_eq!(route("q-other").await, another);
        for none in ["q-early", "q-nowhere", "mine"] {
            assert_eq!(route(none).await, Value::Null, "{none}");
        }
        for (seen, taken) in [(json!("older"), false), (seen, true)] {
            let answer = json!({ "id": "q-mine", "text": "the first", "seen": seen });
            let asked = json!({ "fleet": fleet, "dispatch": "d1", "method": "answer-question", "params": answer });
            let answered = request(&socket, "machine-call", asked).await;
            assert_eq!(answered["ok"], taken, "{answered}");
        }
        let over = json!({ "dispatch": "d1", "status": "answered" });
        assert_eq!(route("q-mine").await, over);
        assert_eq!(
            view(json!({})).await["threads"]["d1"]["questions"],
            json!([])
        );

        let (one, both) = (&["p-mine"][..], &["p-lost", "p-mine"][..]);
        let listed = |view: &Value| {
            let items = view["proposals"]["items"].as_array().unwrap();
            let ids = items
                .iter()
                .map(|one| one["id"].as_str().unwrap().to_string());
            ids.collect::<Vec<_>>()
        };
        for (id, agent, status, decided, expires, waiting) in [
            ("p-mine", mine.as_str(), "pending", true, "2099", one),
            ("p-lost", mine.as_str(), "unknown", true, "2099", both),
            ("p-early", mine.as_str(), "pending", false, "2099", both),
            ("p-done", mine.as_str(), "done", true, "2099", both),
            ("p-late", mine.as_str(), "pending", true, "2020", both),
            ("p-local", "publisher", "pending", true, "2099", both),
        ] {
            proposal(&file, id, agent, status, decided, expires);
            assert_eq!(listed(&view(json!({})).await), waiting, "{id}");
        }
        let done = json!({ "id": mine, "noReport": true });
        let done = request(&socket, "thread-resolve", done).await;
        assert_eq!(done["ok"], true, "{done}");
        let ended = view(json!({})).await;
        assert_eq!(ended["threads"]["d1"]["state"], "resolved");
        assert_eq!(ended["threads"]["d1"]["open"], false);
        assert_eq!(ended["threads"]["d1"]["note"], Value::Null);
        let ended = view(json!({ "dispatches": [] })).await;
        assert_eq!(listed(&ended), both);
        let lost = &ended["proposals"]["items"][0];
        for (key, value) in [("dispatch", "d1"), ("status", "unknown"), ("agent", &mine)] {
            assert_eq!(lost[key], value, "{lost}");
        }
        for (id, status) in [("p-mine", "pending"), ("p-done", "done")] {
            let found = json!({ "dispatch": "d1", "status": status });
            assert_eq!(route(id).await, found, "{id}");
        }
        for none in ["p-early", "p-local"] {
            assert_eq!(route(none).await, Value::Null, "{none}");
        }
        let long = "s".repeat(300 * 1024);
        raw.execute("UPDATE proposals SET summary = ?1", [&long])
            .unwrap();
        let cut = view(json!({})).await;
        assert_eq!(listed(&cut), ["p-lost"], "the other does not fit");
        assert_eq!(cut["proposals"]["total"], 2);
        raw.execute("UPDATE proposals SET summary = 'Say hi'", [])
            .unwrap();

        let ids = |count: usize| (0..count).map(|n| format!("x{n}")).collect::<Vec<_>>();
        let whole = view(json!({ "dispatches": ids(16) })).await;
        assert_eq!(whole["threads"].as_object().unwrap().len(), 16);
        for (more, why) in [
            (
                json!({ "dispatches": ids(17) }),
                "dispatches must be 16 ids at most",
            ),
            (
                json!({ "fleet": "another" }),
                "this is not the Fleet that was read",
            ),
            (json!({ "item": null }), "item must be a string"),
            (
                json!({ "threads": [mine] }),
                "machine-view does not take threads",
            ),
        ] {
            let reply = ask(more).await;
            let said = reply["error"].as_str().unwrap_or_default();
            assert!(reply["ok"] == false && said.contains(why), "{reply}");
        }

        question(&db, "q-last", &last, true);
        let long = "\"".repeat(3 << 18);
        for id in ["q-other", "q-last"] {
            let long = rusqlite::params![long, id];
            raw.execute("UPDATE questions SET escalation = ?1 WHERE id = ?2", long)
                .unwrap();
        }
        let full = view(json!({ "dispatches": ["d2", "d2", "d3", "d9"] })).await;
        assert!(full.to_string().len() < MAX_REPLY as usize - 1024);
        assert_eq!(full["threads"]["d2"]["id"], other);
        assert_eq!(full["cut"], json!(["d3"]));
        assert_eq!(full["threads"].get("d3"), None);
        assert_eq!(full["threads"]["d9"]["state"], "working");
        let heavy = "x".repeat(900_000);
        let heavy = view(json!({ "dispatches": ["d2", heavy, "d9"] })).await;
        assert_eq!(heavy["cut"], json!(["d2"]), "the ids count too");
        assert_eq!(heavy["threads"]["d9"]["state"], "working");
        daemon.stop().await.unwrap();
    });
}
