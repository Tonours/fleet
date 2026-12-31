//! What another Fleet asks of this one: `machine-read`, `machine-start` and
//! `machine-settle`.

mod common;
#[path = "common/machines.rs"]
mod machines;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::ProjectSpec;
use fleet::daemon::machine::Machine;
use fleet::daemon::socket::CallError;
use fleet::storage::db::{ThreadFields, ThreadState};
use machines::{machine, web};
use serde_json::{Value, json};
use std::fs;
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
