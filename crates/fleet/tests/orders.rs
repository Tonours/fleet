//! Orders: one request, one order, kept through a restart and a prune.

mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::daemon::orders::Orders;
use fleet::daemon::socket::CallError;
use fleet::storage::db::{NewOrder, NewThread, OrderPhase, ThreadFields, ThreadState};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;
use std::rc::Rc;
use support::{Env, params, project_with, reopened, repos, setup};

const RECIPE: &str = r#"{"schema_version":1,"tiers":{"standard":{"evidence":[
    {"name":"plan.ready","from":"repository"},
    {"name":"review.threat","from":"reviewer","when":"threat-trigger"}]}}}"#;

fn spec(repo: &str) -> fleet::config::schema::ProjectSpec {
    project_with(|spec| {
        spec.repos = vec![repo.into()];
        spec.orders = true;
    })
}

fn recipe(env: &Env, text: &str) {
    let dir = Path::new(&env.dir).join("claude/workflow/runtime");
    std::fs::create_dir_all(&dir).expect("recipe folder");
    std::fs::write(dir.join("factory-recipe.json"), text).expect("recipe");
}

fn orders(env: &Env, spec: fleet::config::schema::ProjectSpec) -> Orders {
    Orders::new(
        Rc::clone(&env.storage),
        Rc::clone(&env.threads),
        vec![spec].into(),
        &format!("{}/claude", env.dir),
    )
}

fn db(env: &Env) -> Connection {
    let conn = Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("database");
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .expect("pragma");
    conn
}

fn count(env: &Env, table: &str) -> i64 {
    db(env)
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
}

fn id_of(order: &Value) -> String {
    order["id"].as_str().expect("order id").to_string()
}

async fn start(orders: &Orders) -> Result<Value, CallError> {
    orders.start(Some(&params(&[]))).await
}

fn show(orders: &Orders, id: &str) -> Value {
    orders.show(Some(&json!({ "id": id }))).expect("show")
}

#[test]
fn the_same_request_twice_is_one_order() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let orders = orders(&env, spec(&made.clone));
        let (first, second) = tokio::join!(start(&orders), start(&orders));
        let (first, second) = (first.expect("first"), second.expect("second"));
        assert_eq!(first["id"], second["id"]);
        assert_eq!(first["created"], true);
        assert_eq!(second["created"], false);
        let third = start(&orders).await.expect("third");
        assert_eq!(
            (&third["id"], &third["created"]),
            (&first["id"], &json!(false))
        );
        assert_eq!(env.panes.starts.borrow().len(), 1);
        assert_eq!(
            (count(&env, "factory_orders"), count(&env, "threads")),
            (1, 1)
        );

        let thread = env.thread(first["thread"]["id"].as_str().expect("thread"));
        assert!(thread.plan, "an order asks for a plan");
        assert_eq!(first["phase"], "planning");
        assert_eq!(first["next"]["who"], "agent");
    });
}

#[test]
fn another_task_on_the_same_slug_is_refused_and_leaves_no_order() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let orders = orders(&env, spec(&made.clone));
        start(&orders).await.expect("start");
        let error = orders
            .start(Some(&params(&[("task", json!("Something else."))])))
            .await
            .expect_err("the slug is taken");
        assert!(
            error.message().contains("already a live thread"),
            "{}",
            error.message()
        );
        assert_eq!(count(&env, "factory_orders"), 1);
        assert_eq!(count(&env, "factory_facts"), 2);
    });
}

#[test]
fn an_order_starts_only_on_a_project_that_takes_them_and_a_recipe_fleet_reads() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        let mut off = spec(&made.clone);
        off.orders = false;
        let refused = |result: Result<Value, CallError>, why: &str| {
            let error = result.expect_err(why);
            assert!(error.message().contains(why), "{}", error.message());
        };
        refused(start(&orders(&env, off)).await, "set `orders: true`");
        let mut bare = spec(&made.clone);
        bare.repos.clear();
        refused(start(&orders(&env, bare)).await, "has no repo");
        let mut two = spec(&made.clone);
        two.repos.push("/r/b".into());
        refused(start(&orders(&env, two)).await, "pass --repo");
        let on = orders(&env, spec(&made.clone));
        refused(start(&on).await, "cannot be used");
        recipe(&env, RECIPE);
        refused(
            on.start(Some(&params(&[("repo", json!("/r/b"))]))).await,
            "is not a repo of project p1",
        );
        for (text, why) in [
            ("{", "EOF"),
            (
                r#"{"schema_version":2,"tiers":{}}"#,
                "schema_version is not 1",
            ),
            (r#"{"schema_version":1,"tiers":{}}"#, "no standard tier"),
            (
                r#"{"schema_version":1,"tiers":{"standard":{"evidence":[]}}}"#,
                "no evidence",
            ),
        ] {
            recipe(&env, text);
            refused(start(&on).await, why);
        }
        refused(
            on.start(Some(&params(&[("model", json!("x"))]))).await,
            "order-start takes only",
        );
        assert_eq!(
            (count(&env, "factory_orders"), count(&env, "threads")),
            (0, 0)
        );
    });
}

#[test]
fn an_order_and_its_thread_are_written_together_or_not_at_all() {
    let env = setup(vec![]);
    let thread = |id: &str| NewThread {
        id: id.into(),
        project: "p1".into(),
        slug: id.into(),
        repo: Some("/r/a".into()),
        dir: format!("/d/{id}"),
        task: "t".into(),
        created_by: "owner".into(),
        kind: None,
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    };
    let order = |id: &str| NewOrder {
        id: id.into(),
        request: "same".into(),
        tier: "standard".into(),
        recipe: RECIPE.into(),
        recipe_digest: "d".into(),
    };
    env.storage
        .record_order_thread(&thread("t000000001"), &order("o1"))
        .expect("first");
    // The order's row fails after the thread's row was written.
    env.storage
        .record_order_thread(&thread("t000000002"), &order("o2"))
        .expect_err("one open order per request");
    assert!(env.storage.thread("t000000002").expect("read").is_none());
    assert!(env.storage.order("o2").expect("read").is_none());
    // The last fact fails after the thread's and the order's rows were written.
    db(&env)
        .execute(
            "INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at) VALUES ('o1','o3:2','phase','x','{}','now')",
            [],
        )
        .expect("a fact in the way");
    let mut third = order("o3");
    third.request = "other".into();
    env.storage
        .record_order_thread(&thread("t000000003"), &third)
        .expect_err("the fact's key is taken");
    assert!(env.storage.thread("t000000003").expect("read").is_none());
    assert!(env.storage.order("o3").expect("read").is_none());
    assert_eq!(count(&env, "factory_facts"), 3);
}

#[test]
fn a_thread_that_cannot_start_leaves_an_order_the_owner_can_close_and_ask_again() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let orders = orders(&env, spec(&made.clone));
        env.panes.start_with.set("failed");
        let first = start(&orders).await;
        let id = env.storage.open_orders().expect("open")[0].id.clone();
        if let Err(error) = &first {
            assert!(error.message().contains(&id), "{}", error.message());
        }
        let thread = env.storage.open_orders().expect("open")[0].thread.clone();
        env.storage
            .set_thread_state(
                &thread,
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("x".into()),
                },
            )
            .expect("failed");
        let shown = show(&orders, &id);
        assert_eq!(shown["next"]["who"], "owner");
        assert!(
            shown["next"]["action"]
                .as_str()
                .expect("action")
                .contains("failed")
        );
        assert_eq!(start(&orders).await.expect("again")["id"], json!(id));

        orders
            .abandon(Some(&json!({"id": id, "reason": "no terminal"})))
            .expect("abandon");
        env.storage
            .set_thread_state(
                &thread,
                ThreadState::Resolved,
                &ThreadFields {
                    session_id: None,
                    error: None,
                },
            )
            .expect("resolved");
        env.panes.start_with.set("started");
        let second = orders
            .start(Some(&params(&[])))
            .await
            .expect("a closed order does not hold its request");
        assert_ne!(second["id"], json!(id));
        assert_eq!(second["created"], true);
    });
}

#[test]
fn an_order_names_the_owner_when_its_agent_waits() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let orders = orders(&env, spec(&made.clone));
        env.panes.start_with.set("blocked");
        let started = start(&orders).await.expect("a dialog in the pane");
        assert_eq!(started["outcome"], "blocked");
        assert_eq!(started["next"]["who"], "owner", "{started}");
        let id = id_of(&started);
        let thread = started["thread"]["id"].as_str().expect("thread");
        for (state, who) in [
            (ThreadState::Working, "agent"),
            (ThreadState::Blocked, "owner"),
            (ThreadState::Sleeping, "owner"),
        ] {
            let fields = ThreadFields {
                session_id: None,
                error: None,
            };
            env.storage
                .set_thread_state(thread, state, &fields)
                .expect("state");
            assert_eq!(show(&orders, &id)["next"]["who"], who, "{state}");
        }
        let action = |thread_state| {
            let fields = ThreadFields {
                session_id: None,
                error: None,
            };
            env.storage
                .set_thread_state(thread, thread_state, &fields)
                .expect("state");
            show(&orders, &id)["next"]["action"].to_string()
        };
        db(&env)
            .execute(
                "INSERT INTO questions (id, chain, digest, text, options, status, created_at, from_thread) VALUES ('q7', ?, 'd', 'Go?', '[]', 'open', '2026-01-01', ?)",
                [format!("thread:{thread}").as_str(), thread],
            )
            .expect("question");
        assert!(action(ThreadState::Blocked).contains("--question q7"));
        env.storage.set_paused(true).expect("pause");
        assert!(action(ThreadState::Starting).contains("fleet resume"));
    });
}

#[test]
fn an_order_outlives_a_restart_and_the_prune_of_its_thread() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let id = id_of(
            &start(&orders(&env, spec(&made.clone)))
                .await
                .expect("start"),
        );
        let before = show(&orders(&env, spec(&made.clone)), &id);

        let env = reopened(env, vec![spec(&made.clone)]);
        // A later recipe does not change what an open order owes.
        recipe(&env, r#"{"schema_version":2}"#);
        let orders = orders(&env, spec(&made.clone));
        assert_eq!(show(&orders, &id), before);
        assert_eq!(
            before["missing"],
            json!([
                {"name":"plan.ready","from":"repository","when":null},
                {"name":"review.threat","from":"reviewer","when":"threat-trigger"},
            ])
        );
        assert_eq!(start(&orders).await.expect("same request")["id"], json!(id));

        let thread = before["thread"]["id"].as_str().expect("thread").to_string();
        env.end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        db(&env)
            .execute(
                "UPDATE threads SET state='resolved', resolution='owner', resolved_at='2020-01-01T00:00:00.000Z' WHERE id=?",
                [&thread],
            )
            .expect("resolve");
        let snapshot = env.thread(&thread);
        let branch = snapshot.branch.clone().expect("branch");
        let holds = |branch: &str| {
            let held = env.storage.open_orders_on(branch).expect("orders");
            held.into_iter().map(|order| order.id).collect::<Vec<_>>()
        };
        assert_eq!(holds(&branch).concat(), id);
        env.storage
            .set_thread_branch(&thread, "feat/renamed")
            .expect("rename");
        assert_eq!(holds(&branch).concat(), id, "its PR may be on the first");
        let snapshot = env.thread(&snapshot.id);
        let pruned = env
            .storage
            .prune_threads(
                std::slice::from_ref(&snapshot),
                &[thread.clone()].into(),
                i64::MAX,
                false,
            )
            .expect("prune");
        assert_eq!(pruned.removed, [thread], "{:?}", pruned.retained);
        let after = show(&orders, &id);
        assert_eq!(after["facts"], before["facts"]);
        assert_eq!(after["phase"], "planning");
        assert_eq!(after["thread"]["state"], Value::Null);
        assert_eq!(after["next"]["who"], "owner");
        assert_eq!(holds("feat/renamed"), [id]);
    });
}

#[test]
fn only_one_ready_plan_starts_the_build() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let orders = orders(&env, spec(&made.clone));
        let id = id_of(&start(&orders).await.expect("start"));
        let thread = env.storage.order(&id).expect("read").expect("order").thread;
        let plan = || orders.plan(&env.thread(&thread));
        let file = Path::new(&env.thread(&thread).dir).join("PLAN.md");
        let missing = |orders: &Orders| show(orders, &id)["missing"].to_string();
        for (text, why) in [
            (None, "No such file"),
            (Some("# Plan\n"), "no `- Status:` line"),
            (Some("- Status: DRAFT\n"), "is a DRAFT"),
            (Some("- Status: CHALLENGED\n"), "is CHALLENGED"),
            (Some("- Status: ready\n"), "is not `- Status: READY`"),
            (
                Some("- Status: READY (nearly)\n"),
                "is not `- Status: READY`",
            ),
            (Some("**Status:** READY\n"), "is not `- Status: READY`"),
            (Some("- Status: READY\n- Status: READY\n"), "2 status lines"),
            (Some("- Status: READY\n+ Status: DRAFT\n"), "2 status lines"),
            (
                Some("- Status: READY\n> 1. **STATUS** : draft\n"),
                "2 status lines",
            ),
            (
                Some("- Status: READY\n- Status\u{a0}: DRAFT\n"),
                "2 status lines",
            ),
            (Some("- Status: READY \n"), "is not `- Status: READY`"),
            (Some("    - Status:READY\n"), "is not `- Status: READY`"),
            (
                Some("- Status: READY\n  * status: DRAFT\n"),
                "2 status lines",
            ),
        ] {
            if let Some(text) = text {
                std::fs::write(&file, text).expect("plan");
            }
            let error = plan().expect_err(why);
            assert!(error.message().contains(why), "{}", error.message());
        }
        let elsewhere = Path::new(&env.dir).join("elsewhere.md");
        std::fs::write(&elsewhere, "- Status: READY\n").expect("file");
        std::fs::remove_file(&file).expect("remove");
        std::os::unix::fs::symlink(&elsewhere, &file).expect("link");
        plan().expect_err("a link is not the plan");
        std::fs::remove_file(&file).expect("remove");
        assert_eq!(show(&orders, &id)["phase"], "planning");
        assert!(missing(&orders).contains("plan.ready"));

        let text = "# Plan\n- Status: READY\n";
        std::fs::write(&file, text).expect("plan");
        let gone = plan().expect("go");
        let digest = fleet::json::sha256_hex(text);
        assert_eq!(gone, json!({"order": id, "plan": digest, "answer": "go"}));
        let shown = show(&orders, &id);
        assert_eq!(shown["phase"], "building");
        assert!(!missing(&orders).contains("plan.ready"));
        assert_eq!(
            shown["facts"][2]["body"],
            json!({"digest": digest, "phase": "building", "from": "planning"})
        );
        plan().expect("the same plan again");
        assert_eq!(show(&orders, &id)["facts"].as_array().unwrap().len(), 3);

        let changed = "# Another plan\n- Status: READY\n";
        std::fs::write(&file, changed).expect("plan");
        plan().expect("a changed plan");
        let shown = show(&orders, &id);
        assert_eq!(shown["phase"], "building");
        assert_eq!(
            shown["facts"][3]["body"],
            json!({"digest": fleet::json::sha256_hex(changed)})
        );
        orders
            .abandon(Some(&json!({"id": id, "reason": "enough"})))
            .expect("abandon");
        let error = plan().expect_err("closed");
        assert!(error.message().contains("carries no open order"));
        // Its thread goes on with the plan it handed over.
        let thread = shown["thread"]["id"].as_str().expect("thread");
        assert!(env.storage.plan_answered(thread).expect("gate"));
    });
}

#[test]
fn a_step_applies_once_and_the_record_of_steps_never_changes() {
    run(async {
        let made = repos();
        let env = setup(vec![spec(&made.clone)]);
        recipe(&env, RECIPE);
        let orders = orders(&env, spec(&made.clone));
        let id = id_of(&start(&orders).await.expect("start"));
        let read = env.storage.order(&id).expect("read").expect("order");
        let step = |phase| env.storage.move_order(&read, phase, "daemon", "test");
        assert!(step(OrderPhase::Building).expect("first"));
        assert!(!step(OrderPhase::Building).expect("a stale step"));
        assert_eq!(env.storage.order_facts(&id).expect("facts").len(), 3);

        let gone = orders
            .abandon(Some(&json!({"id": id, "reason": "wrong plan"})))
            .expect("abandon");
        assert_eq!(
            (&gone["phase"], &gone["next"]["who"]),
            (&json!("abandoned"), &json!("nobody"))
        );
        let error = orders
            .abandon(Some(&json!({"id": id, "reason": "again"})))
            .expect_err("closed");
        assert!(
            error.message().contains("already abandoned"),
            "{}",
            error.message()
        );
        let shown = show(&orders, &id);
        assert_eq!(shown["facts"][3]["body"]["reason"], "wrong plan");
        assert_eq!(orders.show(None).expect("open"), json!({"orders": []}));
        assert!(orders.show(Some(&json!({"id": "o-none"}))).is_err());
        for sql in [
            "UPDATE factory_facts SET body = '{}'",
            "DELETE FROM factory_facts",
            "DELETE FROM factory_orders",
        ] {
            assert!(db(&env).execute(sql, []).is_err(), "{sql}");
        }
    });
}
