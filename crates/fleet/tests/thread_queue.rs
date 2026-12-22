mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{LinearMode, ProjectLinear};
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::{Done, spawn_eager};
use fleet::daemon::threads::{Placed, thread_handoff};
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewQueuedStart, NewThread, PaneFields, QueuedStart, QueuedStartState, SessionOutcome,
    SlackInboxKind, SlackInboxRow, SlackInboxState, ThreadFields, ThreadKind, ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::rc::Rc;
use support::{Env, as_session, owner, params, project, project_with, reopened, setup};

const BACKEND: &str = "acmeco-backend";
const FRONTEND: &str = "acmeco-frontend";
const DAY_MS: i64 = 24 * 60 * 60_000;
const QUEUE_NAME: &str = "queue must be a letter or digit, then up to 63 of [A-Za-z0-9._-]";

fn team(team: &str) -> Option<ProjectLinear> {
    Some(ProjectLinear {
        team: team.into(),
        mode: LinearMode::Live,
        ask: true,
    })
}

async fn enqueue(
    env: &Env,
    caller: &Caller,
    slug: &str,
    queue: &str,
    extra: &[(&str, Value)],
) -> Result<Value, String> {
    let mut all = vec![("slug", json!(slug)), ("queue", json!(queue))];
    all.extend(extra.iter().cloned());
    env.threads
        .enqueue(caller, Some(&params(&all)))
        .await
        .map_err(|error| error.message().to_string())
}

async fn queued(env: &Env, caller: &Caller, slug: &str, queue: &str) -> String {
    let reply = enqueue(env, caller, slug, queue, &[]).await.expect("queue");
    reply["queued"].as_str().expect("item id").to_string()
}

async fn direct(env: &Env, caller: &Caller, slug: &str) -> Result<String, String> {
    env.threads
        .start(caller, Some(&params(&[("slug", json!(slug))])))
        .await
        .map(|started| started.thread)
        .map_err(|error| error.message().to_string())
}

async fn routed(env: &Env, extra: &[(&str, Value)]) -> Result<Value, String> {
    env.threads
        .start_routed(&owner(), Some(&params(extra)))
        .await
        .map_err(|error| error.message().to_string())
}

fn item(env: &Env, id: &str) -> QueuedStart {
    env.storage
        .queue_item(id)
        .expect("read item")
        .expect("item exists")
}

fn state(env: &Env, id: &str) -> QueuedStartState {
    item(env, id).state
}

fn thread_of(env: &Env, id: &str) -> String {
    item(env, id).thread.expect("its thread")
}

async fn pass(env: &Env) {
    env.threads.queue_pass().await.expect("queue pass");
}

fn set(env: &Env, id: &str, state: ThreadState) {
    let error = matches!(state, ThreadState::Failed).then(|| "x".to_string());
    env.storage
        .set_thread_state(
            id,
            state,
            &ThreadFields {
                session_id: None,
                error,
            },
        )
        .expect("set state");
}

fn live(env: &Env) -> i64 {
    env.storage.live_threads(None, 100).expect("live").total
}

fn raw(env: &Env, id: &str, queue: &str, slug: &str, created_by: &str, parent: Option<&str>) {
    env.storage
        .queue_add(&NewQueuedStart {
            id: id.into(),
            queue: queue.into(),
            project: "p1".into(),
            slug: slug.into(),
            params: params(&[("slug", json!(slug))]),
            created_by: created_by.into(),
            parent: parent.map(str::to_string),
        })
        .expect("queue add");
}

fn child(env: &Env, id: &str, parent: &str) {
    env.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: id.into(),
            repo: None,
            dir: format!("/d/{id}"),
            task: "t".into(),
            created_by: "s1".into(),
            kind: None,
            parent: Some(parent.into()),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record child");
}

/// Specialists `acmeco-backend` (sessions `f1`, `f2`) and `acmeco-frontend`
/// (`g1`).
fn specialists(env: &Env) {
    env.storage.set_specialists([
        (BACKEND.to_string(), Vec::new()),
        (FRONTEND.to_string(), Vec::new()),
    ]);
    for (id, agent) in [("f1", BACKEND), ("f2", BACKEND), ("g1", FRONTEND)] {
        env.storage
            .begin_session(id, env.run_id, "claude", None, Some(agent), None, None)
            .expect("session");
    }
}

/// The chief's exchange pane, session `chief`.
fn chief(env: &Env) {
    env.storage
        .begin_session(
            "chief",
            env.run_id,
            "claude",
            Some(&PaneFields {
                agent_name: INTERLOCUTOR.into(),
                cwd: "/c".into(),
                thread: None,
            }),
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .expect("chief pane");
}

fn one_shot(env: &Env, id: &str, chain: &str, stack: &[&str]) {
    let stack: Vec<String> = stack.iter().map(|agent| agent.to_string()).collect();
    env.storage
        .begin_session(
            id,
            env.run_id,
            "claude",
            None,
            Some(INTERLOCUTOR),
            Some(chain),
            (!stack.is_empty()).then_some(stack.as_slice()),
        )
        .expect("one-shot");
}

fn owner_root(env: &Env, channel: &str, ts: &str) {
    env.storage
        .insert_slack_inbox(&SlackInboxRow {
            channel: channel.into(),
            ts: ts.into(),
            thread_ts: None,
            kind: SlackInboxKind::Chief,
            target: None,
            text: "Owner message".into(),
            state: SlackInboxState::Done,
            created_at: "2026-01-01T00:00:00.000Z".into(),
        })
        .expect("owner root");
}

/// Holds every pane start until the returned gate finishes.
fn gate(env: &Env) -> Done {
    let gate = Done::new();
    *env.panes.start_gate.borrow_mut() = Some(gate.clone());
    gate
}

fn spawn_pass(env: &Env) -> Done {
    let threads = Rc::clone(&env.threads);
    spawn_eager(async move {
        threads.queue_pass().await.expect("queue pass");
    })
}

#[test]
fn queues_a_start_and_starts_nothing() {
    run(async {
        let env = setup(vec![project()]);
        let reply = enqueue(&env, &owner(), "a", "night", &[])
            .await
            .expect("queue");
        let id = reply["queued"].as_str().expect("item id").to_string();
        assert_eq!(reply, json!({ "queued": id, "queue": "night", "ahead": 0 }));
        assert!(id.starts_with('q') && id.len() == 10, "{id}");
        let next = enqueue(&env, &owner(), "b", "night", &[])
            .await
            .expect("queue");
        assert_eq!(next["ahead"], json!(1));
        assert_eq!(live(&env), 0);
        assert!(env.panes.starts.borrow().is_empty());
        let first = item(&env, &id);
        assert_eq!(first.state, QueuedStartState::Queued);
        assert_eq!(first.created_by, "owner");
        assert_eq!(first.params.get("queue"), None);
        let listed = env.threads.queue_list().expect("list");
        let items = listed["items"].as_array().expect("items");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["id"], json!(id));
        assert_eq!(items[0]["state"], json!("queued"));
        assert!(!listed.to_string().contains("Fix the login"), "{listed}");
    });
}

#[test]
fn starts_a_queue_first_in_first_out_within_its_cap() {
    run(async {
        let env = setup(vec![project()]);
        raw(&env, "qzzzzzzzzz", "q", "first", "owner", None);
        raw(&env, "q000000000", "q", "second", "owner", None);
        pass(&env).await;
        assert_eq!(state(&env, "qzzzzzzzzz"), QueuedStartState::Started);
        assert_eq!(state(&env, "q000000000"), QueuedStartState::Queued);
        let first = thread_of(&env, "qzzzzzzzzz");
        assert_eq!(env.thread(&first).slug, "first");
        assert_eq!(env.thread(&first).state, ThreadState::Working);
        pass(&env).await;
        assert_eq!(state(&env, "q000000000"), QueuedStartState::Queued);
        assert_eq!(env.panes.starts.borrow().len(), 1);
        set(&env, &first, ThreadState::Sleeping);
        pass(&env).await;
        assert_eq!(state(&env, "q000000000"), QueuedStartState::Started);
        let third = queued(&env, &owner(), "third", "q").await;
        pass(&env).await;
        assert_eq!(state(&env, &third), QueuedStartState::Queued);
        assert_eq!(
            env.threads
                .queue_max(&owner(), Some(&json!({ "queue": "q", "max": 2 })))
                .expect("max"),
            json!({ "queue": "q", "max": 2 })
        );
        pass(&env).await;
        assert_eq!(state(&env, &third), QueuedStartState::Started);
        let fourth = queued(&env, &owner(), "fourth", "q").await;
        pass(&env).await;
        assert_eq!(state(&env, &fourth), QueuedStartState::Queued);
        assert_eq!(env.panes.starts.borrow().len(), 3);
    });
}

#[test]
fn holds_a_slot_while_its_thread_is_starting_working_or_blocked_only() {
    run(async {
        for (held, holds) in [
            (ThreadState::Starting, true),
            (ThreadState::Working, true),
            (ThreadState::Blocked, true),
            (ThreadState::Sleeping, false),
            (ThreadState::Resolved, false),
            (ThreadState::Failed, false),
        ] {
            let env = setup(vec![project()]);
            let first = queued(&env, &owner(), "a", "q").await;
            let second = queued(&env, &owner(), "b", "q").await;
            pass(&env).await;
            let label = format!("{held:?}");
            set(&env, &thread_of(&env, &first), held);
            pass(&env).await;
            assert_eq!(
                state(&env, &second),
                if holds {
                    QueuedStartState::Queued
                } else {
                    QueuedStartState::Started
                },
                "{label}"
            );
        }
    });
}

#[test]
fn a_held_queue_keeps_the_slot_until_its_thread_is_resolved_or_failed() {
    run(async {
        for (held, holds) in [
            (ThreadState::Starting, true),
            (ThreadState::Working, true),
            (ThreadState::Blocked, true),
            (ThreadState::Sleeping, true),
            (ThreadState::Resolved, false),
            (ThreadState::Failed, false),
        ] {
            let env = setup(vec![project()]);
            env.threads
                .queue_hold(&owner(), Some(&json!({ "queue": "q", "hold": true })))
                .expect("hold");
            let first = queued(&env, &owner(), "a", "q").await;
            let second = queued(&env, &owner(), "b", "q").await;
            pass(&env).await;
            let label = format!("{held:?}");
            set(&env, &thread_of(&env, &first), held);
            assert_eq!(
                env.storage.queue_busy("q").expect("busy"),
                i64::from(holds),
                "{label}"
            );
            let listed = env
                .storage
                .queue_items()
                .expect("items")
                .iter()
                .any(|item| item.id == first);
            assert_eq!(listed, holds, "{label}");
            pass(&env).await;
            assert_eq!(
                state(&env, &second),
                if holds {
                    QueuedStartState::Queued
                } else {
                    QueuedStartState::Started
                },
                "{label}"
            );
        }
    });
}

#[test]
fn a_held_slot_counts_once_while_its_thread_sleeps_and_wakes_and_frees_when_the_hold_is_off() {
    run(async {
        let env = setup(vec![project()]);
        env.threads
            .queue_hold(&owner(), Some(&json!({ "queue": "q", "hold": true })))
            .expect("hold");
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        pass(&env).await;
        let thread = thread_of(&env, &first);
        for next in [
            ThreadState::Sleeping,
            ThreadState::Working,
            ThreadState::Sleeping,
        ] {
            set(&env, &thread, next);
            assert_eq!(env.storage.queue_busy("q").expect("busy"), 1);
            pass(&env).await;
            assert_eq!(state(&env, &second), QueuedStartState::Queued);
        }
        assert_eq!(
            env.threads
                .queue_hold(&owner(), Some(&json!({ "queue": "q", "hold": false })))
                .expect("release"),
            json!({ "queue": "q", "hold": false })
        );
        assert_eq!(env.storage.queue_busy("q").expect("busy"), 0);
        pass(&env).await;
        assert_eq!(state(&env, &second), QueuedStartState::Started);
    });
}

#[test]
fn queues_for_whoever_may_start_and_lets_a_coordinator_at_eight_queue_a_ninth() {
    run(async {
        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let worker = direct(&env, &as_session("s1"), "c").await.expect("worker");
        for index in 0..7 {
            child(&env, &format!("tc{index}"), &lead);
        }
        let before = live(&env);
        assert_eq!(
            direct(&env, &as_session("s1"), "ninth").await,
            Err(format!(
                "thread start refused: thread {lead} already has 8 open threads; add --queue <name> to start it when one ends"
            ))
        );
        let ninth = queued(&env, &as_session("s1"), "ninth", "q").await;
        let recorded = item(&env, &ninth);
        assert_eq!(recorded.created_by, "s1");
        assert_eq!(recorded.parent.as_deref(), Some(lead.as_str()));
        assert_eq!(
            enqueue(&env, &as_session("s2"), "x", "q", &[]).await,
            Err(format!(
                "thread start refused: thread {worker} was started by thread {lead} and starts no thread; ask with `fleet question`"
            ))
        );
        assert_eq!(
            enqueue(&env, &Caller::Unknown { reason: "x".into() }, "x", "q", &[]).await,
            Err("thread start refused: cannot verify the caller".to_string())
        );
        assert_eq!(
            enqueue(&env, &as_session("nobody"), "x", "q", &[]).await,
            Err(format!(
                "thread start refused: only the owner or {INTERLOCUTOR} starts a thread; ask with `fleet question`"
            ))
        );
        set(&env, &lead, ThreadState::Sleeping);
        assert_eq!(
            enqueue(&env, &as_session("s1"), "later", "q", &[]).await,
            Err(format!(
                "thread start refused: thread {lead} is sleeping: only a working or blocked thread starts one; end your turn instead"
            ))
        );
        assert_eq!(live(&env), before);
        assert_eq!(env.storage.queue_items().expect("items").len(), 1);
    });
}

#[test]
fn starts_a_specialists_item_after_its_session_ended_and_was_pruned_past_its_age() {
    run(async {
        let env = setup(vec![project()]);
        specialists(&env);
        let id = queued(&env, &as_session("f1"), "spec", "q").await;
        env.end_session("f1", SessionOutcome::Gone);
        env.storage
            .prune(&iso_string(now_ms() + DAY_MS))
            .expect("prune");
        assert!(env.storage.session("f1").expect("read").is_some());
        pass(&env).await;
        assert_eq!(state(&env, &id), QueuedStartState::Started);
        let thread = env.thread(&thread_of(&env, &id));
        assert_eq!(thread.created_by, "f1");
        assert_eq!(thread.parent, None);
        assert_eq!(
            env.storage.specialist_of(&thread).expect("read"),
            Some(BACKEND.to_string())
        );
    });
}

#[test]
fn starts_a_coordinators_item_as_its_worker_while_it_sleeps_and_takes_no_starter_params() {
    run(async {
        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let id = queued(&env, &as_session("s1"), "w1", "q").await;
        set(&env, &lead, ThreadState::Sleeping);
        pass(&env).await;
        assert_eq!(state(&env, &id), QueuedStartState::Started);
        let thread = env.thread(&thread_of(&env, &id));
        assert_eq!(thread.parent.as_deref(), Some(lead.as_str()));
        assert_eq!(thread.created_by, "s1");
        for key in ["createdBy", "parent"] {
            assert_eq!(
                enqueue(&env, &owner(), "x", "q", &[(key, json!(lead))]).await,
                Err("thread-start takes only project, slug, task, repo, discussion, branch, pr, prRepo, model, effort, harness, profile, plan, implementProfile, queue and done".to_string()),
                "{key}"
            );
        }
    });
}

#[test]
fn cancels_a_workers_item_whose_coordinator_is_no_longer_at_work_and_goes_on() {
    run(async {
        for (coordinator, cancels) in [
            (ThreadState::Resolved, Some("resolved")),
            (ThreadState::Failed, Some("failed")),
            (ThreadState::Starting, Some("starting")),
            (ThreadState::Working, None),
            (ThreadState::Blocked, None),
            (ThreadState::Sleeping, None),
        ] {
            let env = setup(vec![project()]);
            let lead = direct(&env, &owner(), "lead").await.expect("lead");
            let worker = queued(&env, &as_session("s1"), "w", "q").await;
            let next = queued(&env, &owner(), "next", "q").await;
            set(&env, &lead, coordinator);
            pass(&env).await;
            let ended = item(&env, &worker);
            match cancels {
                Some(word) => {
                    assert_eq!(ended.state, QueuedStartState::Cancelled, "{word}");
                    assert_eq!(
                        ended.error,
                        Some(format!("coordinator {lead} is {word}")),
                        "{word}"
                    );
                    assert_eq!(ended.thread, None);
                    assert_eq!(state(&env, &next), QueuedStartState::Started, "{word}");
                }
                None => {
                    assert_eq!(ended.state, QueuedStartState::Started);
                    assert_eq!(
                        env.thread(&thread_of(&env, &worker)).parent.as_deref(),
                        Some(lead.as_str())
                    );
                    assert_eq!(state(&env, &next), QueuedStartState::Queued);
                }
            }
        }
    });
}

#[test]
fn cancels_an_item_whose_coordinator_is_gone_or_no_longer_top_level() {
    run(async {
        let env = setup(vec![project()]);
        raw(&env, "qgone00000", "q", "w1", "s1", Some("tgone00000"));
        env.record("ty", "p1");
        child(&env, "tx", "ty");
        set(&env, "tx", ThreadState::Working);
        raw(&env, "qnested000", "q", "w2", "sx", Some("tx"));
        let next = queued(&env, &owner(), "next", "q").await;
        pass(&env).await;
        let gone = item(&env, "qgone00000");
        assert_eq!(gone.state, QueuedStartState::Cancelled);
        assert_eq!(
            gone.error.as_deref(),
            Some("coordinator tgone00000 is gone")
        );
        let nested = item(&env, "qnested000");
        assert_eq!(nested.state, QueuedStartState::Cancelled);
        assert_eq!(
            nested.error.as_deref(),
            Some("thread tx no longer coordinates")
        );
        assert_eq!(state(&env, &next), QueuedStartState::Started);
    });
}

#[test]
fn cancels_a_workers_item_whose_coordinator_resolves_while_an_earlier_item_launches() {
    run(async {
        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let first = queued(&env, &owner(), "first", "a").await;
        let worker = queued(&env, &as_session("s1"), "w", "b").await;
        let gate = gate(&env);
        let done = spawn_pass(&env);
        assert!(!done.is_done());
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        set(&env, &lead, ThreadState::Resolved);
        gate.finish();
        done.wait().await;
        let ended = item(&env, &worker);
        assert_eq!(ended.state, QueuedStartState::Cancelled);
        assert_eq!(ended.error, Some(format!("coordinator {lead} is resolved")));
    });
}

#[test]
fn cancels_a_removed_specialists_item_and_starts_an_ended_chief_sessions_item() {
    run(async {
        let env = setup(vec![project()]);
        specialists(&env);
        chief(&env);
        let spec = queued(&env, &as_session("f1"), "spec", "q").await;
        let by_chief = queued(&env, &as_session("chief"), "chief-work", "q").await;
        env.end_session("chief", SessionOutcome::Ended);
        env.storage.set_specialists([]);
        pass(&env).await;
        let ended = item(&env, &spec);
        assert_eq!(ended.state, QueuedStartState::Cancelled);
        assert_eq!(
            ended.error,
            Some(format!("specialist {BACKEND} is no longer in the fleet"))
        );
        assert_eq!(ended.thread, None);
        assert_eq!(state(&env, &by_chief), QueuedStartState::Started);
        assert_eq!(env.thread(&thread_of(&env, &by_chief)).created_by, "chief");
    });
}

#[test]
fn holds_a_workers_item_while_its_coordinator_has_eight_open_workers() {
    run(async {
        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        for index in 0..8 {
            child(&env, &format!("tc{index}"), &lead);
        }
        let id = queued(&env, &as_session("s1"), "w", "q").await;
        pass(&env).await;
        pass(&env).await;
        assert_eq!(state(&env, &id), QueuedStartState::Queued);
        let waits = format!("queued start {id} waits");
        assert_eq!(
            env.log()
                .iter()
                .filter(|line| line.contains(&waits))
                .count(),
            1
        );
        set(&env, "tc0", ThreadState::Failed);
        pass(&env).await;
        assert_eq!(state(&env, &id), QueuedStartState::Started);
    });
}

#[test]
fn fails_an_item_whose_slug_went_live_and_starts_the_next_in_the_same_pass() {
    run(async {
        let env = setup(vec![project()]);
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        let holder = direct(&env, &owner(), "a").await.expect("direct");
        pass(&env).await;
        let failed = item(&env, &first);
        assert_eq!(failed.state, QueuedStartState::Failed);
        assert_eq!(
            failed.error,
            Some(format!(
                "thread start refused: p1/a is already a live thread ({holder}): start it under another slug"
            ))
        );
        assert_eq!(state(&env, &second), QueuedStartState::Started);
    });
}

#[test]
fn fails_an_item_whose_ticket_a_direct_start_took_and_starts_the_next() {
    run(async {
        let env = setup(vec![project_with(|spec| spec.linear = team("ENG"))]);
        let first = queued(&env, &owner(), "eng-1760-a", "q").await;
        let second = queued(&env, &owner(), "b2", "q").await;
        let holder = direct(&env, &owner(), "eng-1760-fix")
            .await
            .expect("direct");
        pass(&env).await;
        let failed = item(&env, &first);
        assert_eq!(failed.state, QueuedStartState::Failed);
        assert_eq!(
            failed.error,
            Some(format!(
                "thread start refused: ticket ENG-1760 is already on thread p1/eng-1760-fix ({holder}): ask it, hand it over or resolve it first"
            ))
        );
        assert_eq!(failed.thread, None);
        assert_eq!(state(&env, &second), QueuedStartState::Started);
        assert_eq!(live(&env), 2);
    });
}

#[test]
fn starts_nothing_while_paused_and_stops_at_a_pause_between_two_items() {
    run(async {
        let env = setup(vec![project()]);
        let first = queued(&env, &owner(), "a", "a").await;
        let second = queued(&env, &owner(), "b", "b").await;
        env.storage.set_paused(true).expect("pause");
        pass(&env).await;
        assert_eq!(state(&env, &first), QueuedStartState::Queued);
        assert_eq!(live(&env), 0);
        env.storage.set_paused(false).expect("resume");
        let gate = gate(&env);
        let done = spawn_pass(&env);
        assert!(!done.is_done());
        env.storage.set_paused(true).expect("pause");
        gate.finish();
        done.wait().await;
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        assert_eq!(live(&env), 1);
    });
}

#[test]
fn leaves_a_start_paused_after_its_insert_to_the_sweep() {
    run(async {
        let env = setup(vec![project()]);
        env.panes.start_with.set("paused");
        let id = queued(&env, &owner(), "a", "q").await;
        pass(&env).await;
        assert_eq!(state(&env, &id), QueuedStartState::Started);
        let thread = thread_of(&env, &id);
        assert_eq!(env.thread(&thread).state, ThreadState::Starting);
        env.panes.start_with.set("started");
        env.threads.sweep().await.expect("sweep");
        assert_eq!(env.thread(&thread).state, ThreadState::Working);
        assert_eq!(state(&env, &id), QueuedStartState::Started);
    });
}

#[test]
fn keeps_queued_items_across_a_reopened_database() {
    run(async {
        let env = setup(vec![project()]);
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        let env = reopened(env, vec![project()]);
        assert_eq!(state(&env, &first), QueuedStartState::Queued);
        pass(&env).await;
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        assert_eq!(env.panes.starts.borrow().len(), 1);
    });
}

#[test]
fn runs_one_pass_at_a_time() {
    run(async {
        let env = setup(vec![project()]);
        env.threads
            .queue_max(&owner(), Some(&json!({ "queue": "q", "max": 2 })))
            .expect("max");
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        let gate = gate(&env);
        let done = spawn_pass(&env);
        assert!(!done.is_done());
        assert!(spawn_pass(&env).is_done());
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        gate.finish();
        done.wait().await;
        assert_eq!(state(&env, &second), QueuedStartState::Started);
        assert_eq!(env.panes.starts.borrow().len(), 2);
    });
}

#[test]
fn runs_a_pass_again_after_one_ended_on_a_storage_error() {
    run(async {
        let env = setup(vec![project()]);
        let id = queued(&env, &owner(), "a", "q").await;
        let conn = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("open");
        conn.execute_batch("ALTER TABLE queue_caps RENAME TO queue_caps_gone")
            .expect("rename");
        let failed = env.threads.queue_pass().await;
        assert!(matches!(failed, Err(CallError::Storage(_))), "{failed:?}");
        assert_eq!(state(&env, &id), QueuedStartState::Queued);
        conn.execute_batch("ALTER TABLE queue_caps_gone RENAME TO queue_caps")
            .expect("rename back");
        pass(&env).await;
        assert_eq!(state(&env, &id), QueuedStartState::Started);
    });
}

#[test]
fn holds_the_slot_again_for_a_woken_thread_and_frees_it_for_a_failed_one_with_an_open_session() {
    run(async {
        let env = setup(vec![project()]);
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        pass(&env).await;
        let thread = thread_of(&env, &first);
        set(&env, &thread, ThreadState::Sleeping);
        set(&env, &thread, ThreadState::Working);
        pass(&env).await;
        assert_eq!(state(&env, &second), QueuedStartState::Queued);

        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let one = queued(&env, &as_session("s1"), "w1", "q").await;
        let two = queued(&env, &as_session("s1"), "w2", "q").await;
        pass(&env).await;
        let worker = env.thread(&thread_of(&env, &one));
        let session = worker.session_id.clone().expect("its session");
        set(&env, &worker.id, ThreadState::Failed);
        assert!(
            env.storage
                .session(&session)
                .expect("read")
                .expect("session")
                .ended_at
                .is_none()
        );
        assert_eq!(env.storage.open_children(&lead).expect("count"), 1);
        pass(&env).await;
        assert_eq!(state(&env, &two), QueuedStartState::Started);
        assert_eq!(env.storage.open_children(&lead).expect("count"), 2);
    });
}

#[test]
fn removes_a_queued_start_for_the_owner_the_chief_its_coordinator_and_its_specialist_only() {
    run(async {
        let env = setup(vec![project()]);
        specialists(&env);
        chief(&env);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        direct(&env, &as_session("s1"), "part")
            .await
            .expect("worker");
        let by_coordinator = queued(&env, &as_session("s1"), "w1", "q").await;
        let by_specialist = queued(&env, &as_session("f1"), "sp1", "q").await;
        let by_owner = queued(&env, &owner(), "o1", "q").await;
        let by_owner_too = queued(&env, &owner(), "o2", "q").await;
        let remove = |caller: Caller, id: &str| {
            env.threads
                .queue_remove(&caller, Some(&json!({ "id": id })))
                .map_err(|error| error.message().to_string())
        };
        let not_yours = |id: &str| {
            Err(format!(
                "queue remove refused: only the owner, {INTERLOCUTOR}, its coordinator or its specialist removes queued start {id}"
            ))
        };
        assert_eq!(
            remove(as_session("s1"), &by_specialist),
            not_yours(&by_specialist)
        );
        assert_eq!(
            remove(as_session("g1"), &by_specialist),
            not_yours(&by_specialist)
        );
        assert_eq!(
            remove(as_session("f1"), &by_coordinator),
            not_yours(&by_coordinator)
        );
        assert_eq!(remove(as_session("f1"), &by_owner), not_yours(&by_owner));
        assert_eq!(remove(as_session("s1"), &by_owner), not_yours(&by_owner));
        assert_eq!(
            remove(as_session("s2"), &by_coordinator),
            Err(format!(
                "queue remove refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread removes a queued start"
            ))
        );
        assert_eq!(
            remove(Caller::Unknown { reason: "x".into() }, &by_owner),
            Err("queue remove refused: cannot verify the caller".to_string())
        );
        for id in [&by_coordinator, &by_specialist, &by_owner, &by_owner_too] {
            assert_eq!(state(&env, id), QueuedStartState::Queued);
        }
        assert_eq!(
            remove(as_session("s1"), &by_coordinator),
            Ok(json!({ "removed": by_coordinator }))
        );
        assert_eq!(
            remove(as_session("f2"), &by_specialist),
            Ok(json!({ "removed": by_specialist }))
        );
        assert_eq!(
            remove(as_session("chief"), &by_owner),
            Ok(json!({ "removed": by_owner }))
        );
        assert_eq!(
            remove(owner(), &by_owner_too),
            Ok(json!({ "removed": by_owner_too }))
        );
        let removed = item(&env, &by_coordinator);
        assert_eq!(removed.state, QueuedStartState::Cancelled);
        assert_eq!(removed.error, Some(format!("removed by thread:{lead}")));
        assert_eq!(
            item(&env, &by_specialist).error,
            Some(format!("removed by specialist:{BACKEND}"))
        );
        assert_eq!(
            item(&env, &by_owner_too).error.as_deref(),
            Some("removed by owner")
        );
        assert_eq!(
            remove(owner(), &by_owner),
            Err(format!(
                "queue remove refused: queued start {by_owner} is cancelled"
            ))
        );
        let started = queued(&env, &owner(), "go", "r").await;
        pass(&env).await;
        assert_eq!(
            remove(owner(), &started),
            Err(format!(
                "queue remove refused: queued start {started} is started"
            ))
        );
        assert_eq!(
            remove(owner(), "qnope"),
            Err("unknown queued start qnope".to_string())
        );
    });
}

#[test]
fn sets_a_queue_cap_from_one_to_eight_for_exactly_who_may_start_a_thread() {
    run(async {
        let env = setup(vec![project()]);
        specialists(&env);
        chief(&env);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let worker = direct(&env, &as_session("s1"), "part")
            .await
            .expect("worker");
        one_shot(&env, "slack", "slack:D1:1.0", &[]);
        one_shot(&env, "decider", "decider", &[]);
        one_shot(&env, "asked", "slack:D1:3.0", &["alpha", INTERLOCUTOR]);
        owner_root(&env, "D1", "1.0");
        owner_root(&env, "D1", "3.0");
        let max = |caller: Caller, queue: &str, value: Value| {
            env.threads
                .queue_max(&caller, Some(&json!({ "queue": queue, "max": value })))
                .map_err(|error| error.message().to_string())
        };
        let cap = || env.storage.queue_cap("q").expect("cap");
        assert_eq!(cap(), 1);
        for (caller, value) in [
            (owner(), 2),
            (as_session("chief"), 3),
            (as_session("slack"), 4),
            (as_session("s1"), 5),
            (as_session("f1"), 6),
        ] {
            assert_eq!(
                max(caller, "q", json!(value)),
                Ok(json!({ "queue": "q", "max": value }))
            );
            assert_eq!(cap(), value);
        }
        let only = format!(
            "thread start refused: only the owner or {INTERLOCUTOR} starts a thread; ask with `fleet question`"
        );
        assert_eq!(max(as_session("decider"), "q", json!(2)), Err(only.clone()));
        assert_eq!(max(as_session("asked"), "q", json!(2)), Err(only));
        assert_eq!(
            max(as_session("s2"), "q", json!(2)),
            Err(format!(
                "thread start refused: thread {worker} was started by thread {lead} and starts no thread; ask with `fleet question`"
            ))
        );
        assert_eq!(
            max(Caller::Unknown { reason: "x".into() }, "q", json!(2)),
            Err("thread start refused: cannot verify the caller".to_string())
        );
        for value in [json!(0), json!(9), json!("2"), Value::Null] {
            assert_eq!(
                max(owner(), "q", value.clone()),
                Err("max must be an integer from 1 to 8".to_string()),
                "{value}"
            );
        }
        assert_eq!(max(owner(), "-x", json!(2)), Err(QUEUE_NAME.to_string()));
        assert_eq!(cap(), 6);
    });
}

#[test]
fn sets_a_queue_hold_on_or_off_for_whoever_may_start_without_touching_its_cap() {
    run(async {
        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let worker = direct(&env, &as_session("s1"), "part")
            .await
            .expect("worker");
        let hold = |caller: Caller, fields: Value| {
            env.threads
                .queue_hold(&caller, Some(&fields))
                .map_err(|error| error.message().to_string())
        };
        assert!(!env.storage.queue_hold("q").expect("hold"));
        assert_eq!(
            hold(owner(), json!({ "queue": "q", "hold": true })),
            Ok(json!({ "queue": "q", "hold": true }))
        );
        assert!(env.storage.queue_hold("q").expect("hold"));
        assert_eq!(env.storage.queue_cap("q").expect("cap"), 1);
        env.threads
            .queue_max(&owner(), Some(&json!({ "queue": "q", "max": 3 })))
            .expect("max");
        assert!(env.storage.queue_hold("q").expect("hold"));
        assert_eq!(
            hold(as_session("s1"), json!({ "queue": "q", "hold": false })),
            Ok(json!({ "queue": "q", "hold": false }))
        );
        assert!(!env.storage.queue_hold("q").expect("hold"));
        assert_eq!(env.storage.queue_cap("q").expect("cap"), 3);
        assert_eq!(
            hold(as_session("s2"), json!({ "queue": "q", "hold": true })),
            Err(format!(
                "thread start refused: thread {worker} was started by thread {lead} and starts no thread; ask with `fleet question`"
            ))
        );
        for value in [json!("on"), json!(1), Value::Null] {
            assert_eq!(
                hold(owner(), json!({ "queue": "q", "hold": value.clone() })),
                Err("hold must be true or false".to_string()),
                "{value}"
            );
        }
        assert_eq!(
            hold(owner(), json!({ "queue": "q" })),
            Err("hold must be true or false".to_string())
        );
        assert_eq!(
            hold(owner(), json!({ "queue": "-x", "hold": true })),
            Err(QUEUE_NAME.to_string())
        );
        assert_eq!(
            hold(owner(), json!({ "queue": "q", "hold": true, "max": 2 })),
            Err("queue-hold takes only queue and hold".to_string())
        );
        assert!(!env.storage.queue_hold("q").expect("hold"));
    });
}

#[test]
fn tells_a_coordinator_how_to_queue_a_worker() {
    let text = thread_handoff(
        &Placed {
            id: "t0123456789".into(),
            project: "p1".into(),
            slug: "fix-login".into(),
            dir: "/p/threads/t0123456789".into(),
            branch: None,
            base: None,
            task: "Fix the login.".into(),
            kind: ThreadKind::Thread,
            parent: None,
            harness: None,
            step: None,
            plan: false,
            relay: None,
            done_when: None,
        },
        "Be careful.",
        &json!({ "threads": [] }),
        &json!({ "project": [] }),
        "",
    );
    assert!(
        text.contains("Add `--queue <name>` to queue a worker instead of starting it now: fleet starts each queue's workers in order, one at a time unless `fleet queue max <name> <n>` allows more (8 at most), as yours, and `fleet queue` lists them."),
        "{text}"
    );
}

#[test]
fn refuses_at_queue_time_a_pr_a_bad_name_a_queued_or_live_slug_and_a_held_ticket() {
    run(async {
        let env = setup(vec![project_with(|spec| spec.linear = team("ENG"))]);
        assert_eq!(
            enqueue(&env, &owner(), "a", "q", &[("pr", json!(7))]).await,
            Err("--queue takes no --pr: a PR's thread starts now".to_string())
        );
        for name in ["-bad", "", "a b"] {
            assert_eq!(
                enqueue(&env, &owner(), "a", name, &[]).await,
                Err(QUEUE_NAME.to_string()),
                "{name}"
            );
        }
        let first = queued(&env, &owner(), "a", "q").await;
        assert_eq!(
            enqueue(&env, &owner(), "a", "other", &[]).await,
            Err(format!(
                "thread start refused: p1/a is already queued ({first})"
            ))
        );
        let holder = direct(&env, &owner(), "eng-1760").await.expect("direct");
        assert_eq!(
            enqueue(&env, &owner(), "eng-1760", "q", &[]).await,
            Err(format!(
                "thread start refused: p1/eng-1760 is already a live thread ({holder}): start it under another slug"
            ))
        );
        assert_eq!(
            enqueue(&env, &owner(), "eng-1760-fix", "q", &[]).await,
            Err(format!(
                "thread start refused: ticket ENG-1760 is already on thread p1/eng-1760 ({holder}): ask it, hand it over or resolve it first"
            ))
        );
        assert_eq!(env.storage.queue_items().expect("items").len(), 1);
        for n in 1..100 {
            raw(
                &env,
                &format!("qfill{n}"),
                "q",
                &format!("fill{n}"),
                "owner",
                None,
            );
        }
        assert_eq!(
            enqueue(&env, &owner(), "one-too-many", "q", &[]).await,
            Err("thread start refused: 100 starts are already queued; `fleet queue remove <id>` frees a place".to_string())
        );
        assert_eq!(env.storage.queue_waiting().expect("waiting").len(), 100);
    });
}

#[test]
fn starts_a_queued_start_at_the_end_of_a_sweep() {
    run(async {
        let env = setup(vec![project()]);
        let id = queued(&env, &owner(), "a", "q").await;
        assert_eq!(live(&env), 0);
        env.threads.sweep().await.expect("sweep");
        assert_eq!(state(&env, &id), QueuedStartState::Started);
        assert_eq!(live(&env), 1);
    });
}

#[test]
fn routes_a_plain_start_of_a_project_with_a_queue_to_that_queue() {
    run(async {
        let env = setup(vec![project_with(|spec| spec.queue = Some("boxes".into()))]);
        let reply = routed(&env, &[("slug", json!("a"))]).await.expect("queue");
        assert_eq!(reply["queue"], json!("boxes"));
        assert_eq!(
            state(&env, reply["queued"].as_str().expect("id")),
            QueuedStartState::Queued
        );
        assert_eq!(live(&env), 0);
        let named = routed(&env, &[("slug", json!("b")), ("queue", json!("night"))])
            .await
            .expect("queue");
        assert_eq!(named["queue"], json!("night"));
        let on_pr = routed(&env, &[("slug", json!("c")), ("pr", json!(7))])
            .await
            .expect_err("a PR start goes straight to start");
        assert!(!on_pr.contains("--queue"), "{on_pr}");
        assert_eq!(env.storage.queue_waiting().expect("waiting").len(), 2);
    });
}

#[test]
fn routes_null_fields_as_absent_and_leaves_pr_repo_and_unknown_projects_to_start() {
    run(async {
        let env = setup(vec![project_with(|spec| spec.queue = Some("boxes".into()))]);
        let nulls = routed(
            &env,
            &[
                ("slug", json!("a")),
                ("queue", Value::Null),
                ("pr", Value::Null),
            ],
        )
        .await
        .expect("queue");
        assert_eq!(nulls["queue"], json!("boxes"));
        let pr_repo = routed(&env, &[("slug", json!("b")), ("prRepo", json!("o/r"))])
            .await
            .expect_err("prRepo goes straight to start");
        assert!(!pr_repo.contains("--queue"), "{pr_repo}");
        let unknown = routed(&env, &[("slug", json!("c")), ("project", json!("nope"))])
            .await
            .expect_err("unknown project");
        assert!(unknown.contains("nope"), "{unknown}");
        assert_eq!(env.storage.queue_waiting().expect("waiting").len(), 1);
    });
}

#[test]
fn starts_a_plain_start_of_a_project_without_a_queue_now() {
    run(async {
        let env = setup(vec![project()]);
        let reply = routed(&env, &[("slug", json!("a"))]).await.expect("start");
        assert_eq!(reply.get("queued"), None);
        assert_eq!(live(&env), 1);
    });
}
