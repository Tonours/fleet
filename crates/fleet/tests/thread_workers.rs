mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::config::schema::{HarnessKind, ProjectSpec, Rules};
use fleet::daemon::routing::steer;
use fleet::daemon::tasks::Done;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, PrState, QuestionFrom, Resolved, SessionEnd,
    SessionOutcome, ThreadFields, ThreadPr, ThreadResolution, ThreadState, WakeRuleName,
};
use serde_json::json;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use support::{Env, IDLE, PI_EDITOR, WORKING, project_with, setup_with};

fn make(rules: Rules, harness: &str) -> Env {
    make_after(rules, harness, 0)
}

fn make_after(rules: Rules, harness: &str, sleep_after_ms: u64) -> Env {
    let env = setup_with(
        vec![project_with(|spec: &mut ProjectSpec| {
            spec.rules = Rules {
                question_answered: rules.question_answered.or(Some(false)),
                ..rules
            };
            spec.thread_harness.kind = HarnessKind::Claude;
        })],
        |deps| deps.sleep_after_ms = Some(sleep_after_ms),
    );
    env.panes.start_with.set("paused");
    for (id, slug, parent) in [
        ("p", "lead", None),
        ("c", "login", Some("p")),
        ("d", "signup", Some("p")),
    ] {
        add(&env, harness, id, slug, parent);
    }
    let empty = if harness == "pi" { PI_EDITOR } else { "❯" };
    env.panes.set_screen("sp", empty);
    env.panes.set_screen("se", empty);
    env.panes.set_state("sp", IDLE);
    env.panes.set_state("sc", WORKING);
    env.panes.set_state("sd", WORKING);
    env
}

fn add(env: &Env, harness: &str, id: &str, slug: &str, parent: Option<&str>) {
    let dir = format!("{}/threads/{id}", env.dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    env.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: slug.into(),
            repo: None,
            dir: dir.clone(),
            task: "Do it.".into(),
            created_by: "owner".into(),
            kind: None,
            parent: parent.map(str::to_string),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record");
    env.storage.prepare_thread(id, None).expect("prepare");
    let session = format!("s{id}");
    env.storage
        .begin_session(
            &session,
            env.run_id,
            harness,
            Some(&PaneFields {
                agent_name: id.into(),
                cwd: dir,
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
                session_id: Some(session),
                error: None,
            },
        )
        .expect("working");
}

fn update(lines: &[&str]) -> String {
    let mut all = vec!["fleet: worker update".to_string()];
    all.extend(lines.iter().map(|line| format!("- {line}")));
    all.push("Read them in `fleet context p1`; do not poll their panes.".into());
    all.join("\n")
}

fn pr(waiting: Option<&str>) -> ThreadPr {
    ThreadPr {
        number: 7,
        url: "https://github.com/o/r/pull/7".into(),
        state: PrState::Open,
        waiting: waiting.map(str::to_string),
    }
}

fn set_pr(env: &Env, id: &str, waiting: Option<&str>) {
    env.storage
        .set_thread_pr(id, Some(&pr(waiting)))
        .expect("set pr");
}

fn texts(env: &Env) -> Vec<String> {
    env.panes
        .prompts
        .borrow()
        .iter()
        .map(|prompt| prompt.text.clone())
        .collect()
}

fn last(env: &Env) -> String {
    texts(env).last().cloned().unwrap_or_default()
}

fn count(env: &Env) -> usize {
    env.panes.prompts.borrow().len()
}

fn gone(env: &Env, session: &str) {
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

// it: tells the parent a worker's question is for it when the worker handed it over, before an earlier one for the owner
#[test]
fn tells_the_parent_a_workers_question_is_for_it_when_the_worker_handed_it_over() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        t.storage
            .set_thread_state("c", ThreadState::Blocked, &ThreadFields::default())
            .expect("block");
        let ask = |id: &str, text: &str, coordinator: bool| {
            t.storage
                .ask_question(
                    &NewQuestion {
                        id: id.into(),
                        from: QuestionFrom::Thread("c".into()),
                        project: Some("p1".into()),
                        chain: "c1".into(),
                        digest: id.into(),
                        session_id: Some("sc".into()),
                        text: text.into(),
                        options: Vec::new(),
                        created_at: fleet::time::iso_string(fleet::time::now_ms()),
                    },
                    coordinator,
                    false,
                )
                .expect("question");
        };
        ask("q0", "Deploy to staging?", false);
        ask("q1", "Which login provider?", true);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(
            last(&t),
            update(&["login: question q1 for you \"Which login provider?\""])
        );
    });
}

// it: seeds each child silently, then tells its parent each change once, batched, and nothing for an unchanged sweep
#[test]
fn seeds_each_child_silently_then_tells_its_parent_each_change_once_batched() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 0);
        t.storage
            .set_thread_state("c", ThreadState::Blocked, &ThreadFields::default())
            .expect("block");
        t.storage
            .record_question(&NewQuestion {
                id: "q1".into(),
                from: QuestionFrom::Thread("c".into()),
                project: Some("p1".into()),
                chain: "c1".into(),
                digest: "d1".into(),
                session_id: Some("sc".into()),
                text: "Which login provider?".into(),
                options: Vec::new(),
                created_at: fleet::time::iso_string(fleet::time::now_ms()),
            })
            .expect("question");
        set_pr(&t, "d", Some("checks running"));
        t.threads.sweep().await.expect("sweep");
        let prompts = t.panes.prompts.borrow().clone();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].id, "sp");
        assert_eq!(prompts[0].text, update(&["signup: PR #7 checks running"]));
        assert_eq!(t.log(), vec!["thread p told: d"]);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
        set_pr(&t, "d", Some("awaiting review"));
        t.storage
            .set_thread_ready("d", Some("abc123"))
            .expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["signup: PR #7 ready for review"]));
        t.panes.set_state("sd", IDLE);
        t.storage.set_thread_pr("d", None).expect("pr");
        t.storage.set_thread_ready("d", None).expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["signup: idle in its pane"]));
        t.panes.set_state("sd", WORKING);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 3);
        t.storage
            .set_thread_state(
                "d",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("tests broke".into()),
                },
            )
            .expect("fail");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["signup: failed: tests broke"]));
    });
}

// it: tells a child's first state unless it is plain working, and keeps going when a parent's pane cannot be read
#[test]
fn tells_a_childs_first_state_unless_it_is_plain_working_and_keeps_going_when_a_pane_cannot_be_read()
 {
    run(async {
        let t = make(Rules::default(), "claude");
        add(&t, "claude", "e", "reset", Some("p"));
        t.panes.set_state("se", IDLE);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["reset: idle in its pane"])]);
        t.panes
            .state_map
            .borrow_mut()
            .insert("sp".into(), Err("boom".into()));
        set_pr(&t, "c", Some("draft"));
        t.threads.sweep().await.expect("sweep");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread p: worker update waits: cannot read the pane state: boom")
        );
        t.panes.set_state("sp", IDLE);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["login: PR #7 draft"]));
    });
}

// it: tells nothing after a restart for changes already told
#[test]
fn tells_nothing_after_a_restart_for_changes_already_told() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        set_pr(&t, "c", Some("draft"));
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
        (t.restart)(&|_| {}).sweep().await.expect("sweep");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
    });
}

// it: waits while the parent works or while its input box holds a draft, and types into a harness whose box it cannot read
#[test]
fn waits_while_the_parent_works_or_its_input_box_holds_a_draft() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        set_pr(&t, "c", Some("draft"));
        t.panes.set_state("sp", WORKING);
        t.threads.sweep().await.expect("sweep");
        t.panes.set_state("sp", IDLE);
        t.panes.set_screen("sp", "❯ half a thought");
        t.threads.sweep().await.expect("sweep");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 0);
        assert_eq!(
            t.log(),
            vec!["thread p: worker update waits: the input box is not empty"]
        );
        t.panes.set_screen("sp", "❯");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["login: PR #7 draft"])]);
        let pi = make(Rules::default(), "pi");
        pi.threads.sweep().await.expect("sweep");
        set_pr(&pi, "c", Some("draft"));
        pi.panes
            .set_screen("sp", "────\n \x1b[0mhalf\x1b[7m \x1b[0m\n────");
        pi.threads.sweep().await.expect("sweep");
        assert_eq!(count(&pi), 0);
        pi.panes.set_screen("sp", PI_EDITOR);
        pi.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&pi), vec![update(&["login: PR #7 draft"])]);
    });
}

// it: wakes a sleeping parent with one worker wake per change, again when a state comes back, and records none with the rule off
#[test]
fn wakes_a_sleeping_parent_with_one_worker_wake_per_change() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        gone(&t, "sp");
        t.storage
            .set_thread_state("p", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        let wakes = |env: &Env| -> Vec<(String, String)> {
            env.storage
                .pending_wakes("p")
                .expect("wakes")
                .iter()
                .map(|wake| (wake.rule.as_str().to_string(), wake.event.clone()))
                .collect()
        };
        let worker = |event: &str| ("worker".to_string(), event.to_string());
        set_pr(&t, "c", Some("draft"));
        t.threads.sweep().await.expect("sweep");
        assert_eq!(wakes(&t), vec![worker("login: PR #7 draft")]);
        set_pr(&t, "c", Some("checks running"));
        t.threads.sweep().await.expect("sweep");
        set_pr(&t, "c", Some("draft"));
        t.threads.sweep().await.expect("sweep");
        assert_eq!(wakes(&t), vec![worker("login: PR #7 draft")]);
        let off = make(
            Rules {
                worker: Some(false),
                ..Rules::default()
            },
            "claude",
        );
        off.threads.sweep().await.expect("sweep");
        gone(&off, "sp");
        off.storage
            .set_thread_state("p", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        set_pr(&off, "c", Some("draft"));
        off.threads.sweep().await.expect("sweep");
        assert!(off.storage.pending_wakes("p").expect("wakes").is_empty());
        assert_eq!(
            off.storage
                .thread("c")
                .expect("read")
                .expect("c")
                .reported
                .as_deref(),
            Some("working||7:OPEN||")
        );
    });
}

// it: tells a worker is idle only once its pane has been restful for the delay
#[test]
fn tells_a_worker_is_idle_only_once_restful_for_the_delay() {
    run(async {
        let t = make_after(Rules::default(), "claude", 150);
        t.threads.sweep().await.expect("sweep");
        t.panes.set_state("sd", IDLE);
        t.threads.sweep().await.expect("sweep");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 0);
        tokio::time::sleep(Duration::from_millis(200)).await;
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["signup: idle in its pane"])]);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
    });
}

// it: tells an idle worker once per session and head, however often its pane flaps
#[test]
fn tells_an_idle_worker_once_per_session_and_head_however_often_its_pane_flaps() {
    run(async {
        let t = make_after(Rules::default(), "claude", 100);
        let dir = t.storage.thread("d").expect("read").expect("d").dir;
        support::git(&dir, &["init", "--quiet"]);
        support::git(&dir, &["commit", "--quiet", "--allow-empty", "-m", "one"]);
        let rest = || async {
            t.panes.set_state("sd", WORKING);
            t.threads.sweep().await.expect("sweep");
            t.panes.set_state("sd", IDLE);
            t.threads.sweep().await.expect("sweep");
            tokio::time::sleep(Duration::from_millis(150)).await;
            t.threads.sweep().await.expect("sweep");
        };
        rest().await;
        assert_eq!(texts(&t), vec![update(&["signup: idle in its pane"])]);
        for _ in 0..3 {
            rest().await;
        }
        assert_eq!(count(&t), 1);
        for state in [ThreadState::Blocked, ThreadState::Working] {
            t.storage
                .set_thread_state(
                    "d",
                    state,
                    &ThreadFields {
                        session_id: Some("sd".into()),
                        error: None,
                    },
                )
                .expect("state");
            t.threads.sweep().await.expect("sweep");
        }
        rest().await;
        assert_eq!(count(&t), 1);
        support::git(&dir, &["commit", "--quiet", "--allow-empty", "-m", "two"]);
        rest().await;
        assert_eq!(count(&t), 2);
    });
}

// it: restarts the idle clock when the worker works between two idle reads
#[test]
fn restarts_the_idle_clock_when_the_worker_works_between_two_idle_reads() {
    run(async {
        let t = make_after(Rules::default(), "claude", 250);
        t.threads.sweep().await.expect("sweep");
        t.panes.set_state("sd", IDLE);
        t.threads.sweep().await.expect("sweep");
        tokio::time::sleep(Duration::from_millis(150)).await;
        t.panes.set_state("sd", WORKING);
        t.threads.sweep().await.expect("sweep");
        t.panes.set_state("sd", IDLE);
        t.threads.sweep().await.expect("sweep");
        tokio::time::sleep(Duration::from_millis(150)).await;
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 0);
        tokio::time::sleep(Duration::from_millis(150)).await;
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["signup: idle in its pane"])]);
    });
}

// it: debounces a worker that has no branch and no PR
#[test]
fn debounces_a_worker_without_a_branch() {
    run(async {
        let t = make_after(Rules::default(), "claude", 150);
        t.threads.sweep().await.expect("sweep");
        assert!(
            t.storage
                .thread("c")
                .expect("thread")
                .expect("c")
                .branch
                .is_none()
        );
        t.panes.set_state("sc", IDLE);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 0);
        tokio::time::sleep(Duration::from_millis(200)).await;
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["login: idle in its pane"])]);
    });
}

fn ask(env: &Env, id: &str, coordinator: bool) {
    env.storage
        .ask_question(
            &NewQuestion {
                id: id.into(),
                from: QuestionFrom::Thread("c".into()),
                project: Some("p1".into()),
                chain: id.into(),
                digest: id.into(),
                session_id: Some("sc".into()),
                text: "Which?".into(),
                options: Vec::new(),
                created_at: fleet::time::iso_string(fleet::time::now_ms()),
            },
            coordinator,
            false,
        )
        .expect("question");
}

// it: tells nothing for a CI transition, a sleep and back, a question for the owner, or idle with an open PR
#[test]
fn tells_nothing_that_the_coordinator_cannot_act_on() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        set_pr(&t, "c", Some("checks running"));
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["login: PR #7 checks running"])]);
        for waiting in ["checks failed", "awaiting review"] {
            set_pr(&t, "c", Some(waiting));
            t.threads.sweep().await.expect("sweep");
        }
        for state in [ThreadState::Sleeping, ThreadState::Working] {
            if state == ThreadState::Working {
                // The sleep ended the pane session; a wake brings a live one back.
                assert!(
                    t.storage
                        .session("sc")
                        .expect("read")
                        .expect("sc")
                        .ended_at
                        .is_some()
                );
                rusqlite::Connection::open(format!("{}/fleet.sqlite", t.dir))
                    .expect("open")
                    .execute("UPDATE sessions SET ended_at = NULL WHERE id = 'sc'", [])
                    .expect("reopen");
            }
            t.storage
                .set_thread_state("c", state, &ThreadFields::default())
                .expect("state");
            t.threads.sweep().await.expect("sweep");
        }
        t.panes.set_state("sc", IDLE);
        t.threads.sweep().await.expect("sweep");
        t.panes.set_state("sc", WORKING);
        t.threads.sweep().await.expect("sweep");
        ask(&t, "q1", false);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
        let sleeper = make(Rules::default(), "claude");
        sleeper.threads.sweep().await.expect("sweep");
        sleeper
            .storage
            .set_thread_state("d", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        sleeper.threads.sweep().await.expect("sweep");
        assert_eq!(count(&sleeper), 0);
    });
}

// it: tells one update for idle with no PR, a question for the coordinator, a PR opened, ready, merged or closed, failed and resolved
#[test]
fn tells_one_update_for_each_actionable_change() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        t.panes.set_state("sc", IDLE);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["login: idle in its pane"]));
        t.panes.set_state("sc", WORKING);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 1);
        ask(&t, "q1", true);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["login: question q1 for you \"Which?\""]));
        assert_eq!(count(&t), 2);
        set_pr(&t, "c", Some("checks running"));
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 3);
        t.storage.set_thread_ready("c", Some("abc")).expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert!(last(&t).contains("PR #7 ready for review"), "{}", last(&t));
        assert_eq!(count(&t), 4);
        for (state, word) in [(PrState::Merged, "merged"), (PrState::Closed, "closed")] {
            let mut done = pr(None);
            done.state = state;
            t.storage.set_thread_pr("c", Some(&done)).expect("pr");
            t.threads.sweep().await.expect("sweep");
            assert!(last(&t).contains(&format!("PR #7 {word}")), "{}", last(&t));
        }
        assert_eq!(count(&t), 6);
        t.storage
            .set_thread_state(
                "c",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("boom".into()),
                },
            )
            .expect("fail");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 7);
        t.storage
            .resolve_thread(
                "d",
                &Resolved {
                    resolution: ThreadResolution::Merged,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(last(&t), update(&["signup: resolved (merged)"]));
        assert_eq!(count(&t), 8);
    });
}

// it: tells a worker's PR ready once per head, and nothing when it only stops being ready
#[test]
fn tells_a_ready_pr_once_per_head_and_nothing_when_it_stops_being_ready() {
    run(async {
        let t = make(Rules::default(), "claude");
        t.threads.sweep().await.expect("sweep");
        set_pr(&t, "c", Some("checks running"));
        t.threads.sweep().await.expect("sweep");
        t.storage.set_thread_ready("c", Some("abc")).expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t).len(), 2);
        for waiting in ["checks running", "changes requested"] {
            set_pr(&t, "c", Some(waiting));
            t.storage.set_thread_ready("c", None).expect("not ready");
            t.threads.sweep().await.expect("sweep");
        }
        t.storage.set_thread_ready("c", Some("abc")).expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 2);
        t.storage.set_thread_ready("c", Some("def")).expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert!(last(&t).contains("PR #7 ready for review"), "{}", last(&t));
        assert_eq!(count(&t), 3);
        t.storage.set_thread_ready("c", None).expect("not ready");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 3);
        let mut other = pr(Some("checks running"));
        other.number = 8;
        t.storage.set_thread_pr("c", Some(&other)).expect("pr");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(count(&t), 4);
        t.storage.set_thread_ready("c", Some("def")).expect("ready");
        t.threads.sweep().await.expect("sweep");
        assert!(last(&t).contains("PR #8 ready for review"), "{}", last(&t));
        assert_eq!(count(&t), 5);
        let mut merged = other;
        merged.state = PrState::Merged;
        t.storage.set_thread_pr("c", Some(&merged)).expect("pr");
        t.threads.sweep().await.expect("sweep");
        assert!(last(&t).contains("PR #8 merged"), "{}", last(&t));
        assert_eq!(count(&t), 6);
    });
}

#[test]
fn a_coordinator_steered_while_the_pass_reads_its_pane_does_not_sleep() {
    run(async {
        let rules = Rules {
            question_answered: Some(true),
            ..Rules::default()
        };
        let t = make(rules, "claude");
        let gate = Done::new();
        *t.panes.hold.borrow_mut() = Some(gate.clone());
        let steered = Rc::new(Cell::new(false));
        let (threads, storage, seen) = (
            Rc::clone(&t.threads),
            Rc::clone(&t.storage),
            Rc::clone(&steered),
        );
        *t.panes.state_hook.borrow_mut() = Some(Rc::new(move |id| {
            let first = id == "sp" && !seen.replace(true);
            if first {
                let params = json!({"id": "p", "request": "Turn left"});
                steer(&storage, &Caller::Owner, Some(&params)).expect("steer");
                threads.steered("p");
            }
            Box::pin(async move {
                if first {
                    turns().await;
                }
                None
            })
        }));
        t.threads.sweep().await.expect("sweep");
        assert!(steered.get(), "the pass read the pane");
        assert_eq!(count(&t), 1, "the steer is still being typed");
        assert!(t.panes.ends.borrow().is_empty());
        t.threads.steered("p");
        turns().await;
        assert_eq!(count(&t), 1, "{:?}", texts(&t));
        gate.finish();
        turns().await;
        assert_eq!(count(&t), 1, "{:?}", texts(&t));
        assert_eq!(t.thread("p").state, ThreadState::Working);
    });
}

async fn turns() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

#[test]
fn sleeps_an_idle_coordinator_with_a_live_worker_and_wakes_it_on_a_worker_change() {
    run(async {
        let rules = Rules {
            question_answered: Some(true),
            ..Rules::default()
        };
        let t = make(rules, "claude");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(t.thread("p").state, ThreadState::Sleeping);
        assert_eq!(*t.panes.ends.borrow(), vec!["sp"]);
        assert!(
            t.log()
                .contains(&"thread p sleeping: waits on its workers".to_string())
        );
        assert_eq!(t.thread("c").state, ThreadState::Working);
        t.panes.set_state("sc", IDLE);
        t.threads.sweep().await.expect("sweep");
        let wakes = t.storage.pending_wakes("p").expect("wakes");
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].rule, WakeRuleName::Worker);
        assert_eq!(texts(&t), Vec::<String>::new());
    });
}

#[test]
fn keeps_a_coordinator_awake_while_busy_without_its_wakes_without_a_live_worker_or_with_a_workers_question()
 {
    run(async {
        let busy = make(
            Rules {
                question_answered: Some(true),
                ..Rules::default()
            },
            "claude",
        );
        busy.panes.set_state("sp", WORKING);
        busy.threads.sweep().await.expect("sweep");
        assert_eq!(busy.thread("p").state, ThreadState::Working);

        let unwakeable = make(Rules::default(), "claude");
        unwakeable.threads.sweep().await.expect("sweep");
        assert_eq!(unwakeable.thread("p").state, ThreadState::Working);

        let alone = make(
            Rules {
                question_answered: Some(true),
                ..Rules::default()
            },
            "claude",
        );
        for child in ["c", "d"] {
            alone
                .storage
                .set_thread_state(child, ThreadState::Failed, &ThreadFields::default())
                .expect("fail");
        }
        alone.threads.sweep().await.expect("sweep");
        assert_eq!(alone.thread("p").state, ThreadState::Working);
        assert!(alone.panes.ends.borrow().is_empty());

        let asked = make(
            Rules {
                question_answered: Some(true),
                ..Rules::default()
            },
            "claude",
        );
        ask(&asked, "q1", true);
        asked.threads.sweep().await.expect("sweep");
        asked.threads.sweep().await.expect("sweep");
        assert_eq!(asked.thread("p").state, ThreadState::Working);
        assert!(asked.panes.ends.borrow().is_empty());
    });
}

// it: tells a coordinator its idle worker stopped on a usage limit, with the reset, even after it reported the worker idle at the same head
#[test]
fn tells_a_worker_stopped_on_a_usage_limit_until_its_reset() {
    run(async {
        let t = make(Rules::default(), "claude");
        add(&t, "claude", "e", "reset", Some("p"));
        t.panes.set_state("se", IDLE);
        t.threads.sweep().await.expect("sweep");
        assert_eq!(texts(&t), vec![update(&["reset: idle in its pane"])]);
        t.storage
            .set_limited_until("e", Some("2026-10-30T14:00:00.000Z"))
            .expect("limited");
        t.threads.sweep().await.expect("sweep");
        assert_eq!(
            last(&t),
            update(&["reset: stopped on a usage limit until 2026-10-30T14:00:00.000Z"])
        );
        t.storage
            .set_thread_state(
                "e",
                ThreadState::Sleeping,
                &ThreadFields {
                    session_id: None,
                    error: None,
                },
            )
            .expect("sleep");
        let child = t.storage.thread("e").expect("read").expect("e");
        assert_eq!(
            fleet::daemon::threads::worker_summary(&child, false, None),
            "sleeping; stopped on a usage limit until 2026-10-30T14:00:00.000Z"
        );
    });
}
