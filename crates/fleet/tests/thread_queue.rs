mod common;
#[path = "common/threads.rs"]
mod support;

use common::gh::{FakeGh, fake_gh};
use common::git_path;
use common::support::run;
use fleet::config::schema::{LinearMode, ProjectLinear};
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::git_turns;
use fleet::daemon::panes::{PaneRequest, PaneStartResult};
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::{Done, spawn_eager};
use fleet::daemon::threads::{Placed, ThreadDeps, ThreadError, ThreadStartResult, thread_handoff};
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewQueuedStart, NewThread, PaneFields, QueuedStart, QueuedStartState, Resolved, SessionOutcome,
    SlackInboxKind, SlackInboxRow, SlackInboxState, ThreadFields, ThreadKind, ThreadResolution,
    ThreadState,
};
use fleet::time::{iso_string, now_ms};
use serde_json::{Value, json};
use std::cell::Cell;
use std::fs;
use std::future::Future;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use support::{
    Env, Repos, as_session, git, keep_dir, owner, params, project, project_with, reopened, repos,
    setup, setup_with,
};

const BACKEND: &str = "acmeco-backend";
const FRONTEND: &str = "acmeco-frontend";
const DAY_MS: i64 = 24 * 60 * 60_000;
const QUEUE_NAME: &str = "queue must be a letter or digit, then up to 63 of [A-Za-z0-9._-]";

fn team(team: &str) -> Option<ProjectLinear> {
    Some(ProjectLinear {
        team: team.into(),
        mode: LinearMode::Live,
        ask: true,
        orders: false,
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

fn cap(env: &Env, queue: &str, max: i64) {
    env.threads
        .queue_max(&owner(), Some(&json!({ "queue": queue, "max": max })))
        .expect("max");
}

/// Holds every message to an agent until the returned gate finishes: the
/// starts stay in flight after their agent is up.
fn hold(env: &Env) -> Done {
    let hold = Done::new();
    *env.panes.hold.borrow_mut() = Some(hold.clone());
    hold
}

/// Runs `act` while the first start launches, before the pass looks at the
/// next item.
fn at_first_launch(env: &Env, act: impl Fn() + 'static) {
    let begun = Cell::new(false);
    *env.panes.start_hook.borrow_mut() = Some(Rc::new(move |_: &PaneRequest| {
        if !begun.replace(true) {
            act();
        }
        None
    }));
}

async fn soon<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .expect("in time")
}

/// Project `p1` on real repositories, its GitHub without any PR.
struct Place {
    env: Env,
    repos: Vec<Repos>,
    /// The clones of `repos`, then two other paths of the first one: a link to
    /// it and a worktree of it.
    paths: Vec<String>,
    /// Files here steer git: `refuse` fails one fetch as beside another start,
    /// `block` holds every command, `slow` a fetch that has read origin,
    /// `asking-slowly` a cleanup that has, `adding-slowly` a `worktree add`,
    /// `checking-slowly` one look for a local branch until `checking` is gone.
    /// `break` fails one `worktree add` after its work. It writes each command to `calls` and
    /// makes `overlap` when two fetches, or two commands that change the
    /// worktrees, run at once. A `worktree add` on a branch named `broken`
    /// fails after its work.
    control: String,
    _gh: FakeGh,
}

fn place(count: usize) -> Place {
    place_with(count, |_| {})
}

fn place_with(count: usize, extra: impl FnOnce(&mut ThreadDeps)) -> Place {
    let repos: Vec<Repos> = (0..count).map(|_| repos()).collect();
    let gh = fake_gh();
    let control = keep_dir();
    let program = format!("{control}/git");
    fs::write(
        &program,
        format!(
            r#"#!/bin/sh
echo "$*" >> '{control}/calls'
while [ -e '{control}/block' ]; do sleep 0.02; done
case " $* " in
*" fetch "*)
	if rm '{control}/refuse' 2>/dev/null; then
		echo "error: cannot lock ref 'refs/remotes/origin/main': is at a but expected b" >&2
		exit 1
	fi
	mkdir '{control}/fetching' || touch '{control}/overlap'
	'{git}' "$@"
	code=$?
	while [ -e '{control}/slow' ]; do sleep 0.02; done
	rmdir '{control}/fetching'
	exit $code
	;;
*" ls-remote "*)
	'{git}' "$@"
	code=$?
	touch '{control}/asked'
	while [ -e '{control}/asking-slowly' ]; do sleep 0.02; done
	exit $code
	;;
*" rev-parse --verify --quiet refs/heads/"*)
	if mv '{control}/checking-slowly' '{control}/checking' 2>/dev/null; then
		while [ -e '{control}/checking' ]; do sleep 0.02; done
	fi
	;;
*" worktree add "* | *" worktree remove "* | *" branch -D "*)
	mkdir '{control}/changing' || touch '{control}/overlap'
	sleep 0.1
	'{git}' "$@"
	code=$?
	case "$*" in
	*" worktree add "*)
		while [ -e '{control}/adding-slowly' ]; do sleep 0.02; done
		case "$*" in *broken*) code=1 ;; esac
		rm '{control}/break' 2>/dev/null && code=1
		;;
	esac
	rmdir '{control}/changing'
	exit $code
	;;
esac
exec '{git}' "$@"
"#,
            git = git_path()
        ),
    )
    .expect("write git");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).expect("chmod");
    let (link, linked) = (format!("{control}/link"), format!("{control}/linked"));
    symlink(&repos[0].clone, &link).expect("link");
    git(
        &repos[0].clone,
        &["worktree", "add", "--quiet", "--detach", &linked],
    );
    let mut paths: Vec<String> = repos.iter().map(|repo| repo.clone.clone()).collect();
    paths.extend([link, linked]);
    let spec = project_with(|spec| {
        spec.repos = paths.clone();
        spec.linear = team("ENG");
    });
    let binary = gh.binary.to_string_lossy().into_owned();
    let env = setup_with(vec![spec], |deps| {
        deps.gh = Some(binary);
        deps.git = program;
        extra(deps);
    });
    Place {
        env,
        repos,
        paths,
        control,
        _gh: gh,
    }
}

impl Place {
    fn control(&self, name: &str) -> String {
        format!("{}/{name}", self.control)
    }

    async fn until(&self, name: &str) {
        soon(async {
            while !Path::new(&self.control(name)).exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }

    /// Waits until `count` starts are in the fetch of `main`, the one that runs
    /// it included. Each has then chosen its fetch: `run` polls all of them and
    /// this on one thread, and `fetch` awaits nothing between the clone that
    /// `wanting` counts and its first poll of `last`.
    async fn until_wanting(&self, count: usize) {
        soon(async {
            while git_turns::wanting(&self.paths[0], "main") < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }

    fn calls(&self) -> usize {
        let calls = fs::read_to_string(self.control("calls")).unwrap_or_default();
        calls.lines().count()
    }
}

/// Starts `slug` on `branch` of the first repository beside the queues.
fn direct_on(
    place: &Place,
    slug: &str,
    branch: &str,
) -> tokio::task::JoinHandle<Result<ThreadStartResult, ThreadError>> {
    let asked = params(&[
        ("slug", json!(slug)),
        ("branch", json!(branch)),
        ("repo", json!(place.paths[0])),
    ]);
    let threads = Rc::clone(&place.env.threads);
    tokio::task::spawn_local(async move { threads.start(&owner(), Some(&asked)).await })
}

/// Queues `slug`, also the id of its item, on `branch` of `paths[repo]`.
fn branch_item(place: &Place, slug: &str, queue: &str, branch: &str, repo: usize) {
    place
        .env
        .storage
        .queue_add(&NewQueuedStart {
            id: slug.into(),
            queue: queue.into(),
            project: "p1".into(),
            slug: slug.into(),
            params: params(&[
                ("slug", json!(slug)),
                ("branch", json!(branch)),
                ("repo", json!(place.paths[repo])),
            ]),
            created_by: "owner".into(),
            parent: None,
        })
        .expect("queue add");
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
                "thread start refused: thread {worker} was started by thread {lead} and starts no thread"
            ))
        );
        assert_eq!(
            enqueue(&env, &Caller::Unknown { reason: "x".into() }, "x", "q", &[]).await,
            Err("thread start refused: cannot verify the caller".to_string())
        );
        assert_eq!(
            enqueue(&env, &as_session("nobody"), "x", "q", &[]).await,
            Err(format!(
                "thread start refused: only the owner or {INTERLOCUTOR} starts a thread"
            ))
        );
        set(&env, &lead, ThreadState::Sleeping);
        assert_eq!(
            enqueue(&env, &as_session("s1"), "later", "q", &[]).await,
            Err(format!("thread start refused: thread {lead} is sleeping"))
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
        let (storage, parent) = (Rc::clone(&env.storage), lead.clone());
        at_first_launch(&env, move || {
            let resolved = ThreadFields::default();
            storage
                .set_thread_state(&parent, ThreadState::Resolved, &resolved)
                .expect("resolve");
        });
        let hold = hold(&env);
        let done = spawn_pass(&env);
        assert!(!done.is_done());
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        hold.finish();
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
                "thread start refused: p1/a is already a live thread ({holder})"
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
        let storage = Rc::clone(&env.storage);
        at_first_launch(&env, move || storage.set_paused(true).expect("pause"));
        let hold = hold(&env);
        let done = spawn_pass(&env);
        assert!(!done.is_done());
        hold.finish();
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
fn starts_what_fits_side_by_side_oldest_first_in_every_queue() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "a", 2);
        cap(&env, "b", 8);
        let mut items = Vec::new();
        for (slug, queue) in [
            ("a1", "a"),
            ("a2", "a"),
            ("a3", "a"),
            ("b1", "b"),
            ("b2", "b"),
        ] {
            items.push(queued(&env, &owner(), slug, queue).await);
        }
        let gate = gate(&env);
        let done = spawn_pass(&env);
        let begun = |id: &String| state(&env, id) == QueuedStartState::Started;
        assert_eq!(
            items.iter().map(begun).collect::<Vec<_>>(),
            [true, true, false, true, true]
        );
        assert!(!done.is_done());
        gate.finish();
        done.wait().await;
        assert_eq!(state(&env, &items[2]), QueuedStartState::Queued);
        assert_eq!(env.panes.starts.borrow().len(), 4);
        for id in items.iter().filter(|id| begun(id)) {
            assert_eq!(env.thread(&thread_of(&env, id)).state, ThreadState::Working);
        }
    });
}

#[test]
fn never_passes_the_cap_nor_starts_an_item_twice_when_passes_overlap() {
    run(async {
        let place = place(1);
        cap(&place.env, "q", 2);
        for n in 1..=5 {
            branch_item(
                &place,
                &format!("i{n}"),
                "q",
                &format!("feat/app-{n}-topic"),
                n % 3,
            );
        }
        let env = &place.env;
        let gate = gate(env);
        let block = format!("{}/block", place.control);
        fs::write(&block, "").expect("block git");
        let passes = [spawn_pass(env), spawn_pass(env), spawn_pass(env)];
        tokio::time::sleep(Duration::from_millis(300)).await;
        let calls = fs::read_to_string(format!("{}/calls", place.control)).expect("calls");
        assert_eq!(calls.lines().count(), 1, "{calls}");
        fs::remove_file(&block).expect("free git");
        let started = async |count: i64| {
            while live(env) < count {
                assert!(env.storage.queue_busy("q").expect("busy") <= 2);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        soon(started(2)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(live(env), 2);
        assert_eq!(state(env, "i2"), QueuedStartState::Started);
        assert_eq!(state(env, "i3"), QueuedStartState::Queued);
        gate.finish();
        for pass in passes {
            soon(pass.wait()).await;
        }
        assert_eq!(live(env), 2);
        assert_eq!(env.panes.starts.borrow().len(), 2);
        assert_eq!(*env.fatal.borrow(), Vec::<String>::new());
    });
}

#[test]
fn counts_the_starts_in_flight_against_the_eight_open_workers() {
    run(async {
        let env = setup(vec![project()]);
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        for index in 0..6 {
            child(&env, &format!("tc{index}"), &lead);
        }
        cap(&env, "q", 8);
        let mut items = Vec::new();
        for n in 0..4 {
            items.push(queued(&env, &as_session("s1"), &format!("w{n}"), "q").await);
        }
        let gate = gate(&env);
        let done = spawn_pass(&env);
        assert_eq!(env.storage.open_children(&lead).expect("count"), 8);
        gate.finish();
        done.wait().await;
        assert_eq!(env.storage.open_children(&lead).expect("count"), 8);
        assert_eq!(state(&env, &items[1]), QueuedStartState::Started);
        assert_eq!(state(&env, &items[2]), QueuedStartState::Queued);
    });
}

#[test]
fn a_hung_start_holds_neither_the_next_pass_nor_a_later_item() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "q", 2);
        let hung = queued(&env, &owner(), "hung", "q").await;
        let gate = gate(&env);
        let first = spawn_pass(&env);
        assert_eq!(state(&env, &hung), QueuedStartState::Started);
        *env.panes.start_gate.borrow_mut() = None;
        let later = queued(&env, &owner(), "later", "q").await;
        let other = queued(&env, &owner(), "other", "r").await;
        soon(spawn_pass(&env).wait()).await;
        for id in [&later, &other] {
            assert_eq!(env.thread(&thread_of(&env, id)).state, ThreadState::Working);
        }
        assert!(!first.is_done());
        assert_eq!(env.panes.starts.borrow().len(), 2);
        gate.finish();
        first.wait().await;
        assert_eq!(env.panes.starts.borrow().len(), 3);
        assert_eq!(live(&env), 3);
    });
}

#[test]
fn a_failed_start_gives_its_slot_to_the_next_item_and_leaves_the_others() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "q", 2);
        let failing = queued(&env, &owner(), "failing", "q").await;
        let beside = queued(&env, &owner(), "beside", "q").await;
        let next = queued(&env, &owner(), "next", "q").await;
        let gate = gate(&env);
        let done = spawn_pass(&env);
        let failed = thread_of(&env, &failing);
        let name = failed.clone();
        *env.panes.start_hook.borrow_mut() = Some(Rc::new(move |request: &PaneRequest| {
            (request.name == name).then(|| PaneStartResult::Failed {
                error: "no agent".into(),
            })
        }));
        assert_eq!(state(&env, &next), QueuedStartState::Queued);
        gate.finish();
        soon(done.wait()).await;
        assert_eq!(env.thread(&failed).state, ThreadState::Failed);
        assert_eq!(state(&env, &failing), QueuedStartState::Started);
        for id in [&beside, &next] {
            assert_eq!(env.thread(&thread_of(&env, id)).state, ThreadState::Working);
        }
    });
}

#[test]
fn respects_an_item_removed_and_a_cap_lowered_while_another_starts() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "q", 3);
        let first = queued(&env, &owner(), "a", "q").await;
        let removed = queued(&env, &owner(), "b", "q").await;
        let second = queued(&env, &owner(), "c", "q").await;
        let third = queued(&env, &owner(), "d", "q").await;
        let (threads, id) = (Rc::clone(&env.threads), removed.clone());
        at_first_launch(&env, move || {
            threads
                .queue_remove(&owner(), Some(&json!({ "id": id })))
                .expect("remove");
            threads
                .queue_max(&owner(), Some(&json!({ "queue": "q", "max": 2 })))
                .expect("max");
        });
        let hold = hold(&env);
        let done = spawn_pass(&env);
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        assert_eq!(state(&env, &removed), QueuedStartState::Cancelled);
        assert_eq!(state(&env, &second), QueuedStartState::Started);
        assert_eq!(state(&env, &third), QueuedStartState::Queued);
        hold.finish();
        done.wait().await;
        assert_eq!(live(&env), 2);
    });
}

#[test]
fn a_stop_starts_nothing_more_and_waits_for_the_starts_in_flight() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "q", 2);
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        let third = queued(&env, &owner(), "c", "q").await;
        let gate = gate(&env);
        env.threads.sweep().await.expect("sweep");
        for id in [&first, &second] {
            assert_eq!(state(&env, id), QueuedStartState::Started);
        }
        env.stopping.set(true);
        let threads = Rc::clone(&env.threads);
        let stopped = spawn_eager(async move { threads.stop().await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!stopped.is_done());
        assert!(env.panes.starts.borrow().is_empty());
        gate.finish();
        soon(stopped.wait()).await;
        assert_eq!(env.panes.starts.borrow().len(), 2);
        assert_eq!(state(&env, &third), QueuedStartState::Queued);
    });
}

#[test]
fn a_halt_between_two_items_leaves_the_second_queued() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "q", 2);
        let first = queued(&env, &owner(), "a", "q").await;
        let second = queued(&env, &owner(), "b", "q").await;
        let stopping = Rc::clone(&env.stopping);
        at_first_launch(&env, move || stopping.set(true));
        pass(&env).await;
        assert_eq!(state(&env, &first), QueuedStartState::Started);
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        assert_eq!(live(&env), 1);
    });
}

#[test]
fn reports_a_storage_error_of_a_start_in_flight() {
    run(async {
        let env = setup(vec![project()]);
        queued(&env, &owner(), "a", "q").await;
        let gate = gate(&env);
        let done = spawn_pass(&env);
        let conn = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("open");
        conn.execute_batch("ALTER TABLE sessions RENAME TO sessions_gone")
            .expect("rename");
        assert!(env.fatal.borrow().is_empty());
        gate.finish();
        soon(done.wait()).await;
        assert_eq!(env.fatal.borrow().len(), 1, "{:?}", env.fatal.borrow());
    });
}

#[test]
fn a_restart_in_the_middle_starts_no_item_again() {
    run(async {
        let env = setup(vec![project()]);
        cap(&env, "q", 2);
        let mut items = Vec::new();
        for slug in ["a", "b", "c"] {
            items.push(queued(&env, &owner(), slug, "q").await);
        }
        gate(&env);
        spawn_pass(&env);
        let threads = [thread_of(&env, &items[0]), thread_of(&env, &items[1])];
        *env.panes.start_gate.borrow_mut() = None;
        let restarted = (env.restart)(&|_| {});
        restarted.queue_pass().await.expect("queue pass");
        assert!(env.panes.starts.borrow().is_empty());
        assert_eq!(live(&env), 2);
        assert_eq!(state(&env, &items[2]), QueuedStartState::Queued);
        restarted.sweep().await.expect("sweep");
        assert_eq!(env.panes.start_names(), threads);
        assert_eq!(live(&env), 2);
    });
}

#[test]
fn refuses_the_second_item_of_a_branch_by_name_and_starts_another_repo_beside_it() {
    run(async {
        let place = place(2);
        cap(&place.env, "q", 5);
        branch_item(&place, "first", "q", "feat/app-1-same", 0);
        for (slug, path) in [("second", 0), ("link", 2), ("linked", 3)] {
            branch_item(&place, slug, "q", "feat/app-1-same", path);
        }
        branch_item(&place, "elsewhere", "r", "feat/app-1-same", 1);
        let env = &place.env;
        let gate = gate(env);
        let done = spawn_pass(env);
        soon(async {
            while live(env) < 2 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        assert_eq!(state(env, "elsewhere"), QueuedStartState::Started);
        gate.finish();
        soon(done.wait()).await;
        let holder = thread_of(env, "first");
        for slug in ["second", "link", "linked"] {
            let refused = item(env, slug);
            assert_eq!(refused.state, QueuedStartState::Failed);
            assert_eq!(refused.thread, None);
            let error = refused.error.expect("a reason");
            assert!(
                error.starts_with(&format!(
                    "branch feat/app-1-same is checked out by thread p1/first ({holder})"
                )),
                "{error}"
            );
        }
    });
}

#[test]
fn waits_for_a_start_in_flight_on_its_branch_direct_or_behind_two_hundred_items() {
    run(async {
        let place = place(1);
        let env = &place.env;
        cap(env, "z", 2);
        for n in 0..=200 {
            let slug = format!("n{n}");
            branch_item(&place, &slug, "a", &format!("feat/app-{n}-topic"), 0);
        }
        branch_item(&place, "first", "z", "feat/app-900-same", 0);
        branch_item(&place, "second", "z", "feat/app-900-same", 0);
        branch_item(&place, "third", "y", "feat/app-901-same", 1);
        let slow = format!("{}/slow", place.control);
        fs::write(&slow, "").expect("hold the fetch");
        let direct = direct_on(&place, "direct", "feat/app-901-same");
        soon(async {
            while live(env) < 1 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        let done = spawn_pass(env);
        soon(async {
            while live(env) < 3 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(state(env, "first"), QueuedStartState::Started);
        assert_eq!(state(env, "second"), QueuedStartState::Queued);
        assert_eq!(state(env, "third"), QueuedStartState::Queued);
        env.storage.set_paused(true).expect("pause");
        fs::remove_file(&slow).expect("free the fetch");
        soon(done.wait()).await;
        let _ = soon(direct).await.expect("no panic");
        assert_eq!(state(env, "second"), QueuedStartState::Queued);
        assert_eq!(state(env, "third"), QueuedStartState::Queued);
    });
}

#[test]
fn waits_for_a_start_in_flight_on_its_ticket_and_starts_when_that_one_fails() {
    run(async {
        for fails in [true, false] {
            let env = setup(vec![project_with(|spec| spec.linear = team("ENG"))]);
            cap(&env, "q", 2);
            let first = queued(&env, &owner(), "eng-12-api", "q").await;
            let second = queued(&env, &owner(), "eng-12-web", "q").await;
            let gate = gate(&env);
            let done = spawn_pass(&env);
            let holder = thread_of(&env, &first);
            assert_eq!(state(&env, &second), QueuedStartState::Queued);
            let name = holder.clone();
            *env.panes.start_hook.borrow_mut() = Some(Rc::new(move |request: &PaneRequest| {
                (fails && request.name == name).then(|| PaneStartResult::Failed {
                    error: "no agent".into(),
                })
            }));
            gate.finish();
            soon(done.wait()).await;
            let second = item(&env, &second);
            if fails {
                assert_eq!(second.state, QueuedStartState::Started);
                continue;
            }
            assert_eq!(second.state, QueuedStartState::Failed);
            assert_eq!(
                second.error,
                Some(format!(
                    "thread start refused: ticket ENG-12 is already on thread p1/eng-12-api ({holder}): ask it, hand it over or resolve it first"
                ))
            );
        }
    });
}

#[test]
fn changes_the_worktrees_of_one_repository_one_at_a_time() {
    run(async {
        let place = place(1);
        cap(&place.env, "q", 8);
        branch_item(&place, "bad", "q", "feat/app-9-broken", 0);
        for n in 0..4 {
            branch_item(
                &place,
                &format!("n{n}"),
                "q",
                &format!("feat/app-{n}-topic"),
                n % 3,
            );
        }
        soon(pass(&place.env)).await;
        let bad = place.env.thread(&thread_of(&place.env, "bad"));
        assert_eq!(bad.state, ThreadState::Failed);
        assert!(!Path::new(&bad.dir).exists());
        let branches = git(&place.repos[0].clone, &["branch", "--list", "*broken"]);
        assert_eq!(branches, "");
        for n in 0..4 {
            let thread = place.env.thread(&thread_of(&place.env, &format!("n{n}")));
            assert_eq!(thread.state, ThreadState::Working, "{:?}", thread.error);
        }
        assert!(!Path::new(&format!("{}/overlap", place.control)).exists());
    });
}

#[test]
fn keeps_a_reclaimed_worktree_written_or_resolved_while_it_waits_for_another_start() {
    run(async {
        for (slug, branch) in [("new", "feat/app-1-old"), ("old", "feat/app-2-new")] {
            for meanwhile in ["nothing", "written", "resolved"] {
                let place = place(1);
                let env = &place.env;
                cap(env, "q", 8);
                branch_item(&place, "old", "q", "feat/app-1-old", 0);
                soon(pass(env)).await;
                let old = env.thread(&thread_of(env, "old"));
                for session in env.storage.thread_sessions(&old.id).expect("sessions") {
                    env.end_session(&session.id, SessionOutcome::Ended);
                }
                env.storage
                    .resolve_thread(
                        &old.id,
                        &Resolved {
                            resolution: ThreadResolution::Owner,
                            head: None,
                            kept: Some("worktree kept: handoff note missing or unreadable".into()),
                        },
                    )
                    .expect("resolve")
                    .expect("resolved");

                let slow = format!("{}/adding-slowly", place.control);
                fs::write(&slow, "").expect("hold the add");
                branch_item(&place, "busy", "q", "feat/app-3-busy", 0);
                let first = spawn_pass(env);
                soon(async {
                    while !Path::new(&format!("{}/changing", place.control)).exists() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await;
                let second = direct_on(&place, slug, branch);
                tokio::time::sleep(Duration::from_millis(800)).await;
                let file = format!("{}/work", old.dir);
                let mut resolving = None;
                match meanwhile {
                    "written" => fs::write(&file, "mine").expect("write in the old worktree"),
                    "resolved" => {
                        fs::write(place.control("asking-slowly"), "").expect("hold origin");
                        let threads = Rc::clone(&env.threads);
                        let id = json!({"id": old.id, "noReport": true});
                        resolving = Some(tokio::task::spawn_local(async move {
                            threads.resolve(Some(&id)).await
                        }));
                        place.until("asked").await;
                    }
                    _ => assert!(Path::new(&old.dir).exists()),
                }
                fs::remove_file(&slow).expect("free the add");
                soon(first.wait()).await;
                let second = soon(second).await.expect("no panic");

                let busy = env.thread(&thread_of(env, "busy"));
                assert_eq!(busy.state, ThreadState::Working, "{:?}", busy.error);
                assert!(!Path::new(&format!("{}/overlap", place.control)).exists());
                if let Some(resolving) = resolving {
                    fs::remove_file(place.control("asking-slowly")).expect("free origin");
                    let _ = soon(resolving).await.expect("no panic");
                }
                if meanwhile != "nothing" {
                    assert!(second.is_err(), "{meanwhile}");
                    assert!(Path::new(&old.dir).exists(), "{meanwhile}");
                    assert_eq!(Path::new(&file).exists(), meanwhile == "written");
                } else {
                    let new = env.thread(&second.expect("started").thread);
                    assert_eq!(new.state, ThreadState::Working, "{:?}", new.error);
                    assert!(!Path::new(&old.dir).exists());
                }
            }
        }
    });
}

#[test]
fn a_cleanup_asks_origin_beside_a_start_and_keeps_what_changed_meanwhile() {
    run(async {
        for change in ["nothing", "file", "commit"] {
            for waits in ["for origin", "for its turn"] {
                let label = format!("{change} while it waits {waits}");
                let place = place(1);
                let env = &place.env;
                cap(env, "q", 8);
                branch_item(&place, "old", "q", "feat/app-1-old", 0);
                soon(pass(env)).await;
                let old = env.thread(&thread_of(env, "old"));
                fs::write(format!("{}.handoff.md", old.dir), "Left: nothing.").expect("note");
                let id = json!({"id": old.id, "noReport": true});
                let threads = Rc::clone(&env.threads);
                let resolve = async move { threads.resolve(Some(&id)).await };
                let act = || match change {
                    "file" => fs::write(format!("{}/work", old.dir), "mine").expect("write"),
                    "commit" => {
                        git(
                            &old.dir,
                            &["commit", "--quiet", "--allow-empty", "-m", "more"],
                        );
                    }
                    _ => {}
                };
                branch_item(&place, "new", "q", "feat/app-2-new", 0);
                let resolved = if waits == "for origin" {
                    fs::write(place.control("asking-slowly"), "").expect("hold origin");
                    let resolving = tokio::task::spawn_local(resolve);
                    place.until("asked").await;
                    soon(pass(env)).await;
                    act();
                    fs::remove_file(place.control("asking-slowly")).expect("free origin");
                    soon(resolving).await
                } else {
                    fs::write(place.control("adding-slowly"), "").expect("hold the add");
                    let starting = spawn_pass(env);
                    place.until("changing").await;
                    let resolving = tokio::task::spawn_local(resolve);
                    place.until("asked").await;
                    let mut calls = 0;
                    while calls != place.calls() {
                        calls = place.calls();
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                    assert!(Path::new(&old.dir).exists(), "{label}");
                    act();
                    fs::remove_file(place.control("adding-slowly")).expect("free the add");
                    soon(starting.wait()).await;
                    soon(resolving).await
                };
                let kept = resolved.expect("no panic").expect("resolved").kept;
                let new = env.thread(&thread_of(env, "new"));
                assert_eq!(new.state, ThreadState::Working, "{label}: {:?}", new.error);
                assert!(!Path::new(&place.control("overlap")).exists(), "{label}");
                let wanted = match (change, waits) {
                    ("nothing", _) => None,
                    ("file", "for origin") => Some("worktree kept: uncommitted changes"),
                    _ => Some("worktree kept: worktree changed during cleanup"),
                };
                assert_eq!(kept.as_deref(), wanted, "{label}");
                assert_eq!(Path::new(&old.dir).exists(), wanted.is_some(), "{label}");
            }
        }
    });
}

#[test]
fn keeps_an_item_queued_when_a_direct_start_takes_its_branch_or_ticket_during_its_checks() {
    run(async {
        for (branch, slug, taken) in [
            ("feat/app-1-same", "item", "is checked out by thread"),
            (
                "feat/eng-5-item",
                "eng-5-item",
                "ticket ENG-5 is already on thread",
            ),
        ] {
            for holder in ["fails", "works", "worked before the recheck"] {
                let label = format!("{branch}: the holder {holder}");
                let place = place(1);
                let env = &place.env;
                cap(env, "q", 2);
                branch_item(&place, slug, "q", branch, 0);
                branch_item(&place, "behind", "q", "feat/app-2-behind", 0);
                fs::write(place.control("checking-slowly"), "").expect("hold the checks");
                let first = spawn_pass(env);
                place.until("checking").await;
                fs::write(place.control("slow"), "").expect("hold the fetch");
                let direct = direct_on(&place, "eng-5-direct", &branch.replace("item", "direct"));
                place.until("fetching").await;
                assert_eq!(live(env), 1, "{label}");
                if holder == "fails" {
                    fs::write(place.control("break"), "").expect("break its add");
                }
                let holding = if holder == "worked before the recheck" {
                    fs::remove_file(place.control("slow")).expect("free the fetch");
                    soon(direct).await.expect("no panic").expect("started");
                    fs::remove_file(place.control("checking")).expect("free the checks");
                    None
                } else {
                    fs::remove_file(place.control("checking")).expect("free the checks");
                    soon(first.wait()).await;
                    let calls = place.calls();
                    for _ in 0..3 {
                        soon(pass(env)).await;
                    }
                    assert_eq!(place.calls(), calls, "{label}");
                    for waits in [slug, "behind"] {
                        assert_eq!(state(env, waits), QueuedStartState::Queued, "{label}");
                    }
                    Some(direct)
                };
                if let Some(direct) = holding {
                    fs::remove_file(place.control("slow")).expect("free the fetch");
                    let ended = soon(direct).await.expect("no panic");
                    assert_eq!(ended.is_err(), holder == "fails", "{label}");
                }
                soon(first.wait()).await;
                soon(pass(env)).await;
                assert_eq!(state(env, "behind"), QueuedStartState::Started, "{label}");
                let ended = item(env, slug);
                if holder == "fails" {
                    assert_eq!(ended.state, QueuedStartState::Started, "{label}");
                    let thread = env.thread(&thread_of(env, slug));
                    assert_eq!(thread.state, ThreadState::Working, "{label}");
                } else {
                    assert_eq!(ended.state, QueuedStartState::Failed, "{label}");
                    let error = ended.error.unwrap_or_default();
                    assert!(
                        error.contains(taken) && error.contains("p1/eng-5-direct"),
                        "{label}: {error}"
                    );
                }
            }
        }
    });
}

#[test]
fn starts_of_one_repository_share_the_fetch_that_begins_after_they_ask() {
    run(async {
        let place = place(1);
        let env = &place.env;
        cap(env, "q", 8);
        let slow = format!("{}/slow", place.control);
        let fetches = || {
            let calls = fs::read_to_string(format!("{}/calls", place.control)).unwrap_or_default();
            calls
                .lines()
                .filter(|line| line.contains(" fetch "))
                .count()
        };
        fs::write(&slow, "").expect("hold the fetch");
        branch_item(&place, "a", "q", "feat/app-9-topic", 0);
        let first = spawn_pass(env);
        soon(async {
            while fetches() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let newest = place.repos[0].commit("two");
        for n in 0..5 {
            branch_item(
                &place,
                &format!("n{n}"),
                "q",
                &format!("feat/app-{n}-topic"),
                n % 3,
            );
        }
        let rest = spawn_pass(env);
        place.until_wanting(6).await;
        assert_eq!(fetches(), 1);
        fs::remove_file(&slow).expect("free the fetch");
        soon(first.wait()).await;
        soon(rest.wait()).await;
        assert_eq!(fetches(), 2);
        for n in 0..5 {
            let thread = env.thread(&thread_of(env, &format!("n{n}")));
            assert_eq!(git(&thread.dir, &["rev-parse", "HEAD"]), newest);
        }
        assert!(!Path::new(&format!("{}/overlap", place.control)).exists());
    });
}

#[test]
fn a_stop_waits_for_one_fetch_whatever_the_starts_that_want_it() {
    run(async {
        let place = place(1);
        let env = &place.env;
        cap(env, "q", 8);
        fs::write(place.control("slow"), "").expect("hold the fetch");
        branch_item(&place, "n0", "q", "feat/app-0-topic", 0);
        spawn_pass(env);
        place.until("fetching").await;
        for n in 1..4 {
            let branch = format!("feat/app-{n}-topic");
            branch_item(&place, &format!("n{n}"), "q", &branch, 0);
        }
        spawn_pass(env);
        place.until_wanting(4).await;
        env.stopping.set(true);
        let threads = Rc::clone(&env.threads);
        let stopped = spawn_eager(async move { threads.stop().await });
        fs::remove_file(place.control("slow")).expect("free the fetch");
        soon(stopped.wait()).await;
        let calls = fs::read_to_string(place.control("calls")).expect("calls");
        let fetches = calls.lines().filter(|line| line.contains(" fetch "));
        assert_eq!(fetches.count(), 1);
        for n in 0..4 {
            let thread = env.thread(&thread_of(env, &format!("n{n}")));
            assert!(thread.prepared_at.is_some(), "{:?}", thread.error);
        }
    });
}

#[test]
fn takes_the_newest_base_when_git_refuses_a_fetch_beside_another() {
    run(async {
        let place = place(1);
        let newest = place.repos[0].commit("two");
        let refuse = format!("{}/refuse", place.control);
        fs::write(&refuse, "").expect("refuse one fetch");
        branch_item(&place, "a", "q", "feat/app-1-a", 0);
        pass(&place.env).await;
        assert!(!Path::new(&refuse).exists());
        let thread = place.env.thread(&thread_of(&place.env, "a"));
        assert_eq!(git(&thread.dir, &["rev-parse", "HEAD"]), newest);
        let log = place.env.log();
        assert!(
            !log.iter().any(|line| line.contains("cannot fetch")),
            "{log:?}"
        );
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
        let only =
            format!("thread start refused: only the owner or {INTERLOCUTOR} starts a thread");
        assert_eq!(max(as_session("decider"), "q", json!(2)), Err(only.clone()));
        assert_eq!(max(as_session("asked"), "q", json!(2)), Err(only));
        assert_eq!(
            max(as_session("s2"), "q", json!(2)),
            Err(format!(
                "thread start refused: thread {worker} was started by thread {lead} and starts no thread"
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
                "thread start refused: thread {worker} was started by thread {lead} and starts no thread"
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
            order: None,
            line: Vec::new(),
            alone: false,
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
                "thread start refused: p1/eng-1760 is already a live thread ({holder})"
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

/// `env` with its loops running and a sweep that comes only once, at once.
async fn begun(env: Env) -> Env {
    env.threads.begin();
    tokio::time::sleep(Duration::from_millis(50)).await;
    env
}

fn no_sweep(deps: &mut ThreadDeps) {
    deps.sweep_ms = Some(3_600_000);
    deps.pr_sweep_ms = Some(3_600_000);
}

async fn until_started(env: &Env, id: &str) {
    soon(async {
        while state(env, id) == QueuedStartState::Queued {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(state(env, id), QueuedStartState::Started);
}

#[test]
fn starts_without_a_sweep_what_is_queued_on_a_free_slot_or_gets_a_freed_one() {
    run(async {
        let env = begun(setup_with(vec![project()], no_sweep)).await;
        let first = queued(&env, &owner(), "a", "q").await;
        until_started(&env, &first).await;
        let second = queued(&env, &owner(), "b", "q").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        env.threads
            .resolve(Some(
                &json!({ "id": thread_of(&env, &first), "noReport": true }),
            ))
            .await
            .expect("resolve");
        until_started(&env, &second).await;
        let third = queued(&env, &owner(), "c", "q").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(&env, &third), QueuedStartState::Queued);
        cap(&env, "q", 2);
        until_started(&env, &third).await;
        env.threads.stop().await;
        raw(&env, "last", "r", "d", "owner", None);
        cap(&env, "r", 2);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(&env, "last"), QueuedStartState::Queued);
    });
}

#[test]
fn starts_without_a_sweep_what_a_released_hold_or_a_failed_worker_frees() {
    run(async {
        let env = begun(setup_with(vec![project()], no_sweep)).await;
        let lead = direct(&env, &owner(), "lead").await.expect("lead");
        let hold = |hold: bool| {
            env.threads
                .queue_hold(&owner(), Some(&json!({ "queue": "q", "hold": hold })))
                .expect("hold");
        };
        hold(true);
        let first = queued(&env, &owner(), "a", "q").await;
        until_started(&env, &first).await;
        set(&env, &thread_of(&env, &first), ThreadState::Sleeping);
        let second = queued(&env, &owner(), "b", "q").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        hold(false);
        until_started(&env, &second).await;

        for index in 0..7 {
            child(&env, &format!("tc{index}"), &lead);
        }
        let gate = gate(&env);
        let threads = Rc::clone(&env.threads);
        let eighth = spawn_eager(async move {
            let asked = params(&[("slug", json!("eighth"))]);
            threads
                .start(&as_session("s1"), Some(&asked))
                .await
                .expect_err("no agent");
        });
        let worker = queued(&env, &as_session("s1"), "w", "w").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(&env, &worker), QueuedStartState::Queued);
        env.panes.start_with.set("failed");
        gate.finish();
        soon(eighth.wait()).await;
        until_started(&env, &worker).await;
    });
}

#[test]
fn starts_without_a_sweep_what_a_thread_put_to_sleep_frees() {
    run(async {
        let env = begun(setup_with(vec![project()], no_sweep)).await;
        let first = queued(&env, &owner(), "a", "q").await;
        until_started(&env, &first).await;
        let second = queued(&env, &owner(), "b", "q").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(&env, &second), QueuedStartState::Queued);
        let asleep = env
            .threads
            .sleep_owner(Some(&json!({ "id": thread_of(&env, &first) })))
            .await
            .expect("sleep");
        assert_eq!(asleep["state"], "sleeping");
        until_started(&env, &second).await;
    });
}

#[test]
fn loses_no_wake_while_a_pass_admits_a_start() {
    run(async {
        let place = place_with(1, no_sweep);
        let env = &place.env;
        env.threads.begin();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let gate = gate(env);
        let block = format!("{}/block", place.control);
        fs::write(&block, "").expect("block git");
        branch_item(&place, "a", "a", "feat/app-1-a", 0);
        env.threads
            .queue_max(&owner(), Some(&json!({ "queue": "a", "max": 1 })))
            .expect("wake a pass");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(env, "a"), QueuedStartState::Queued);
        let repo = [("repo", json!(place.paths[0]))];
        let reply = enqueue(env, &owner(), "later", "b", &repo).await;
        let later = reply.expect("queue")["queued"]
            .as_str()
            .expect("item id")
            .to_string();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(state(env, &later), QueuedStartState::Queued);
        fs::remove_file(&block).expect("free git");
        until_started(env, "a").await;
        until_started(env, &later).await;
        assert!(env.panes.starts.borrow().is_empty());
        gate.finish();
    });
}
