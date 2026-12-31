//! Port of `test/asks.test.ts`. The group driven through the `fleet` CLI runs
//! the real `fleet` binary through the daemon's wrapper.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;

use common::database::open_storage;
use common::support::{Setup, run};
use common::{
    FleetFixture, agent_file_default, files, project_file_default, temp_dir, write_fleet,
};
use fixtures::raw_rows;
use fleet::config::schema::{
    AgentSpec, FleetSpec, HarnessKind, HarnessProfile, ProjectSpec, Rules,
};
use fleet::daemon::asks::{Asks, AsksOptions, ask_hash, create_asks};
use fleet::daemon::board::board_item;
use fleet::daemon::daemon::{
    Daemon, DaemonOneShotResult, DaemonOptions, OneShotRequest, start_daemon,
};
use fleet::harness::run::AbortSignal;
use fleet::harness::run::OneShotOutcome;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, QuestionFrom, QuestionOption, ReviewRecord, ReviewState,
    Storage, ThreadFields, ThreadState,
};
use fleet::time::{now_ms, parse_ms};
use platform::{install_fake_harness, node_path};
use regex::Regex;
use serde_json::{Value, json};
use sessions::{Files, Ran, argv, owner, session, session_in};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn agent(name: &str, can_ask: &[&str], project: Option<&str>) -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: name.into(),
        role: "r".into(),
        harness: claude(),
        project: project.map(str::to_string),
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: can_ask.iter().map(|name| (*name).to_string()).collect(),
        allow: Vec::new(),
    }
}

fn claude() -> HarnessProfile {
    HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: None,
        context_limit: None,
    }
}

fn project(slug: &str) -> ProjectSpec {
    ProjectSpec {
        slug: slug.into(),
        goal: format!("goal of {slug}"),
        dir: format!("/w/{slug}"),
        repos: vec![format!("/w/{slug}/repo")],
        instructions: String::new(),
        thread_harness: claude(),
        follow_up_profile: None,
        relay: None,
        rules: Rules::default(),
        can_ask: Vec::new(),
        linear: None,
        setup: None,
        worktree: Default::default(),
        queue: None,
        orders: false,
    }
}

fn spec() -> FleetSpec {
    FleetSpec {
        timezone: "Europe/Paris".into(),
        agents: vec![
            agent("alpha", &["beta", "gamma"], Some("p1")),
            agent("beta", &["alpha", "gamma"], Some("p1")),
            AgentSpec {
                harness_profile: None,
                pane_profile: None,
                specialist: Some(fleet::config::schema::Specialist {
                    repos: vec!["acme/server".into()],
                    routing: "Server work".into(),
                    exchange: false,
                }),
                ..agent("gamma", &["delta"], None)
            },
            agent("delta", &[], Some("p2")),
        ],
        projects: vec![
            ProjectSpec {
                can_ask: vec!["alpha".into(), "gamma".into()],
                ..project("p1")
            },
            project("p2"),
        ]
        .into(),
    }
}

struct Unit {
    asks: Rc<Asks>,
    storage: Rc<Storage>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

impl Unit {
    fn set_stack(&self, id: &str, stack: &[&str]) {
        let raw = rusqlite::Connection::open(&self.path).expect("open");
        raw.execute(
            "UPDATE sessions SET stack = ? WHERE id = ?",
            rusqlite::params![json!(stack).to_string(), id],
        )
        .expect("update");
    }

    async fn ask(&self, from: &str, to: &str, request: &str) -> Result<Value, String> {
        self.asks
            .ask(
                from,
                Some(&json!({"to": to, "request": request})),
                &AbortSignal::default(),
            )
            .await
            .map_err(|error| error.message().to_string())
    }

    async fn ask_ok(&self, from: &str, to: &str, request: &str) -> Value {
        self.ask(from, to, request).await.expect("ask")
    }
}

fn unit(deadline_ms: Option<i64>, wait_ms: Option<i64>) -> Unit {
    unit_at(deadline_ms, wait_ms, None)
}

/// Its asks expire after 50 ms on a clock that only the test moves.
fn expiring_unit() -> (Unit, Rc<Cell<i64>>) {
    let clock = Rc::new(Cell::new(now_ms()));
    let read = Rc::clone(&clock);
    let unit = unit_at(Some(50), None, Some(Rc::new(move || read.get())));
    (unit, clock)
}

fn unit_at(
    deadline_ms: Option<i64>,
    wait_ms: Option<i64>,
    now: Option<Rc<dyn Fn() -> i64>>,
) -> Unit {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    for name in ["alpha", "beta", "gamma", "delta"] {
        storage
            .begin_session(name, run.id, "claude", None, Some(name), None, None)
            .expect("session");
    }
    storage
        .begin_session("none", run.id, "claude", None, None, None, None)
        .expect("session");
    let mut options = AsksOptions::new(Rc::clone(&storage), spec());
    options.deadline_ms = deadline_ms;
    options.wait_ms = wait_ms;
    options.now = now;
    Unit {
        asks: create_asks(options),
        storage,
        path,
        _dir: dir,
    }
}

fn question(unit: &Unit, session: &str, params: Value) -> Result<Value, String> {
    unit.asks
        .question(session, Some(&params))
        .map_err(|error| error.message().to_string())
}

fn answer_question(unit: &Unit, params: Value) -> Result<Value, String> {
    unit.asks
        .answer_question(Some(&params))
        .map(|record| serde_json::to_value(record).expect("json"))
        .map_err(|error| error.message().to_string())
}

fn answer(unit: &Unit, session: &str, params: Value) -> Result<Value, String> {
    unit.asks
        .answer(session, Some(&params))
        .map_err(|error| error.message().to_string())
}

fn ask_result(unit: &Unit, id: &str) -> Result<Value, String> {
    unit.asks
        .ask_result(Some(&json!({"id": id})))
        .map(|record| serde_json::to_value(record).expect("json"))
        .map_err(|error| error.message().to_string())
}

fn context(unit: &Unit, caller: &Caller, params: Value) -> Result<Value, String> {
    unit.asks
        .context(caller, Some(&params))
        .map_err(|error| error.message().to_string())
}

fn id_of(value: &Value) -> String {
    value["id"].as_str().expect("id").to_string()
}

fn subset(actual: &Value, expected: Value) {
    match (&expected, actual) {
        (Value::Object(want), Value::Object(have)) => {
            for (key, value) in want {
                subset(have.get(key).unwrap_or(&Value::Null), value.clone());
            }
        }
        (Value::Array(want), Value::Array(have)) => {
            assert_eq!(want.len(), have.len(), "{actual} vs {expected}");
            for (have, want) in have.iter().zip(want) {
                subset(have, want.clone());
            }
        }
        _ => assert_eq!(actual, &expected),
    }
}

async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

// it: checks in order: paused, size, unknown agent, canAsk, cycle, stack
#[test]
fn checks_in_order_paused_size_unknown_agent_can_ask_cycle_stack() {
    run(async {
        let unit = unit(None, None);
        let size = "ask request must be 1 to 131072 bytes";
        unit.storage.set_paused(true).expect("pause");
        assert_eq!(
            unit.ask("alpha", "nobody", "").await,
            Err("fleet is paused".into())
        );
        unit.storage.set_paused(false).expect("resume");
        assert_eq!(unit.ask("alpha", "nobody", "").await, Err(size.into()));
        assert_eq!(
            unit.ask("alpha", "nobody", &"x".repeat(131073)).await,
            Err(size.into())
        );
        assert_eq!(
            unit.ask("alpha", "nobody", "hi").await,
            Err("unknown agent nobody".into())
        );
        assert_eq!(
            unit.ask("alpha", "delta", "hi").await,
            Err("alpha may not ask delta".into())
        );
        unit.set_stack("beta", &["alpha", "beta"]);
        assert_eq!(
            unit.ask("beta", "alpha", "hi").await,
            Err("ask cycle: alpha is already in the stack alpha > beta".into())
        );
        subset(
            &unit.ask_ok("beta", "gamma", "hi").await,
            json!({"stack": ["alpha", "beta", "gamma"], "created": true}),
        );
        unit.set_stack("gamma", &["alpha", "beta", "gamma"]);
        assert_eq!(
            unit.ask("gamma", "delta", "hi").await,
            Err("ask stack would exceed 3".into())
        );
        assert_eq!(
            unit.ask("none", "beta", "hi").await,
            Err("session none runs no fleet agent".into())
        );
        let signal = AbortSignal::default();
        let bad_to = unit
            .asks
            .ask("alpha", Some(&json!({"to": 1, "request": "x"})), &signal)
            .await;
        assert_eq!(bad_to.unwrap_err().message(), "to must be a string");
        let bad_params = unit.asks.ask("alpha", Some(&json!("nope")), &signal).await;
        assert_eq!(
            bad_params.unwrap_err().message(),
            "params must be an object"
        );
    });
}

// it: names the ask after its caller, chain, callee and request, and dedupes it
#[test]
fn names_the_ask_after_its_caller_chain_callee_and_request_and_dedupes_it() {
    run(async {
        let unit = unit(None, None);
        let first = unit.ask_ok("alpha", "beta", "6 x 7?").await;
        assert_eq!(
            first["id"],
            json!(format!("ask:alpha:alpha:{}", ask_hash("beta", "6 x 7?")))
        );
        subset(
            &first,
            json!({
                "from": "alpha",
                "to": "beta",
                "chain": "alpha",
                "stack": ["alpha", "beta"],
                "request": "6 x 7?",
                "status": "open",
                "answer": null,
                "answeredAt": null,
                "created": true,
            }),
        );
        let created = parse_ms(first["createdAt"].as_str().expect("createdAt")).expect("ms");
        let deadline = parse_ms(first["deadlineAt"].as_str().expect("deadlineAt")).expect("ms");
        assert_eq!(deadline - created, 30 * 60 * 1000);
        let mut again = first.clone();
        again["created"] = json!(false);
        assert_eq!(unit.ask_ok("alpha", "beta", "6 x 7?").await, again);
        let other = unit.ask_ok("alpha", "gamma", "6 x 7?").await;
        assert_ne!(other["id"], first["id"]);
    });
}

// it: records the first answer from the callee only, and a late answer on an expired ask
#[test]
fn records_the_first_answer_from_the_callee_only_and_a_late_answer_on_an_expired_ask() {
    run(async {
        let (unit, clock) = expiring_unit();
        let id = id_of(&unit.ask_ok("alpha", "beta", "q").await);
        assert_eq!(
            answer(&unit, "gamma", json!({"id": id, "answer": "a"})),
            Err(format!("only beta may answer {id}"))
        );
        assert_eq!(
            answer(&unit, "beta", json!({"id": "ask:x", "answer": "a"})),
            Err("unknown ask ask:x".into())
        );
        let size = "answer must be 1 to 131072 bytes";
        assert_eq!(
            answer(&unit, "beta", json!({"id": id, "answer": ""})),
            Err(size.into())
        );
        assert_eq!(
            answer(
                &unit,
                "beta",
                json!({"id": id, "answer": "y".repeat(131073)})
            ),
            Err(size.into())
        );
        clock.update(|now| now + 80);
        assert_eq!(
            ask_result(&unit, &id).expect("result")["status"],
            json!("expired")
        );
        let late = answer(&unit, "beta", json!({"id": id, "answer": "late"})).expect("late");
        assert_eq!(late["recorded"], json!(true));
        assert_eq!(late["ask"]["status"], json!("expired"));
        assert_eq!(late["ask"]["answer"], json!("late"));
        assert!(late["ask"]["answeredAt"].is_string());
        let again = answer(&unit, "beta", json!({"id": id, "answer": "again"})).expect("again");
        assert_eq!(again["recorded"], json!(false));
        assert_eq!(again["ask"]["answer"], json!("late"));
        assert_eq!(
            ask_result(&unit, "missing"),
            Err("unknown ask missing".into())
        );
    });
}

// it: applies expiry before every reader
#[test]
fn applies_expiry_before_every_reader() {
    run(async {
        let (unit, clock) = expiring_unit();
        let via_ask = id_of(&unit.ask_ok("alpha", "beta", "r").await);
        let via_result = id_of(&unit.ask_ok("alpha", "gamma", "r").await);
        clock.update(|now| now + 80);
        let again = unit.ask_ok("alpha", "beta", "r").await;
        subset(
            &again,
            json!({"id": format!("{via_ask}:2"), "status": "open", "created": true}),
        );
        assert_eq!(
            ask_result(&unit, &via_ask).expect("result")["status"],
            json!("expired")
        );
        assert_eq!(
            ask_result(&unit, &via_result).expect("result")["status"],
            json!("expired")
        );
        let (fresh, clock) = expiring_unit();
        let late = id_of(&fresh.ask_ok("alpha", "beta", "r").await);
        let listed = id_of(&fresh.ask_ok("alpha", "gamma", "r").await);
        clock.update(|now| now + 80);
        let reply = answer(&fresh, "beta", json!({"id": late, "answer": "a"})).expect("answer");
        assert_eq!(reply["ask"]["status"], json!("expired"));
        let listing = context(&fresh, &Caller::Owner, json!({})).expect("context");
        assert_eq!(listing["asks"], json!([]));
        let stored = fresh.storage.ask(&listed).expect("ask").expect("row");
        assert_eq!(stored.status.to_string(), "expired");
    });
}

// it: carries the native reviews in the context, null when no review agent is set
#[test]
fn carries_the_native_reviews_in_the_context_null_when_no_review_agent_is_set() {
    run(async {
        let unit = unit(None, None);
        let plain = create_asks(AsksOptions::new(Rc::clone(&unit.storage), spec()));
        let value = plain
            .context(&Caller::Owner, Some(&json!({})))
            .expect("context");
        assert_eq!(value["prReviews"], Value::Null);
        let rows = vec![ReviewRecord {
            id: "o/r#1@x".into(),
            repo: "o/r".into(),
            number: 1,
            head: "x".into(),
            url: "u".into(),
            title: "t".into(),
            author: None,
            state: ReviewState::Waiting,
            note: None,
            attempts: 0,
            session_id: None,
            report: None,
            verdict: None,
            seen_at: "2026-01-01T00:00:00.000Z".into(),
            started_at: None,
            ended_at: None,
        }];
        let mut options = AsksOptions::new(Rc::clone(&unit.storage), spec());
        let shared = rows.clone();
        options.pr_reviews = Some(Rc::new(move || Some(shared.clone())));
        let set = create_asks(options);
        let value = set
            .context(&Caller::Owner, Some(&json!({})))
            .expect("context");
        assert_eq!(
            value["prReviews"],
            serde_json::to_value(&rows).expect("json")
        );
    });
}

// it: carries the routines in the context only when a routines folder is read
#[test]
fn carries_the_routines_in_the_context_only_when_a_routines_folder_is_read() {
    run(async {
        let unit = unit(None, None);
        let plain = create_asks(AsksOptions::new(Rc::clone(&unit.storage), spec()));
        let value = plain
            .context(&Caller::Owner, Some(&json!({})))
            .expect("context");
        assert!(value.get("routines").is_none());
        let mut options = AsksOptions::new(Rc::clone(&unit.storage), spec());
        options.routines = Some(Rc::new(|| {
            Some(fleet::sources::routines::Routines::Reading {
                dir: "/r".into(),
                rows: Vec::new(),
                more: 0,
            })
        }));
        let set = create_asks(options);
        let value = set
            .context(&Caller::Owner, Some(&json!({})))
            .expect("context");
        assert_eq!(
            value["routines"],
            json!({ "dir": "/r", "rows": [], "more": 0 })
        );
    });
}

// it: lists open local and Slack review follow-ups in context, across restart, by project and in
// the compact index
#[test]
fn context_lists_open_review_followups_across_restart_and_in_index() {
    run(async {
        let dir = temp_dir();
        let db = dir.path().join("fleet.sqlite");
        let head = "a".repeat(40);
        {
            let storage = open_storage(&db).expect("open");
            for (id, project, slug) in [
                ("th-local", "p1", "r-7-council"),
                ("th-slack", "p2", "r-8-council"),
                ("th-closed", "p1", "r-9-council"),
            ] {
                storage
                    .record_thread(&NewThread {
                        id: id.into(),
                        project: project.into(),
                        slug: slug.into(),
                        repo: None,
                        dir: format!("/w/{project}/threads/{id}"),
                        task: "review".into(),
                        created_by: "owner".into(),
                        kind: Some(fleet::storage::db::ThreadKind::Discussion),
                        parent: None,
                        model: None,
                        effort: None,
                        harness: None,
                        profile: None,
                        done_when: None,
                    })
                    .expect("record thread");
            }
            let make = |thread: &str, channel: &str, root: &str, number: i64| {
                fleet::storage::db::SlackReview {
                    thread: thread.into(),
                    channel: channel.into(),
                    root_ts: root.into(),
                    request_ts: root.into(),
                    repo: "o/r".into(),
                    number,
                    head: head.clone(),
                    reviewer: "me".into(),
                    own: false,
                    baseline_review: 0,
                    executor: fleet::storage::db::SlackReviewExecutor::Thread,
                    receipt: None,
                    created_at: "2026-12-31T10:00:00.000Z".into(),
                    verify_started_at: None,
                    result: None,
                    reaction: "done".into(),
                    reacted_at: Some("2026-12-31T10:05:00.000Z".into()),
                }
            };
            let local = make("th-local", "", "local-1", 7);
            let slack = make("th-slack", "C9", "5.0", 8);
            let closed = make("th-closed", "", "local-2", 9);
            storage
                .open_review_followup(&local, 1_767_175_200_000, 1_767_175_500_000)
                .unwrap();
            let mut saved = storage.open_review_followups().unwrap().remove(0);
            saved.runs = 2;
            storage.save_review_followup(&saved).unwrap();
            storage
                .open_review_followup(&slack, 1_767_175_600_000, 1_767_175_900_000)
                .unwrap();
            storage
                .open_review_followup(&closed, 1_767_175_600_000, 1_767_175_900_000)
                .unwrap();
            storage
                .close_review_followup("", "local-2", "o/r", 9, "merged or closed")
                .unwrap();
            storage.close().unwrap();
        }

        // Reopen storage to prove persistence across daemon restart.
        let storage = Rc::new(open_storage(&db).expect("reopen"));
        let asks = create_asks(AsksOptions::new(Rc::clone(&storage), spec()));
        let full = asks
            .context(&Caller::Owner, Some(&json!({})))
            .expect("full context");
        assert_eq!(
            full["reviewFollowups"],
            json!([
                {
                    "repo": "o/r",
                    "number": 7,
                    "url": "https://github.com/o/r/pull/7",
                    "thread": "th-local",
                    "project": "p1",
                    "source": "local",
                    "channel": null,
                    "rootTs": null,
                    "head": head,
                    "verifiedHead": head,
                    "verifiedAt": fleet::time::iso_string(1_767_175_200_000),
                    "lastEventAt": fleet::time::iso_string(1_767_175_500_000),
                    "runs": 2,
                },
                {
                    "repo": "o/r",
                    "number": 8,
                    "url": "https://github.com/o/r/pull/8",
                    "thread": "th-slack",
                    "project": "p2",
                    "source": "slack",
                    "channel": "C9",
                    "rootTs": "5.0",
                    "head": head,
                    "verifiedHead": head,
                    "verifiedAt": fleet::time::iso_string(1_767_175_600_000),
                    "lastEventAt": fleet::time::iso_string(1_767_175_900_000),
                    "runs": 0,
                }
            ])
        );

        let p1 = asks
            .context(&Caller::Owner, Some(&json!({ "project": "p1" })))
            .expect("project context");
        assert_eq!(p1["reviewFollowups"].as_array().unwrap().len(), 1);
        assert_eq!(p1["reviewFollowups"][0]["number"], 7);

        let indexed = fleet::daemon::coordination_context::index(&full).expect("context index");
        assert_eq!(indexed["reviewFollowups"], full["reviewFollowups"]);
    });
}

fn open_ask(
    unit: &Unit,
    to: &str,
    request: &str,
    wait: bool,
) -> tokio::task::JoinHandle<Result<Value, String>> {
    let asks = Rc::clone(&unit.asks);
    let (to, request) = (to.to_string(), request.to_string());
    tokio::task::spawn_local(async move {
        asks.ask(
            "alpha",
            Some(&json!({"to": to, "request": request, "wait": wait})),
            &AbortSignal::default(),
        )
        .await
        .map_err(|error| error.message().to_string())
    })
}

// it: wakes a waiter on the answer, on its own bound, on expiry and on release
#[test]
fn wakes_a_waiter_on_the_answer_on_its_own_bound_on_expiry_and_on_release() {
    run(async {
        let unit = unit(None, Some(2000));
        let answered = open_ask(&unit, "beta", "w", true);
        tokio::task::yield_now().await;
        let id = id_of(&unit.ask_ok("alpha", "beta", "w").await);
        answer(&unit, "beta", json!({"id": id, "answer": "42"})).expect("answer");
        let value = answered.await.expect("join").expect("ask");
        subset(&value, json!({"status": "answered", "answer": "42"}));

        let bounded = self::unit(None, Some(100));
        let started = Instant::now();
        let open = open_ask(&bounded, "beta", "w", true)
            .await
            .expect("join")
            .expect("ask");
        assert_eq!(open["status"], json!("open"));
        assert!(started.elapsed() < Duration::from_millis(1500));

        let expiring = self::unit(Some(100), Some(5000));
        let expired = open_ask(&expiring, "beta", "w", true)
            .await
            .expect("join")
            .expect("ask");
        assert_eq!(expired["status"], json!("expired"));

        let held = self::unit(None, Some(5000));
        let pending = open_ask(&held, "beta", "w", true);
        tokio::task::yield_now().await;
        held.asks.release();
        let released = pending.await.expect("join").expect("ask");
        subset(&released, json!({"status": "open", "created": true}));
    });
}

// it: releases a waiter and its timer at once when its client goes away
#[test]
fn releases_a_waiter_and_its_timer_at_once_when_its_client_goes_away() {
    run(async {
        let unit = unit(None, Some(60_000));
        let signal = Rc::new(AbortSignal::default());
        let asks = Rc::clone(&unit.asks);
        let waiting = Rc::clone(&signal);
        let pending = tokio::task::spawn_local(async move {
            asks.ask(
                "alpha",
                Some(&json!({"to": "beta", "request": "w", "wait": true})),
                &waiting,
            )
            .await
        });
        tokio::task::yield_now().await;
        let started = Instant::now();
        signal.abort();
        let value = pending.await.expect("join").expect("ask");
        assert_eq!(value["status"], json!("open"));
        assert!(started.elapsed() < Duration::from_millis(1000));
    });
}

// it: returns at once when its client is already gone
#[test]
fn returns_at_once_when_its_client_is_already_gone() {
    run(async {
        let unit = unit(None, Some(60_000));
        let signal = AbortSignal::default();
        signal.abort();
        let started = Instant::now();
        let value = unit
            .asks
            .ask(
                "alpha",
                Some(&json!({"to": "beta", "request": "w", "wait": true})),
                &signal,
            )
            .await
            .expect("ask");
        assert_eq!(value["status"], json!("open"));
        assert!(started.elapsed() < Duration::from_millis(1000));
    });
}

#[test]
fn asks_the_same_request_again_once_the_last_ask_passed_its_deadline() {
    run(async {
        let (unit, clock) = expiring_unit();
        let first = id_of(&unit.ask_ok("alpha", "beta", "r").await);
        answer(&unit, "beta", json!({"id": first, "answer": "old"})).expect("answer");
        subset(
            &unit.ask_ok("alpha", "beta", "r").await,
            json!({"id": first, "status": "answered", "answer": "old", "created": false}),
        );
        clock.update(|now| now + 80);
        let second = unit.ask_ok("alpha", "beta", "r").await;
        subset(
            &second,
            json!({"id": format!("{first}:2"), "status": "open", "answer": null, "created": true}),
        );
        subset(
            &unit.ask_ok("alpha", "beta", "r").await,
            json!({"id": format!("{first}:2"), "created": false}),
        );
        clock.update(|now| now + 80);
        subset(
            &unit.ask_ok("alpha", "beta", "r").await,
            json!({"id": format!("{first}:3"), "status": "open", "created": true}),
        );
        assert_eq!(
            ask_result(&unit, &first).expect("first")["answer"],
            json!("old")
        );
        let raw = rusqlite::Connection::open(&unit.path).expect("open");
        raw.execute("DELETE FROM asks WHERE id = ?", [&first])
            .expect("prune the first");
        clock.update(|now| now + 80);
        subset(
            &unit.ask_ok("alpha", "beta", "r").await,
            json!({"id": format!("{first}:4"), "status": "open", "created": true}),
        );
    });
}

// it: returns an already answered ask at once with --wait
#[test]
fn returns_an_already_answered_ask_at_once_with_wait() {
    run(async {
        let unit = unit(None, Some(60_000));
        let id = id_of(&unit.ask_ok("alpha", "beta", "w").await);
        answer(&unit, "beta", json!({"id": id, "answer": "done"})).expect("answer");
        let value = open_ask(&unit, "beta", "w", true)
            .await
            .expect("join")
            .expect("ask");
        subset(&value, json!({"status": "answered", "created": false}));
    });
}

// it: hands an answered ask to a one-shot's replay, and asks again from a pane or a Slack thread
#[test]
fn hands_an_answered_ask_to_a_one_shots_replay_and_asks_again_from_a_conversation() {
    run(async {
        let unit = unit(None, Some(60_000));
        let pane = PaneFields {
            agent_name: "alpha".into(),
            cwd: "/w".into(),
            thread: None,
        };
        let begin = |id: &str, fields: Option<&PaneFields>, chain: Option<&str>| {
            unit.storage
                .begin_session(id, 1, "claude", fields, Some("alpha"), chain, None)
                .expect("session");
        };
        begin("tick-1", None, Some("tick:t"));
        let first = id_of(&unit.ask_ok("tick-1", "beta", "r").await);
        answer(&unit, "beta", json!({"id": first, "answer": "40"})).expect("answer");
        begin("tick-2", None, Some("tick:t"));
        subset(
            &unit.ask_ok("tick-2", "beta", "r").await,
            json!({"id": first, "status": "answered", "answer": "40", "created": false}),
        );
        for (opener, repeater) in [("pane", "pane"), ("slack-1", "slack-2")] {
            let (fields, chain) = if opener == "pane" {
                (Some(&pane), None)
            } else {
                (None, Some("slack:D1:1.0"))
            };
            begin(opener, fields, chain);
            let asked = id_of(&unit.ask_ok(opener, "beta", "r").await);
            answer(&unit, "beta", json!({"id": asked, "answer": "41"})).expect("answer");
            if repeater != opener {
                begin(repeater, fields, chain);
            }
            subset(
                &unit.ask_ok(repeater, "beta", "r").await,
                json!({"id": format!("{asked}:2"), "status": "open", "answer": null, "created": true}),
            );
            subset(
                &unit.ask_ok(repeater, "beta", "r").await,
                json!({"id": format!("{asked}:2"), "status": "open", "created": false}),
            );
            assert_eq!(
                ask_result(&unit, &asked).expect("first")["answer"],
                json!("41")
            );
        }
        // An agent asked from the Slack thread answers that ask: its replay
        // reads the answer it already got.
        for callee in ["callee-1", "callee-2"] {
            begin(callee, None, Some("slack:D1:1.0"));
            unit.storage
                .set_session_ask(callee, "ask:x:slack:D1:1.0:h")
                .expect("ask");
        }
        let nested = id_of(&unit.ask_ok("callee-1", "beta", "n").await);
        answer(&unit, "beta", json!({"id": nested, "answer": "42"})).expect("answer");
        subset(
            &unit.ask_ok("callee-2", "beta", "n").await,
            json!({"id": nested, "status": "answered", "answer": "42", "created": false}),
        );
        assert_eq!(
            ask_result(&unit, &first).expect("first")["answer"],
            json!("40")
        );
    });
}

fn options(count: usize) -> Value {
    Value::Array(
        (0..count)
            .map(|index| json!({"key": format!("k{index}"), "label": "L"}))
            .collect(),
    )
}

// it: validates questions, dedupes them regardless of option order and stores only the given answer fields
#[test]
fn validates_questions_dedupes_them_regardless_of_option_order_and_stores_only_the_given_answer_fields()
 {
    run(async {
        let unit = unit(None, None);
        let ask = |params: Value| question(&unit, "alpha", params);
        assert_eq!(
            ask(json!({"text": ""})),
            Err("question text must be 1 to 65536 bytes".into())
        );
        assert_eq!(
            ask(json!({"text": "x".repeat(65537)})),
            Err("question text must be 1 to 65536 bytes".into())
        );
        assert_eq!(
            ask(json!({"text": "x".repeat(65536)})).expect("max")["created"],
            json!(true)
        );
        assert_eq!(
            ask(json!({"text": "t", "options": options(11)})),
            Err("a question has at most 10 options".into())
        );
        assert_eq!(
            ask(json!({"text": "ten", "options": options(10)})).expect("ten")["created"],
            json!(true)
        );
        assert_eq!(
            ask(json!({"text": "t", "options": [{"key": "Y", "label": "x"}]})),
            Err(
                "option key Y must be 1 to 8 lowercase letters or digits, such as a, b or safe"
                    .into()
            )
        );
        assert!(
            ask(json!({"text": "t", "options": [{"key": "abcdefghi", "label": "x"}]}))
                .unwrap_err()
                .starts_with("option key abcdefghi must be 1 to 8")
        );
        assert_eq!(
            ask(
                json!({"text": "t", "options": [{"key": "y", "label": "a"}, {"key": "y", "label": "b"}]})
            ),
            Err("duplicate option key y".into())
        );
        assert_eq!(
            ask(json!({"text": "t", "options": [{"key": "y", "label": ""}]})),
            Err("option y label must be 1 to 200 characters".into())
        );
        assert_eq!(
            ask(json!({"text": "t", "options": [{"key": "y", "label": "é".repeat(201)}]})),
            Err("option y label must be 1 to 200 characters".into())
        );
        assert_eq!(
            ask(json!({"text": "t", "options": [{"key": "y"}]})),
            Err("each option needs a string key and label".into())
        );
        assert_eq!(
            question(&unit, "none", json!({"text": "t"})),
            Err("session none runs no fleet agent".into())
        );

        let yes_no = json!([
            {"key": "y", "label": "é".repeat(200)},
            {"key": "n", "label": "No"},
        ]);
        unit.storage.set_paused(true).expect("pause");
        let first = ask(json!({"text": "Ship?", "options": yes_no})).expect("first");
        subset(
            &first,
            json!({
                "from": {"agent": "alpha"},
                "project": "p1",
                "text": "Ship?",
                "options": yes_no,
                "status": "open",
                "answer": null,
                "created": true,
            }),
        );
        let ulid = Regex::new("^[0-9A-HJKMNP-TV-Z]{26}$").expect("valid pattern");
        assert!(ulid.is_match(first["id"].as_str().expect("id")));
        let reversed = json!([yes_no[1].clone(), yes_no[0].clone()]);
        let deduped = ask(json!({"text": "Ship?", "options": reversed})).expect("dedupe");
        assert_eq!(deduped["id"], first["id"]);
        assert_eq!(deduped["created"], json!(false));
        let gamma = question(&unit, "gamma", json!({"text": "Ship?"})).expect("gamma");
        assert_eq!(gamma["project"], Value::Null);
        assert_eq!(gamma["created"], json!(true));

        let id = id_of(&first);
        let reply = |extra: Value| {
            let mut params = json!({"id": id});
            for (key, value) in extra.as_object().expect("object") {
                params[key] = value.clone();
            }
            answer_question(&unit, params)
        };
        assert_eq!(
            answer_question(&unit, json!({"id": "nope", "key": "y"})),
            Err("unknown question nope".into())
        );
        assert_eq!(
            reply(json!({})),
            Err("answer-question needs a key or a text".into())
        );
        assert_eq!(
            reply(json!({"key": "m"})),
            Err(format!("unknown option m for question {id}"))
        );
        let size = "answer text must be 1 to 4096 characters";
        assert_eq!(reply(json!({"text": ""})), Err(size.into()));
        assert_eq!(reply(json!({"text": "é".repeat(4097)})), Err(size.into()));
        let answered = answer_question(&unit, json!({"id": id, "key": "y"})).expect("answered");
        assert_eq!(answered["status"], json!("answered"));
        assert_eq!(answered["answer"]["key"], json!("y"));
        assert!(answered["answer"]["at"].is_string());
        assert!(answered["answer"].get("text").is_none());
        assert_eq!(
            reply(json!({"text": "again"})),
            Err(format!("question {id} is answered"))
        );
        let other = question(&unit, "alpha", json!({"text": "Why?"})).expect("other");
        let text = "é".repeat(4096);
        let stored =
            answer_question(&unit, json!({"id": id_of(&other), "text": text})).expect("text");
        assert_eq!(stored["answer"]["text"], json!(text));
        assert!(stored["answer"]["at"].is_string());
        assert!(stored["answer"].get("key").is_none());
    });
}

// it: assembles the context of a project, of the fleet and of the caller
#[test]
fn assembles_the_context_of_a_project_of_the_fleet_and_of_the_caller() {
    run(async {
        let unit = unit(None, None);
        unit.ask_ok("alpha", "beta", "a").await;
        unit.ask_ok("gamma", "delta", "b").await;
        question(&unit, "alpha", json!({"text": "q1"})).expect("q1");
        question(&unit, "delta", json!({"text": "q2"})).expect("q2");
        let froms = |value: &Value| -> Vec<String> {
            value["asks"]
                .as_array()
                .expect("asks")
                .iter()
                .map(|ask| ask["from"].as_str().expect("from").to_string())
                .collect()
        };
        let texts = |value: &Value| -> Vec<String> {
            value["questions"]
                .as_array()
                .expect("questions")
                .iter()
                .map(|question| question["text"].as_str().expect("text").to_string())
                .collect()
        };
        let fleet = context(&unit, &Caller::Owner, json!({})).expect("fleet");
        subset(
            &fleet,
            json!({"paused": false, "project": null, "self": null}),
        );
        assert_eq!(
            fleet["agents"],
            json!([
                {"name": "alpha", "project": "p1", "lastTick": null},
                {"name": "beta", "project": "p1", "lastTick": null},
                {"name": "gamma", "project": null, "lastTick": null,
                 "specialist": {"repos": ["acme/server"], "routing": "Server work"}},
                {"name": "delta", "project": "p2", "lastTick": null},
            ])
        );
        assert_eq!(
            fleet["consultants"],
            json!([{
                "agent": "gamma",
                "repos": ["acme/server"],
                "routing": "Server work",
                "advice": "optional: ask `fleet ask gamma`; you may also start the thread yourself",
            }])
        );
        assert_eq!(froms(&fleet), ["gamma", "alpha"]);
        assert_eq!(texts(&fleet), ["q2", "q1"]);
        let p1 = context(&unit, &Caller::Owner, json!({"project": "p1"})).expect("p1");
        assert_eq!(
            p1["project"],
            json!({"slug": "p1", "goal": "goal of p1", "dir": "/w/p1", "repos": ["/w/p1/repo"]})
        );
        let names: Vec<&str> = p1["agents"]
            .as_array()
            .expect("agents")
            .iter()
            .map(|entry| entry["name"].as_str().expect("name"))
            .collect();
        assert_eq!(names, ["alpha", "beta"]);
        // A project's context keeps its own scope: no specialist advice.
        assert_eq!(p1["consultants"], json!([]));
        assert_eq!(froms(&p1), ["alpha"]);
        assert_eq!(texts(&p1), ["q1"]);
        let p2 = context(&unit, &Caller::Owner, json!({"project": "p2"})).expect("p2");
        assert_eq!(froms(&p2), ["gamma"]);
        assert_eq!(
            context(&unit, &Caller::Owner, json!({"project": "p9"})),
            Err("unknown project p9".into())
        );
        let alpha = Caller::Session {
            session_id: "alpha".into(),
        };
        let own = context(&unit, &alpha, json!({})).expect("self");
        subset(
            &own["self"],
            json!({
                "session": "alpha",
                "agent": "alpha",
                "asks": [{"from": "alpha", "to": "beta"}],
                "questions": [{"text": "q1"}],
            }),
        );
        let none = Caller::Session {
            session_id: "none".into(),
        };
        assert_eq!(
            context(&unit, &none, json!({})).expect("none")["self"],
            json!({
                "session": "none",
                "agent": null,
                "asks": [],
                "questions": [],
                "proposals": [],
                "memory": null,
            })
        );
        unit.storage.set_paused(true).expect("pause");
        assert_eq!(
            context(&unit, &Caller::Owner, json!({})).expect("paused")["paused"],
            json!(true)
        );
    });
}

// it: asks, dedupes, reads and answers between two agent sessions
// The group driven through the `fleet` CLI: sessions of the fake harness run
// the real `fleet` binary through the daemon's wrapper.

struct Fx {
    daemon: Rc<Daemon>,
    data_dir: PathBuf,
    lines: Rc<RefCell<Vec<String>>>,
    files: Files,
    _setup: Setup,
    _keep: Vec<tempfile::TempDir>,
}

async fn with_fleet(change: impl FnOnce(&mut DaemonOptions)) -> Fx {
    let fake_dir = temp_dir();
    let fake = install_fake_harness(fake_dir.path());
    let project_dir = temp_dir();
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[homes]\nclaude = \"/homes/claude\"\n",
            node_path().display(),
            fake.display(),
            fake.display()
        )),
        agents: files(&[
            (
                "alpha.md",
                &agent_file_default("harness:\n  kind: claude\nproject: p1\ncanAsk: [beta, gamma]"),
            ),
            (
                "beta.md",
                &agent_file_default("harness:\n  kind: claude\nproject: p1"),
            ),
            ("gamma.md", &agent_file_default("harness:\n  kind: claude")),
        ]),
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                project_dir.path().display()
            )),
        )]),
    });
    let setup = Setup::with_fleet(fleet);
    let data_dir = setup.data_dir();
    let lines: Rc<RefCell<Vec<String>>> = Rc::default();
    let mut options = setup.options();
    let sink = Rc::clone(&lines);
    options.log = Some(Rc::new(move |line: &str| {
        sink.borrow_mut().push(line.to_string())
    }));
    change(&mut options);
    let daemon = start_daemon(options).await.expect("start daemon");
    Fx {
        daemon: Rc::new(daemon),
        data_dir,
        lines,
        files: Files::new(),
        _setup: setup,
        _keep: vec![fake_dir, project_dir],
    }
}

impl Fx {
    async fn session(&self, agent: Option<&str>, commands: &[Vec<String>]) -> (Vec<Ran>, String) {
        session(&self.daemon, agent, commands).await
    }

    fn spawn_session(
        &self,
        agent: &'static str,
        commands: Vec<Vec<String>>,
    ) -> tokio::task::JoinHandle<(Vec<Ran>, String)> {
        let daemon = Rc::clone(&self.daemon);
        tokio::task::spawn_local(async move { session(&daemon, Some(agent), &commands).await })
    }

    fn socket(&self) -> PathBuf {
        self.daemon.socket_path.clone()
    }

    fn ask_row(&self) -> Option<String> {
        raw_rows(&self.data_dir, "SELECT id FROM asks LIMIT 1", &[])
            .first()
            .map(|row| row["id"].as_str().expect("id").to_string())
    }

    async fn wait_ask(&self) -> String {
        platform::wait_for(|| self.ask_row().is_some(), 10_000).await;
        self.ask_row().expect("ask")
    }

    async fn stop(&self) {
        self.daemon.stop().await.expect("stop");
    }
}

// it: asks, dedupes, reads and answers between two agent sessions
#[test]
fn asks_dedupes_reads_and_answers_between_two_agent_sessions() {
    run(async {
        let fx = with_fleet(|_| {}).await;
        let request = fx.files.file("what is 6 x 7?");
        let cwd = temp_dir();
        let (ran, session_id) = session_in(
            &fx.daemon,
            Some("alpha"),
            &[
                argv(&["fleet", "ask", "beta", "--request-file", &request]),
                argv(&["fleet", "ask", "beta", "--request-file", &request]),
                argv(&["fleet", "ask", "gamma", "--request-file", &request]),
            ],
            cwd.path(),
        )
        .await;
        let (first, again, other) = (ran[0].json(), ran[1].json(), ran[2].json());
        fixtures::subset(
            &first,
            &json!({
                "from": "alpha", "to": "beta", "chain": session_id,
                "stack": ["alpha", "beta"], "status": "open", "created": true,
            }),
        );
        let pattern = format!("^ask:alpha:{session_id}:[0-9a-f]{{64}}$");
        assert!(
            Regex::new(&pattern)
                .unwrap()
                .is_match(first["id"].as_str().expect("id"))
        );
        let mut expected = first.clone();
        expected["created"] = json!(false);
        assert_eq!(again, expected);
        assert_ne!(other["id"], first["id"]);
        let log = platform::read_fake_log(&cwd.path().join("fake-harness.log"));
        let env = &log[0]["env"];
        let wrapper = fx.socket().parent().expect("data").join("bin");
        assert_eq!(
            env["PATH"].as_str().expect("PATH").split(':').next(),
            wrapper.to_str()
        );
        assert_eq!(env["FLEET_SESSION_ID"], json!(session_id));
        assert_eq!(env["CLAUDE_CONFIG_DIR"], json!("/homes/claude"));

        let answer = fx.files.file("42");
        let id = first["id"].as_str().expect("id").to_string();
        let (answered, _) = fx
            .session(
                Some("beta"),
                &[
                    argv(&["fleet", "answer", &id, "--file", &answer]),
                    argv(&["fleet", "answer", &id, "--file", &answer]),
                    argv(&["fleet", "ask-result", &id]),
                ],
            )
            .await;
        let (recorded, ignored, result) =
            (answered[0].json(), answered[1].json(), answered[2].json());
        fixtures::subset(
            &recorded,
            &json!({"recorded": true, "ask": {"status": "answered", "answer": "42"}}),
        );
        fixtures::subset(&ignored, &json!({"recorded": false}));
        assert_eq!(result, recorded["ask"]);
        assert_eq!(
            owner(&fx.socket(), &["ask-result", &id]).await.json(),
            recorded["ask"]
        );
        fx.stop().await;
    });
}

// it: refuses what a session may not do, with the daemon's texts
#[test]
fn refuses_what_a_session_may_not_do_with_the_daemon_s_texts() {
    run(async {
        let fx = with_fleet(|_| {}).await;
        let request = fx.files.file("hi");
        let empty = fx.files.file("");
        let control = fx.files.file(&"\u{1}".repeat(131072));
        let over = fx.files.file(&"\u{1}".repeat(131073));
        let (ran, session_id) = fx
            .session(
                Some("alpha"),
                &[
                    argv(&["fleet", "ask", "nobody", "--request-file", &request]),
                    argv(&["fleet", "ask", "alpha", "--request-file", &request]),
                    argv(&["fleet", "ask", "beta", "--request-file", &empty]),
                    argv(&["fleet", "ask", "beta", "--request-file", &control]),
                    argv(&["fleet", "ask", "beta", "--request-file", &over]),
                    argv(&["fleet", "pause"]),
                    argv(&["fleet", "answer-question", "q", "--key", "y"]),
                    argv(&["env", "FLEET_SESSION_ID=other", "fleet", "status"]),
                ],
            )
            .await;
        let errors: Vec<(i64, &str)> = ran
            .iter()
            .map(|entry| (entry.status, entry.err()))
            .collect();
        assert_eq!(errors[0], (1, "fleet: unknown agent nobody"));
        assert_eq!(errors[1], (1, "fleet: alpha may not ask alpha"));
        assert_eq!(
            errors[2],
            (1, "fleet: ask request must be 1 to 131072 bytes")
        );
        let big_ask = ran[3].json();
        assert!(big_ask.get("request").is_none());
        assert_eq!(
            big_ask["contextOmitted"]["read"],
            json!({"method": "ask-result", "params": {"id": big_ask["id"]}})
        );
        assert_eq!(big_ask["contextOmitted"]["freshness"], json!("stored"));
        let big_id = big_ask["id"].as_str().expect("ask id");
        assert_eq!(
            owner(&fx.socket(), &["ask-result", big_id]).await.json()["request"],
            json!("\u{1}".repeat(131072))
        );
        assert_eq!(
            errors[4],
            (1, "fleet: ask request must be 1 to 131072 bytes")
        );
        let descends = format!(
            "fleet: owner action refused: caller descends from fleet session {session_id}; run it from a terminal outside fleet panes"
        );
        assert_eq!(errors[5], (1, descends.as_str()));
        assert_eq!(errors[6], (1, descends.as_str()));
        let claims = format!("fleet: caller claims session other but runs in session {session_id}");
        assert_eq!(errors[7], (1, claims.as_str()));

        let id = ran[3].json()["id"].as_str().expect("id").to_string();
        let (wrong, _) = fx
            .session(
                Some("gamma"),
                &[argv(&["fleet", "answer", &id, "--file", &request])],
            )
            .await;
        assert_eq!(wrong[0].err(), format!("fleet: only beta may answer {id}"));
        let (anonymous, anonymous_id) = fx
            .session(
                None,
                &[
                    argv(&["fleet", "ask", "beta", "--request-file", &request]),
                    argv(&["fleet", "answer", &id, "--file", &request]),
                    argv(&["fleet", "question", "--text-file", &request]),
                ],
            )
            .await;
        let no_agent = format!("session {anonymous_id} runs no fleet agent");
        for entry in &anonymous {
            assert_eq!(entry.err(), format!("fleet: {no_agent}"));
        }
        assert_eq!(
            fx.lines
                .borrow()
                .iter()
                .filter(|line| **line == no_agent)
                .count(),
            3
        );
        fx.stop().await;
    });
}

// it: takes a question from a session, which the owner answers
#[test]
fn takes_a_question_from_a_session_which_the_owner_answers() {
    run(async {
        let fx = with_fleet(|_| {}).await;
        let text = fx.files.file("Ship it?");
        let (ran, _) = fx
            .session(
                Some("alpha"),
                &[
                    argv(&[
                        "fleet",
                        "question",
                        "--text-file",
                        &text,
                        "--option",
                        "y=Yes",
                        "--option",
                        "n=No, not yet",
                    ]),
                    argv(&[
                        "fleet",
                        "question",
                        "--text-file",
                        &text,
                        "--option",
                        "n=No, not yet",
                        "--option",
                        "y=Yes",
                    ]),
                    argv(&["fleet", "context"]),
                ],
            )
            .await;
        let question = ran[0].json();
        fixtures::subset(
            &question,
            &json!({
                "from": {"agent": "alpha"}, "project": "p1",
                "options": [{"key": "y", "label": "Yes"}, {"key": "n", "label": "No, not yet"}],
                "status": "open", "created": true,
            }),
        );
        let id = question["id"].as_str().expect("id").to_string();
        fixtures::subset(&ran[1].json(), &json!({"id": id, "created": false}));
        fixtures::subset(
            &ran[2].json(),
            &json!({"paused": false, "self": {"agent": "alpha", "questions": [{"id": id}]}}),
        );
        let answered = owner(
            &fx.socket(),
            &[
                "answer-question",
                &id,
                "--key",
                "n",
                "--text",
                "after the release",
            ],
        )
        .await
        .json();
        fixtures::subset(
            &answered,
            &json!({"status": "answered", "answer": {"key": "n", "text": "after the release"}}),
        );
        assert_eq!(
            owner(&fx.socket(), &["answer-question", &id, "--key", "y"])
                .await
                .stderr,
            format!("fleet: question {id} is answered\n")
        );
        fx.stop().await;
    });
}

// it: records exactly one of two answers sent at once
#[test]
fn records_exactly_one_of_two_answers_sent_at_once() {
    run(async {
        let fx = with_fleet(|_| {}).await;
        let (ran, _) = fx
            .session(
                Some("alpha"),
                &[argv(&[
                    "fleet",
                    "ask",
                    "beta",
                    "--request-file",
                    &fx.files.file("race"),
                ])],
            )
            .await;
        let id = ran[0].json()["id"].as_str().expect("id").to_string();
        let one = fx.files.file("one");
        let two = fx.files.file("two");
        let first = fx.spawn_session(
            "beta",
            vec![argv(&["fleet", "answer", &id, "--file", &one])],
        );
        let second = fx.spawn_session(
            "beta",
            vec![argv(&["fleet", "answer", &id, "--file", &two])],
        );
        let results = [
            first.await.expect("join").0[0].json(),
            second.await.expect("join").0[0].json(),
        ];
        assert_eq!(
            results
                .iter()
                .filter(|result| result["recorded"] == json!(true))
                .count(),
            1
        );
        let stored = owner(&fx.socket(), &["ask-result", &id]).await.json();
        assert!(["one", "two"].contains(&stored["answer"].as_str().expect("answer")));
        fx.stop().await;
    });
}

// it: answers an ask --wait when the callee answers during the wait
#[test]
fn answers_an_ask_wait_when_the_callee_answers_during_the_wait() {
    run(async {
        let fx = with_fleet(|options| options.ask_wait_ms = Some(20_000)).await;
        let request = fx.files.file("wait");
        let waiting = fx.spawn_session(
            "alpha",
            vec![argv(&[
                "fleet",
                "ask",
                "beta",
                "--request-file",
                &request,
                "--wait",
            ])],
        );
        let id = fx.wait_ask().await;
        fx.session(
            Some("beta"),
            &[argv(&[
                "fleet",
                "answer",
                &id,
                "--file",
                &fx.files.file("now"),
            ])],
        )
        .await;
        let (ran, _) = waiting.await.expect("join");
        fixtures::subset(
            &ran[0].json(),
            &json!({"id": id, "status": "answered", "answer": "now", "created": true}),
        );
        fx.stop().await;
    });
}

// it: keeps an ask --wait open past five seconds and returns it open at the bound
#[test]
fn keeps_an_ask_wait_open_past_five_seconds_and_returns_it_open_at_the_bound() {
    run(async {
        let fx = with_fleet(|options| options.ask_wait_ms = Some(5500)).await;
        let started = Instant::now();
        let (ran, _) = fx
            .session(
                Some("alpha"),
                &[argv(&[
                    "fleet",
                    "ask",
                    "beta",
                    "--request-file",
                    &fx.files.file("slow"),
                    "--wait",
                ])],
            )
            .await;
        assert!(started.elapsed() > Duration::from_millis(5000));
        fixtures::subset(&ran[0].json(), &json!({"status": "open"}));
        let slow = |line: &String| line.contains("slow socket.ask ");
        assert!(!fx.lines.borrow().iter().any(slow));
        fx.stop().await;
    });
}

// it: answers an ask --wait when the answer comes after five seconds
#[test]
fn answers_an_ask_wait_when_the_answer_comes_after_five_seconds() {
    run(async {
        let fx = with_fleet(|options| options.ask_wait_ms = Some(20_000)).await;
        let request = fx.files.file("late");
        let waiting = fx.spawn_session(
            "alpha",
            vec![argv(&[
                "fleet",
                "ask",
                "beta",
                "--request-file",
                &request,
                "--wait",
            ])],
        );
        let id = fx.wait_ask().await;
        let asked = Instant::now();
        tokio::time::sleep(Duration::from_millis(5100)).await;
        fx.session(
            Some("beta"),
            &[argv(&[
                "fleet",
                "answer",
                &id,
                "--file",
                &fx.files.file("late answer"),
            ])],
        )
        .await;
        let (ran, _) = waiting.await.expect("join");
        assert!(asked.elapsed() > Duration::from_millis(5000));
        fixtures::subset(
            &ran[0].json(),
            &json!({"id": id, "status": "answered", "answer": "late answer"}),
        );
        fx.stop().await;
    });
}

// it: ends an ask --wait on expiry
#[test]
fn ends_an_ask_wait_on_expiry() {
    run(async {
        let fx = with_fleet(|options| {
            options.ask_wait_ms = Some(20_000);
            options.ask_deadline_ms = Some(500);
        })
        .await;
        let started = Instant::now();
        let (ran, _) = fx
            .session(
                Some("alpha"),
                &[argv(&[
                    "fleet",
                    "ask",
                    "beta",
                    "--request-file",
                    &fx.files.file("soon"),
                    "--wait",
                ])],
            )
            .await;
        fixtures::subset(&ran[0].json(), &json!({"status": "expired"}));
        assert!(started.elapsed() < Duration::from_millis(10_000));
        fx.stop().await;
    });
}

// it: stops promptly while a session waits on an ask
#[test]
fn stops_promptly_while_a_session_waits_on_an_ask() {
    run(async {
        let fx = with_fleet(|options| options.ask_wait_ms = Some(60_000)).await;
        let commands = vec![argv(&[
            "fleet",
            "ask",
            "beta",
            "--request-file",
            &fx.files.file("held"),
            "--wait",
        ])];
        let daemon = Rc::clone(&fx.daemon);
        let cwd = temp_dir();
        let cwd_text = cwd.path().to_string_lossy().into_owned();
        let waiting = tokio::task::spawn_local(async move {
            daemon
                .run_one_shot(OneShotRequest {
                    label: Default::default(),
                    ask: None,
                    harness: HarnessProfile {
                        kind: HarnessKind::Claude,
                        model: None,
                        args: None,
                        context_limit: None,
                    },
                    prompt: format!("run {}", serde_json::to_string(&commands).expect("json")),
                    cwd: cwd_text,
                    timeout_ms: 60_000,
                    agent: Some("alpha".into()),
                    chain: None,
                    stack: None,
                })
                .await
        });
        fx.wait_ask().await;
        let started = Instant::now();
        fx.stop().await;
        assert!(started.elapsed() < Duration::from_millis(5000));
        match waiting.await.expect("join").expect("run") {
            DaemonOneShotResult::Done { result, .. } => {
                assert_eq!(result.outcome, OneShotOutcome::Interrupted)
            }
            other => panic!("unexpected {other:?}"),
        }
    });
}

// it: answers a question from Slack as the owner
#[test]
fn answers_a_question_from_slack_as_the_owner() {
    run(async {
        let unit = unit(None, None);
        let asked = question(
            &unit,
            "alpha",
            json!({"text": "Ship?", "options": [{"key": "y", "label": "Yes"}]}),
        )
        .expect("question");
        let id = id_of(&asked);
        assert_eq!(
            unit.asks
                .answer_question(Some(&json!({"id": id, "key": "nope"})))
                .map_err(|error| error.message().to_string()),
            Err(format!("unknown option nope for question {id}"))
        );
        let answered = unit
            .asks
            .answer_question(Some(&json!({"id": id, "key": "y"})))
            .expect("answer");
        assert_eq!(answered.answered_by.as_deref(), Some("owner"));
        assert_eq!(
            answered.answer.and_then(|answer| answer.key).as_deref(),
            Some("y")
        );
        assert_eq!(
            unit.storage
                .question(&id)
                .expect("read")
                .expect("row")
                .answered_by
                .as_deref(),
            Some("owner")
        );
    });
}

#[test]
fn only_the_owner_can_answer_a_linear_start_question() {
    run(async {
        let unit = unit(None, None);
        let (run, _) = unit.storage.begin_run(1).expect("run");
        unit.storage
            .begin_session(
                "chief",
                run.id,
                "claude",
                None,
                Some(fleet::daemon::exchange::INTERLOCUTOR),
                None,
                None,
            )
            .expect("session");
        unit.storage
            .record_question(&NewQuestion {
                id: "q-linear".into(),
                from: QuestionFrom::Agent("alpha".into()),
                project: Some("p1".into()),
                chain: "ticket:ENG-1".into(),
                digest: "bound-start-context".into(),
                session_id: None,
                text: "Start ENG-1?".into(),
                options: vec![QuestionOption {
                    key: "go".into(),
                    label: "Go".into(),
                }],
                created_at: "2026-11-22T00:00:00.000Z".into(),
            })
            .expect("record question");

        let refused = unit
            .asks
            .answer_by(
                &Caller::Session {
                    session_id: "chief".into(),
                },
                Some(&json!({"id": "q-linear", "key": "go"})),
            )
            .expect_err("non-owner answer");
        assert_eq!(
            refused.message(),
            "answer-question refused: question q-linear authorizes a Linear start; only the owner answers it"
        );
        assert_eq!(
            unit.storage
                .question("q-linear")
                .expect("read")
                .expect("question")
                .status,
            fleet::storage::db::QuestionStatus::Open
        );

        let answered = unit
            .asks
            .answer_question(Some(&json!({"id": "q-linear", "key": "go"})))
            .expect("owner answer");
        assert_eq!(answered.answered_by.as_deref(), Some("owner"));
    });
}

// it: lets the chief ask any specialist without canAsk, and no one else
#[test]
fn lets_the_chief_ask_any_specialist_without_can_ask() {
    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");
        for name in ["chief-of-staff", "gamma", "delta"] {
            storage
                .begin_session(name, run.id, "claude", None, Some(name), None, None)
                .expect("session");
        }
        let mut fleet = spec();
        fleet.agents.push(agent("chief-of-staff", &[], None));
        let unit = Unit {
            asks: create_asks(AsksOptions::new(Rc::clone(&storage), fleet)),
            storage,
            path: dir.path().join("fleet.sqlite"),
            _dir: dir,
        };
        assert_eq!(
            unit.ask("chief-of-staff", "gamma", "hi").await,
            Err("chief-of-staff may not ask gamma".into()),
            "no roster"
        );
        unit.storage
            .set_specialists([("gamma".to_string(), vec!["acme/server".to_string()])]);
        unit.ask_ok("chief-of-staff", "gamma", "Fix the ticket, as written: ...")
            .await;
        assert_eq!(
            unit.ask("chief-of-staff", "delta", "hi").await,
            Err("chief-of-staff may not ask delta".into())
        );
        assert_eq!(
            unit.ask("delta", "gamma", "hi").await,
            Err("delta may not ask gamma".into())
        );
    });
}

// it: lets a specialist ask ops without canAsk, to propose a shared fact, and no one else
#[test]
fn lets_a_specialist_ask_ops_without_can_ask() {
    run(async {
        let dir = temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        let (run, _) = storage.begin_run(1).expect("run");
        for name in ["ops", "gamma", "delta"] {
            storage
                .begin_session(name, run.id, "claude", None, Some(name), None, None)
                .expect("session");
        }
        let mut fleet = spec();
        fleet.agents.push(agent("ops", &[], None));
        let unit = Unit {
            asks: create_asks(AsksOptions::new(Rc::clone(&storage), fleet)),
            storage,
            path: dir.path().join("fleet.sqlite"),
            _dir: dir,
        };
        unit.storage
            .set_specialists([("gamma".to_string(), vec!["acme/server".to_string()])]);
        unit.ask_ok(
            "gamma",
            "ops",
            "Shared fact: the staging DB resets nightly.",
        )
        .await;
        assert_eq!(
            unit.ask("delta", "ops", "hi").await,
            Err("delta may not ask ops".into()),
            "not a specialist"
        );
        assert_eq!(
            unit.ask("gamma", "alpha", "hi").await,
            Err("gamma may not ask alpha".into()),
            "only ops"
        );
    });
}

// it: reads each specialist's ticks, started threads and decisions since a time
#[test]
fn reads_each_specialists_day_since_a_time() {
    use fleet::storage::db::{NewThread, NewTick, QuestionAnswer, TickItems, TickOutcome};
    let unit = unit(None, None);
    let tick = |id: &str, agent: &str, at: &str| {
        unit.storage
            .admit_event_tick(
                &NewTick {
                    id: id.into(),
                    agent: agent.into(),
                    trigger: "morning".into(),
                    slot: at.into(),
                    admitted_at: at.into(),
                },
                &TickItems::default(),
            )
            .expect("tick");
    };
    tick("old", "gamma", "2000-01-01T08:00:00.000Z");
    tick("t1", "gamma", "2000-01-02T08:00:00.000Z");
    tick("other", "alpha", "2000-01-02T08:00:00.000Z");
    unit.storage
        .end_tick("t1", TickOutcome::Ok, None, "2000-01-02T08:05:00.000Z")
        .expect("end");
    for (id, by) in [("w1", "gamma"), ("w2", "alpha"), ("w0", "gamma")] {
        unit.storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: format!("{id}-slug"),
                repo: None,
                dir: "/w".into(),
                task: "t".into(),
                created_by: by.into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
    }
    let asked = question(&unit, "delta", json!({"text": "Ship it?"})).expect("question");
    unit.storage
        .answer_question_by(
            asked["id"].as_str().expect("id"),
            &QuestionAnswer {
                key: None,
                text: Some("yes".into()),
                at: "2000-01-02T09:00:00.000Z".into(),
            },
            "specialist:gamma",
        )
        .expect("answer");
    let raw = rusqlite::Connection::open(&unit.path).expect("open");
    raw.execute(
        "UPDATE threads SET created_at = '2000-01-01T08:00:00.000Z' WHERE id = 'w0'",
        [],
    )
    .expect("age w0");
    for (id, agent, via) in [
        ("p-own", "gamma", "proposer"),
        ("p-chief", "gamma", "interlocutor"),
        ("p-alpha", "alpha", "proposer"),
    ] {
        raw.execute(
            "INSERT INTO proposals (id, agent, chain, digest, session_id, tool, args, summary, preconditions, status, created_at, expires_at, decided_at, decided_via) VALUES (?, ?, 'c', ?, ?, 'gh.comment', '{}', ?, '[]', 'done', '2000-01-02T10:00:00.000Z', '2000-01-03T10:00:00.000Z', '2000-01-02T10:00:00.000Z', ?)",
            rusqlite::params![id, agent, id, agent, format!("summary {id}"), via],
        )
        .expect("proposal");
    }
    let day = unit
        .asks
        .day(Some(&json!({"since": "2000-01-02T00:00:00.000Z"})))
        .expect("day");
    assert_eq!(day["since"], json!("2000-01-02T00:00:00.000Z"));
    let specialists = day["specialists"].as_array().expect("specialists");
    assert_eq!(specialists.len(), 1, "gamma only: {day}");
    let gamma = &specialists[0];
    assert_eq!(gamma["name"], json!("gamma"));
    assert_eq!(
        gamma["ticks"],
        json!([{ "id": "t1", "trigger": "morning", "admittedAt": "2000-01-02T08:00:00.000Z",
            "outcome": "ok", "endedAt": "2000-01-02T08:05:00.000Z" }])
    );
    let threads = gamma["threads"].as_array().expect("threads");
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0]["id"], json!("w1"));
    assert_eq!(threads[0]["slug"], json!("w1-slug"));
    assert_eq!(threads[0]["state"], json!("starting"));
    assert_eq!(threads[0]["pr"], Value::Null);
    let decided: Vec<(&str, &str)> = gamma["decisions"]
        .as_array()
        .expect("decisions")
        .iter()
        .map(|decision| {
            (
                decision["by"].as_str().expect("by"),
                decision["what"].as_str().expect("what"),
            )
        })
        .collect();
    assert_eq!(
        decided,
        [
            ("specialist:gamma", "Ship it?"),
            ("proposer", "summary p-own")
        ]
    );

    let later = unit
        .asks
        .day(Some(
            &json!({"specialist": "gamma", "since": "2000-01-03T00:00:00Z"}),
        ))
        .expect("day");
    assert_eq!(later["specialists"][0]["ticks"], json!([]));
    assert!(
        later["specialists"][0]["threads"]
            .as_array()
            .expect("threads")
            .len()
            == 1,
        "threads started now are after 2000"
    );
    let errors = |params: Value| {
        unit.asks
            .day(Some(&params))
            .map_err(|error| error.message().to_string())
    };
    assert_eq!(
        errors(json!({"specialist": "alpha"})),
        Err("unknown specialist alpha".into())
    );
    assert_eq!(
        errors(json!({"since": "yesterday"})),
        Err("since must be a time".into())
    );
    let default = unit.asks.day(Some(&json!({}))).expect("day");
    let since = parse_ms(default["since"].as_str().expect("since")).expect("time");
    let expected = fleet::time::now_ms() - 24 * 60 * 60 * 1000;
    assert!((since - expected).abs() < 60_000, "{since} vs {expected}");
    assert_eq!(default["specialists"][0]["ticks"], json!([]));
}

// it: keeps the newest 100 ticks of a day, oldest first
#[test]
fn keeps_the_newest_100_ticks_of_a_day() {
    use fleet::storage::db::{NewTick, TickItems};
    let unit = unit(None, None);
    for n in 0..101 {
        let at = format!("2000-01-02T08:{:02}:{:02}.000Z", n / 60, n % 60);
        unit.storage
            .admit_event_tick(
                &NewTick {
                    id: format!("t{n:03}"),
                    agent: "gamma".into(),
                    trigger: "morning".into(),
                    slot: at.clone(),
                    admitted_at: at,
                },
                &TickItems::default(),
            )
            .expect("tick");
    }
    let day = unit
        .asks
        .day(Some(&json!({"since": "2000-01-01T00:00:00Z"})))
        .expect("day");
    let ticks = day["specialists"][0]["ticks"].as_array().expect("ticks");
    assert_eq!(ticks.len(), 100);
    assert_eq!(ticks[0]["id"], json!("t001"));
    assert_eq!(ticks[99]["id"], json!("t100"));
}

#[test]
fn owner_may_override_the_latest_escalation_recommendation() {
    let unit = unit(None, None);
    let asked = question(&unit, "alpha", json!({"text": "Ship?"})).expect("question");
    let id = id_of(&asked);
    unit.asks
        .escalate(Some(
            &json!({"id": id, "text": "Wait for checks", "recommendText": "Wait"}),
        ))
        .expect("first escalation");
    let revised = unit
        .asks
        .escalate(Some(
            &json!({"id": id, "text": "Checks passed", "recommendText": "Ship"}),
        ))
        .expect("revised escalation");
    assert_eq!(revised.recommended_text.as_deref(), Some("Ship"));

    // The owner can deliberately choose a different answer. The Mod must
    // therefore enforce the freshness of its own displayed recommendation.
    let answered = unit
        .asks
        .answer_by(&Caller::Owner, Some(&json!({"id": id, "text": "Wait"})))
        .expect("explicit owner answer");
    assert_eq!(answered.answered_by.as_deref(), Some("owner"));
    assert_eq!(
        answered
            .answer
            .as_ref()
            .and_then(|answer| answer.text.as_deref()),
        Some("Wait")
    );
    let stored = unit
        .storage
        .question(&id)
        .expect("read answer")
        .expect("question retained");
    assert_eq!(stored, answered);
    unit.storage.close().expect("close");
}

const HOUR_MS: i64 = 60 * 60 * 1000;

struct ThreadUnit {
    unit: Unit,
    clock: Rc<Cell<i64>>,
    step: Rc<Cell<i64>>,
    run: i64,
}

impl ThreadUnit {
    fn session(&self, id: &str, agent: &str, stack: &[&str]) {
        let stack: Vec<String> = stack.iter().map(|name| (*name).to_string()).collect();
        self.unit
            .storage
            .begin_session(
                id,
                self.run,
                "claude",
                None,
                Some(agent),
                Some("s1"),
                Some(&stack),
            )
            .expect("session");
    }

    fn tick(&self, ms: i64) {
        self.clock.set(self.clock.get() + ms);
    }

    async fn ask_thread(
        &self,
        session: &str,
        thread: &str,
        request: &str,
    ) -> Result<Value, String> {
        self.unit
            .asks
            .ask_thread(
                session,
                Some(&json!({"thread": thread, "request": request})),
                &AbortSignal::default(),
            )
            .await
            .map_err(|error| error.message().to_string())
    }

    fn read(&self, caller: &Caller, id: &str) -> Result<Option<String>, String> {
        self.unit
            .asks
            .ask_result_by(caller, Some(&json!({"id": id})))
            .map(|ask| ask.answer)
            .map_err(|error| error.message().to_string())
    }
}

fn of_session(id: &str) -> Caller {
    Caller::Session {
        session_id: id.into(),
    }
}

/// The agent sessions of `unit`, and working threads t1 (p1, session s1),
/// its worker w1 (p1, sw1), t2 (p2, s2) and t3 (p1, s3), each created by the
/// session of gamma.
fn thread_unit() -> ThreadUnit {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    for name in ["alpha", "beta", "gamma", "delta"] {
        storage
            .begin_session(name, run.id, "claude", None, Some(name), None, None)
            .expect("session");
    }
    storage
        .begin_session("none", run.id, "claude", None, None, None, None)
        .expect("session");
    for (id, project, session, parent) in [
        ("t1", "p1", "s1", None),
        ("w1", "p1", "sw1", Some("t1")),
        ("t2", "p2", "s2", None),
        ("t3", "p1", "s3", None),
    ] {
        storage
            .record_thread(&NewThread {
                id: id.into(),
                project: project.into(),
                slug: format!("{id}-slug"),
                repo: None,
                dir: format!("/w/{project}/threads/{id}"),
                task: "do it".into(),
                created_by: "gamma".into(),
                kind: None,
                parent: parent.map(str::to_string),
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
        storage.prepare_thread(id, None).expect("prepare");
        storage
            .begin_session(
                session,
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: id.into(),
                    cwd: format!("/w/{project}/threads/{id}"),
                    thread: Some(id.into()),
                }),
                None,
                None,
                None,
            )
            .expect("thread session");
        storage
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
    let clock = Rc::new(Cell::new(
        parse_ms("2026-01-01T00:00:00.000Z").expect("time"),
    ));
    let step = Rc::new(Cell::new(0));
    let mut options = AsksOptions::new(Rc::clone(&storage), spec());
    let now = Rc::clone(&clock);
    let ticks = Rc::clone(&step);
    options.now = Some(Rc::new(move || {
        let read = now.get();
        now.set(read + ticks.get());
        read
    }));
    ThreadUnit {
        unit: Unit {
            asks: create_asks(options),
            storage,
            path,
            _dir: dir,
        },
        clock,
        step,
        run: run.id,
    }
}

fn unlisted(thread: &str, agent: &str, project: &str) -> String {
    format!(
        "thread {thread} may not ask {agent}: project {project} does not list it in canAsk; use `fleet question`"
    )
}

#[test]
fn lets_a_thread_worker_included_ask_the_agents_its_project_lists_as_the_thread() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        let asked = unit.ask_ok("s1", "alpha", "Where is the login?").await;
        assert_eq!(
            asked["id"],
            json!(format!(
                "ask:thread:t1:s1:{}",
                ask_hash("alpha", "Where is the login?")
            ))
        );
        subset(
            &asked,
            json!({
                "from": "thread:t1",
                "to": "alpha",
                "chain": "s1",
                "stack": ["thread:t1", "alpha"],
                "request": "Where is the login?",
                "status": "open",
                "created": true,
            }),
        );
        subset(
            &unit.ask_ok("sw1", "gamma", "Which repo?").await,
            json!({"from": "thread:w1", "to": "gamma", "stack": ["thread:w1", "gamma"]}),
        );
        let delivered: Vec<String> = unit
            .storage
            .deliverable_asks("2026-01-01T00:00:00.000Z")
            .expect("deliverable")
            .into_iter()
            .map(|ask| ask.from)
            .collect();
        assert_eq!(delivered, vec!["thread:t1", "thread:w1"]);
    });
}

#[test]
fn refuses_a_thread_an_agent_its_project_does_not_list_and_writes_no_row() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        unit.storage
            .set_specialists([("gamma".to_string(), vec!["acme/server".to_string()])]);
        assert_eq!(
            unit.ask("s3", "beta", "hi").await,
            Err(unlisted("t3", "beta", "p1"))
        );
        assert_eq!(
            unit.ask("s2", "alpha", "hi").await,
            Err(unlisted("t2", "alpha", "p2"))
        );
        assert_eq!(
            unit.ask("s2", "gamma", "hi").await,
            Err(unlisted("t2", "gamma", "p2")),
            "a specialist needs the project list too"
        );
        assert_eq!(
            unit.ask("s3", "nobody", "hi").await,
            Err("unknown agent nobody".into())
        );
        assert_eq!(
            unit.ask("none", "alpha", "hi").await,
            Err("session none runs no fleet agent".into())
        );
        unit.storage
            .set_thread_state(
                "t3",
                ThreadState::Sleeping,
                &ThreadFields {
                    session_id: Some("s3".into()),
                    error: None,
                },
            )
            .expect("sleeping");
        assert_eq!(
            unit.ask("s3", "alpha", "hi").await,
            Err(
                "session s3 is thread t3's and runs no fleet agent; a thread asks with `fleet question`"
                    .into()
            ),
            "only the open session of a working or blocked thread"
        );
        for thread in ["thread:t2", "thread:t3"] {
            assert_eq!(
                unit.storage.asks_from(thread, 10).expect("asks"),
                Vec::new()
            );
        }
    });
}

#[test]
fn holds_a_thread_to_the_ask_limits_and_one_open_ask_to_an_agent_a_retry_returning_it() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        let size = "ask request must be 1 to 131072 bytes";
        unit.storage.set_paused(true).expect("pause");
        assert_eq!(
            unit.ask("s1", "alpha", "hi").await,
            Err("fleet is paused".into())
        );
        unit.storage.set_paused(false).expect("resume");
        assert_eq!(
            unit.ask("s1", "alpha", &"x".repeat(131073)).await,
            Err(size.into())
        );
        let first = unit.ask_ok("s1", "alpha", "A?").await;
        let id = id_of(&first);
        let created = parse_ms(first["createdAt"].as_str().expect("createdAt")).expect("ms");
        let deadline = parse_ms(first["deadlineAt"].as_str().expect("deadlineAt")).expect("ms");
        assert_eq!(deadline - created, 30 * 60 * 1000);
        t.ask_thread("s1", "w1", "How far?")
            .await
            .expect("an ask to a worker is no ask to an agent");
        let mut again = first.clone();
        again["created"] = json!(false);
        assert_eq!(unit.ask_ok("s1", "alpha", "A?").await, again);
        let waits = format!("thread t1 already waits on ask {id}");
        assert_eq!(unit.ask("s1", "gamma", "B?").await, Err(waits.clone()));
        assert_eq!(unit.ask("s1", "alpha", "C?").await, Err(waits));
        unit.ask_ok("sw1", "alpha", "A?").await;
        answer(unit, "alpha", json!({"id": id, "answer": "There."})).expect("answer");
        let second = unit.ask_ok("s1", "gamma", "B?").await;
        assert_eq!(second["created"], json!(true));
        t.tick(31 * 60 * 1000);
        subset(
            &unit.ask_ok("s1", "alpha", "D?").await,
            json!({"created": true}),
        );
    });
}

#[test]
fn refuses_a_threads_next_session_the_retry_of_an_ask_its_earlier_session_left_open() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        let id = id_of(&unit.ask_ok("s1", "alpha", "A?").await);
        unit.storage
            .begin_session(
                "s1b",
                t.run,
                "claude",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: "/w/p1/threads/t1".into(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        unit.storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s1b".into()),
                    error: None,
                },
            )
            .expect("next session");
        assert_eq!(
            unit.ask("s1b", "alpha", "A?").await,
            Err(format!("thread t1 already waits on ask {id}"))
        );
        assert_eq!(
            unit.storage.asks_from("thread:t1", 10).expect("asks").len(),
            1
        );
    });
}

#[test]
fn returns_a_threads_retry_read_one_millisecond_before_the_open_asks_deadline() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        let first = unit.ask_ok("s1", "alpha", "A?").await;
        let deadline = parse_ms(first["deadlineAt"].as_str().expect("deadlineAt")).expect("ms");
        t.clock.set(deadline - 1);
        t.step.set(1);
        let mut again = first.clone();
        again["created"] = json!(false);
        assert_eq!(unit.ask_ok("s1", "alpha", "A?").await, again);
        assert_eq!(
            unit.storage.asks_from("thread:t1", 10).expect("asks").len(),
            1
        );
    });
}

#[test]
fn refuses_a_thread_its_seventh_ask_to_an_agent_within_a_rolling_hour() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        let mut first = 0;
        for n in 0..6 {
            t.tick(60_000);
            let asked = unit.ask_ok("s1", "alpha", &format!("Q{n}?")).await;
            if n == 0 {
                first = t.clock.get();
            }
            answer(unit, "alpha", json!({"id": id_of(&asked), "answer": "ok"})).expect("answer");
        }
        t.ask_thread("s1", "w1", "How far?")
            .await
            .expect("asks to a worker do not count");
        t.tick(60_000);
        assert_eq!(
            unit.ask("s1", "alpha", "Q6?").await,
            Err("thread t1 already asked 6 times this hour".into())
        );
        unit.ask_ok("sw1", "alpha", "Q6?").await;
        t.clock.set(first + HOUR_MS);
        subset(
            &unit.ask_ok("s1", "alpha", "Q6?").await,
            json!({"created": true}),
        );
    });
}

#[test]
fn starts_a_thread_asks_stack_with_the_thread_so_its_callees_count_it_and_never_ask_it_back() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        unit.storage
            .set_specialists([("gamma".to_string(), vec!["acme/server".to_string()])]);
        subset(
            &unit.ask_ok("s1", "gamma", "Review?").await,
            json!({"stack": ["thread:t1", "gamma"]}),
        );
        t.session("g1", "gamma", &["thread:t1", "gamma"]);
        assert_eq!(
            t.ask_thread("g1", "t1", "Which branch?").await,
            Err("ask cycle: thread t1 is already in the stack thread:t1 > gamma".into())
        );
        subset(
            &t.ask_thread("gamma", "t1", "Which branch?")
                .await
                .expect("its specialist asks"),
            json!({"from": "gamma", "to": "thread:t1", "stack": ["gamma", "thread:t1"]}),
        );
        subset(
            &unit.ask_ok("g1", "delta", "Deploy?").await,
            json!({"stack": ["thread:t1", "gamma", "delta"]}),
        );
        subset(
            &unit.ask_ok("sw1", "alpha", "Where?").await,
            json!({"stack": ["thread:w1", "alpha"]}),
        );
        t.session("a1", "alpha", &["thread:w1", "alpha"]);
        subset(
            &unit.ask_ok("a1", "beta", "Why?").await,
            json!({"stack": ["thread:w1", "alpha", "beta"]}),
        );
        t.session("b1", "beta", &["thread:w1", "alpha", "beta"]);
        assert_eq!(
            unit.ask("b1", "alpha", "Back?").await,
            Err("ask cycle: alpha is already in the stack thread:w1 > alpha > beta".into())
        );
        assert_eq!(
            unit.ask("b1", "gamma", "Deeper?").await,
            Err("ask stack would exceed 3".into())
        );
    });
}

#[test]
fn lets_the_asking_thread_read_its_ask_with_wait_and_ask_result_and_no_other_thread() {
    run(async {
        let t = thread_unit();
        let unit = &t.unit;
        let signal = AbortSignal::default();
        let params = json!({"to": "alpha", "request": "Ready?", "wait": true});
        let (waited, ()) = tokio::join!(unit.asks.ask("s1", Some(&params), &signal), async {
            sleep(50).await;
            let open = unit.storage.asks_from("thread:t1", 1).expect("asks");
            answer(unit, "alpha", json!({"id": open[0].id, "answer": "Yes."})).expect("answer");
        });
        let waited = waited.expect("ask --wait");
        subset(&waited, json!({"status": "answered", "answer": "Yes."}));
        let id = id_of(&waited);
        let private = Err("source ask is private to its recipient and controllers".to_string());
        assert_eq!(t.read(&of_session("s1"), &id), Ok(Some("Yes.".into())));
        assert_eq!(t.read(&Caller::Owner, &id), Ok(Some("Yes.".into())));
        assert_eq!(t.read(&of_session("alpha"), &id), Ok(Some("Yes.".into())));
        assert_eq!(t.read(&of_session("s2"), &id), private);
        assert_eq!(t.read(&of_session("beta"), &id), private);
        let to_worker = id_of(&t.ask_thread("s1", "w1", "How far?").await.expect("ask"));
        assert_eq!(t.read(&of_session("s1"), &to_worker), Ok(None));
        assert_eq!(t.read(&of_session("sw1"), &to_worker), Ok(None));
        assert_eq!(t.read(&of_session("s2"), &to_worker), private);
        let between_agents = id_of(&unit.ask_ok("alpha", "beta", "Agents?").await);
        assert_eq!(t.read(&of_session("s2"), &between_agents), Ok(None));
        let open = id_of(&unit.ask_ok("s1", "gamma", "Open?").await);
        let listed = |session: &str| -> bool {
            context(unit, &of_session(session), json!({})).expect("context")["asks"]
                .as_array()
                .expect("asks")
                .iter()
                .any(|ask| ask["id"] == json!(open))
        };
        assert!(listed("s1"));
        assert!(listed("gamma"));
        assert!(!listed("s2"));
        assert!(!listed("beta"));
    });
}

fn seen_of(unit: &Unit, id: &str) -> String {
    let item = board_item(&unit.storage, Some(&json!({"id": id})), None).expect("item");
    assert_eq!(item["kind"], json!("question"));
    item["question"]["seen"].as_str().expect("seen").to_string()
}

fn escalate(unit: &Unit, params: Value) {
    unit.asks.escalate(Some(&params)).expect("escalate");
}

const CHANGED: &str = " changed since you opened it; open it again";

#[test]
fn item_carries_a_seen_hash_the_snapshot_does_not() {
    let unit = unit(None, None);
    let asked = question(&unit, "alpha", json!({"text": "Ship?"})).expect("question");
    let id = id_of(&asked);
    let seen = seen_of(&unit, &id);
    assert_eq!(seen.len(), 64);
    assert_eq!(seen, seen_of(&unit, &id));
    escalate(
        &unit,
        json!({"id": id, "text": "Ship it?", "recommendText": "Yes"}),
    );
    assert_ne!(seen, seen_of(&unit, &id));
    let drawn = unit.asks.context(&Caller::Owner, None).expect("context");
    assert!(drawn.to_string().contains("Ship it?"));
    assert!(!drawn.to_string().contains(&seen_of(&unit, &id)));
}

#[test]
fn refuses_an_answer_whose_question_changed_after_character_300_of_its_escalation() {
    let unit = unit(None, None);
    let asked = question(&unit, "alpha", json!({"text": "Ship?"})).expect("question");
    let id = id_of(&asked);
    let head = "a".repeat(349);
    escalate(
        &unit,
        json!({"id": id, "text": format!("{head}X"), "recommendText": "Yes"}),
    );
    let seen = seen_of(&unit, &id);
    escalate(
        &unit,
        json!({"id": id, "text": format!("{head}Y"), "recommendText": "Yes"}),
    );
    assert_eq!(
        answer_question(&unit, json!({"id": id, "text": "Yes", "seen": seen})),
        Err(format!("question {id}{CHANGED}"))
    );
    let fresh = seen_of(&unit, &id);
    answer_question(&unit, json!({"id": id, "text": "Yes", "seen": fresh})).expect("fresh");
}

#[test]
fn refuses_what_shows_would_equate_by_normalization() {
    let unit = unit(None, None);
    for (first, second) in [("Ship  it?", "Ship it?"), ("Ship \"it\"?", "Ship 'it'?")] {
        let asked =
            question(&unit, "alpha", json!({"text": format!("{first}?")})).expect("question");
        let id = id_of(&asked);
        escalate(
            &unit,
            json!({"id": id, "text": first, "recommendText": "Yes"}),
        );
        let seen = seen_of(&unit, &id);
        escalate(
            &unit,
            json!({"id": id, "text": second, "recommendText": "Yes"}),
        );
        assert_eq!(
            answer_question(&unit, json!({"id": id, "text": "Yes", "seen": seen})),
            Err(format!("question {id}{CHANGED}")),
            "{first:?} against {second:?}"
        );
    }
}

#[test]
fn refuses_an_answer_after_a_recommendation_was_re_escalated() {
    let unit = unit(None, None);
    let asked = question(
        &unit,
        "alpha",
        json!({"text": "Ship?", "options": [{"key": "ok", "label": "yes"}, {"key": "no", "label": "no"}]}),
    )
    .expect("question");
    let id = id_of(&asked);
    escalate(
        &unit,
        json!({"id": id, "text": "Ship now?", "recommend": "ok"}),
    );
    let seen = seen_of(&unit, &id);
    escalate(
        &unit,
        json!({"id": id, "text": "Ship now?", "recommend": "no"}),
    );
    assert_eq!(
        answer_question(&unit, json!({"id": id, "key": "ok", "seen": seen})),
        Err(format!("question {id}{CHANGED}"))
    );
    let fresh = seen_of(&unit, &id);
    answer_question(&unit, json!({"id": id, "key": "ok", "seen": fresh})).expect("fresh");
}

#[test]
fn accepts_a_seen_answer_a_shows_line_could_not_carry() {
    let unit = unit(None, None);
    let rich = "x\"$\\`".repeat(800);
    assert_eq!(rich.chars().count(), 4000);
    let rich = format!("{rich}{}", "y".repeat(96));
    assert_eq!(rich.chars().count(), 4096);
    let asked = question(&unit, "alpha", json!({"text": "Ship?"})).expect("question");
    let id = id_of(&asked);
    let seen = seen_of(&unit, &id);
    answer_question(&unit, json!({"id": id, "text": rich, "seen": seen})).expect("rich");

    let asked = question(
        &unit,
        "alpha",
        json!({"text": "Pick", "options": [{"key": "a", "label": "costs $5 \"now\""}]}),
    )
    .expect("question");
    let id = id_of(&asked);
    let seen = seen_of(&unit, &id);
    answer_question(&unit, json!({"id": id, "key": "a", "seen": seen})).expect("option");

    let asked = question(&unit, "alpha", json!({"text": "Plain?"})).expect("question");
    let id = id_of(&asked);
    answer_question(&unit, json!({"id": id, "text": "yes"})).expect("no seen");
}

#[test]
fn refuses_a_seen_from_before_the_question_was_reopened() {
    let unit = unit(None, None);
    let new = NewQuestion {
        id: "REOPEN".into(),
        from: QuestionFrom::Agent("alpha".into()),
        project: None,
        chain: "alpha".into(),
        digest: "d".into(),
        session_id: Some("alpha".into()),
        text: "Ship?".into(),
        options: Vec::new(),
        created_at: "2026-10-17T10:00:00.000Z".into(),
    };
    unit.storage.ask_question(&new, false, false).expect("ask");
    let words = json!({"id": "REOPEN", "text": "Ship it?", "recommendText": "Yes"});
    escalate(&unit, words.clone());
    let old = seen_of(&unit, "REOPEN");
    assert!(unit.storage.withdraw_question("REOPEN").expect("withdraw"));
    unit.storage
        .ask_question(&new, false, false)
        .expect("reopen");
    escalate(&unit, words);
    assert_eq!(
        unit.storage
            .question("REOPEN")
            .expect("read")
            .expect("row")
            .opened,
        1
    );
    assert_eq!(
        answer_question(&unit, json!({"id": "REOPEN", "text": "Yes", "seen": old})),
        Err(format!("question REOPEN{CHANGED}"))
    );
    let fresh = seen_of(&unit, "REOPEN");
    assert_ne!(fresh, old);
    answer_question(&unit, json!({"id": "REOPEN", "text": "Yes", "seen": fresh})).expect("fresh");
}

#[test]
fn private_agent_inbox_tracks_the_work_and_records_one_explicit_reply() {
    let setup = thread_unit();
    let unit = &setup.unit;
    let raw = rusqlite::Connection::open(&unit.path).unwrap();
    let worker = unit.storage.thread("w1").unwrap().unwrap();
    let generation = fleet::json::sha256_hex(
        &json!([worker.id, worker.created_at, worker.project, worker.parent]).to_string(),
    );
    raw.execute("INSERT INTO desktop_agent_messages(wake,operation,mission,thread,generation,message,sent) VALUES ('private-ask','op','t1','w1',?,'Private body',1)",[generation]).unwrap();
    raw.execute("INSERT INTO asks(id,from_agent,to_agent,chain,stack,request,status,created_at,deadline_at) VALUES ('private-ask','owner','thread:w1','event:private','[]','Private owner message. Read with fleet inbox op.','open','2026','9999')",[]).unwrap();
    assert!(
        unit.asks
            .answer(
                "sw1",
                Some(&json!({"id":"private-ask","answer":"Private reply"}))
            )
            .is_err()
    );
    let read = json!({"operation":"op"});
    let answer = json!({"operation":"op","reply":"Private reply"});
    let inbox = |session, request: &Value| unit.asks.private_inbox(session, Some(request));
    for other in ["s1", "s2", "s3", "gamma"] {
        assert!(inbox(other, &read).is_err());
        let refused = inbox(other, &answer).unwrap_err();
        assert!(!refused.message().contains("fleet inbox"), "{refused:?}");
    }
    assert_eq!(
        inbox("sw1", &answer).unwrap_err().message(),
        "Read this message first with `fleet inbox op`, then send the reply again"
    );
    assert_eq!(inbox("sw1", &read).unwrap()["message"], "Private body");
    assert!(
        unit.storage
            .ask("private-ask")
            .unwrap()
            .unwrap()
            .answer
            .is_none()
    );
    unit.storage
        .begin_session(
            "rotated",
            unit.storage.session("sw1").unwrap().unwrap().run_id,
            "claude",
            Some(&PaneFields {
                agent_name: "w1".into(),
                cwd: "/w/p1/threads/w1".into(),
                thread: Some("w1".into()),
            }),
            None,
            None,
            None,
        )
        .unwrap();
    unit.storage
        .set_thread_state(
            "w1",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some("rotated".into()),
                error: None,
            },
        )
        .unwrap();
    assert!(inbox("sw1", &read).is_err());
    assert!(inbox("sw1", &answer).is_err());
    assert_eq!(inbox("rotated", &read).unwrap()["message"], "Private body");
    raw.execute("UPDATE threads SET state='resolved' WHERE id='t1'", [])
        .unwrap();
    assert_eq!(inbox("rotated", &read).unwrap()["message"], "Private body");
    for _ in 0..2 {
        assert_eq!(inbox("rotated", &answer).unwrap()["answered"], true);
    }
    assert!(inbox("rotated", &json!({"operation":"op","reply":"changed"})).is_err());
    assert_eq!(inbox("rotated", &read).unwrap()["reply"], "Private reply");
    let closed = unit.storage.ask("private-ask").unwrap().unwrap();
    assert_eq!(closed.answer.as_deref(), Some("Answered privately"));
    let public = context(unit, &Caller::Owner, json!({})).unwrap();
    let journal = fleet::daemon::desktop::feed(&unit.storage, Some(&json!({}))).unwrap();
    let denied = inbox("s1", &read).unwrap_err();
    for surface in [
        journal.to_string(),
        public.to_string(),
        denied.message().to_string(),
    ] {
        assert!(!surface.contains("Private body") && !surface.contains("Private reply"));
    }
    raw.execute(
        "UPDATE threads SET created_at='different' WHERE id='w1'",
        [],
    )
    .unwrap();
    assert!(inbox("rotated", &read).is_err());
}
