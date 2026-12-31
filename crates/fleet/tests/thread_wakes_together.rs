//! Threads that wake at the same moment: their agents start side by side, and
//! none of them holds the sweep.

mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::daemon::exchange::ContextSizeFn;
use fleet::daemon::panes::PaneStartResult;
use fleet::daemon::routing::steer;
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::{Done, spawn_eager};
use fleet::harness::transcripts::ContextSize;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewDeferredHandover, NewQuestion, NewThread, NewWake, QuestionAnswer, QuestionFrom,
    SessionOutcome, ThreadFields, ThreadKind, ThreadState, WakeRuleName,
};
use fleet::time::{iso_string, now_ms};
use serde_json::json;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};
use support::{Env, error_text, project, reopened, setup_with};

const AT_ONCE: usize = 4;
const SWEEP_MS: u64 = 20;

fn fleet() -> Env {
    setup_with(vec![project()], |deps| deps.sweep_ms = Some(SWEEP_MS))
}

fn new_thread(id: &str) -> NewThread {
    NewThread {
        id: id.into(),
        project: "p1".into(),
        slug: id.into(),
        repo: None,
        dir: format!("/d/{id}"),
        task: "Talk.".into(),
        created_by: "owner".into(),
        kind: None,
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    }
}

fn new_wake(key: &str) -> NewWake {
    NewWake {
        head: None,
        key: key.into(),
        rule: WakeRuleName::Resumed,
        event: "go on".into(),
        cause: None,
        question_id: None,
        session_id: None,
    }
}

fn wake(env: &Env, id: &str, key: &str) {
    env.storage
        .record_wakes(id, &[new_wake(&format!("{id}:{key}"))])
        .expect("record");
}

/// A thread that sleeps, with a wake that waits.
fn asleep(env: &Env, id: &str) {
    env.record(id, "p1");
    env.storage
        .set_thread_state(id, ThreadState::Sleeping, &ThreadFields::default())
        .expect("sleep");
    wake(env, id, "resumed");
}

fn all_asleep(env: &Env, count: usize) -> Vec<String> {
    let ids: Vec<String> = (0..count).map(|index| format!("t{index:02}")).collect();
    for id in &ids {
        asleep(env, id);
    }
    ids
}

fn hang(env: &Env, id: &str) -> Done {
    let gate = Done::new();
    env.panes
        .start_gates
        .borrow_mut()
        .insert(id.into(), gate.clone());
    gate
}

fn hang_all(env: &Env) -> Done {
    let gate = Done::new();
    *env.panes.start_gate.borrow_mut() = Some(gate.clone());
    gate
}

fn asked(env: &Env) -> Vec<String> {
    env.panes.start_asks.borrow().clone()
}

fn state(env: &Env, id: &str) -> ThreadState {
    env.thread(id).state
}

/// A discussion with no session that said it is done.
fn done_talk(env: &Env, dir: &str) {
    env.storage
        .record_thread(&NewThread {
            kind: Some(ThreadKind::Discussion),
            dir: dir.into(),
            ..new_thread("talk")
        })
        .expect("record");
    env.storage
        .set_thread_state("talk", ThreadState::Working, &ThreadFields::default())
        .expect("work");
    assert!(
        env.storage
            .mark_thread_done("talk", "2026-12-01T00:00:00.000Z")
            .expect("done")
    );
}

/// A question `q1` of the thread, with the answer of the owner.
fn answered_question(env: &Env, id: &str) {
    env.storage
        .record_question(&NewQuestion {
            id: "q1".into(),
            from: QuestionFrom::Thread(id.into()),
            project: Some("p1".into()),
            chain: id.into(),
            digest: "q1".into(),
            session_id: None,
            text: "Which one?".into(),
            options: Vec::new(),
            created_at: "2026-12-01T00:00:00.000Z".into(),
        })
        .expect("ask");
    env.storage
        .answer_question(
            "q1",
            &QuestionAnswer {
                key: None,
                text: Some("The first.".into()),
                at: "2026-12-01T00:00:01.000Z".into(),
            },
        )
        .expect("answer");
}

async fn until(what: &str, met: impl Fn() -> bool) {
    let started = Instant::now();
    while !met() {
        assert!(started.elapsed() < Duration::from_secs(5), "never: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// Long enough for several sweeps to begin and end.
async fn sweeps() {
    tokio::time::sleep(Duration::from_millis(SWEEP_MS * 6)).await;
}

#[test]
fn ten_wakes_start_side_by_side_in_their_order_and_no_more_than_the_limit() {
    run(async {
        let env = fleet();
        let ids = all_asleep(&env, 10);
        let gate = hang_all(&env);
        env.threads.begin();
        until("the first starts", || asked(&env).len() == AT_ONCE).await;
        sweeps().await;
        assert_eq!(asked(&env), ids[..AT_ONCE]);
        gate.finish();
        until("every thread works", || {
            ids.iter().all(|id| state(&env, id) == ThreadState::Working)
        })
        .await;
        assert_eq!(asked(&env), ids);
        env.threads.stop().await;
    });
}

#[test]
fn a_start_that_ends_makes_room_for_the_next_one_at_once() {
    run(async {
        let env = setup_with(vec![project()], |deps| deps.sweep_ms = Some(3_600_000));
        let ids = all_asleep(&env, 20);
        env.threads.begin();
        until("every thread works", || {
            ids.iter().all(|id| state(&env, id) == ThreadState::Working)
        })
        .await;
        assert_eq!(asked(&env), ids);
        env.threads.stop().await;
    });
}

#[test]
fn a_hung_start_holds_no_other_thread_no_later_step_and_no_later_sweep() {
    run(async {
        let env = fleet();
        asleep(&env, "hung");
        asleep(&env, "live");
        env.storage
            .record_thread(&NewThread {
                kind: Some(ThreadKind::Discussion),
                ..new_thread("talk")
            })
            .expect("record");
        env.session("s-talk", "talk", "talk");
        env.storage
            .set_thread_state(
                "talk",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-talk".into()),
                    error: None,
                },
            )
            .expect("work");
        assert!(
            env.storage
                .mark_thread_done("talk", "2026-12-01T00:00:00.000Z")
                .expect("done")
        );
        let gate = hang(&env, "hung");
        env.threads.begin();
        until("the other thread works", || {
            state(&env, "live") == ThreadState::Working
        })
        .await;
        until("a later step looks at the talk that is done", || {
            env.log()
                .iter()
                .any(|line| line.starts_with("thread talk: cannot resolve"))
        })
        .await;
        asleep(&env, "later");
        until("a later sweep wakes a thread", || {
            state(&env, "later") == ThreadState::Working
        })
        .await;
        assert_eq!(asked(&env), ["hung", "live", "later"]);
        assert_eq!(state(&env, "hung"), ThreadState::Sleeping);
        gate.finish();
        until("the slow thread works", || {
            state(&env, "hung") == ThreadState::Working
        })
        .await;
        env.threads.stop().await;
    });
}

#[test]
fn a_pause_keeps_back_the_wakes_that_did_not_start_and_the_resume_starts_them() {
    run(async {
        let env = fleet();
        let ids = all_asleep(&env, 10);
        let gate = hang_all(&env);
        env.threads.begin();
        until("the first starts", || asked(&env).len() == AT_ONCE).await;
        env.storage.set_paused(true).expect("pause");
        gate.finish();
        sweeps().await;
        assert_eq!(asked(&env), ids[..AT_ONCE]);
        env.storage.set_paused(false).expect("resume");
        until("the last starts", || asked(&env).len() == 10).await;
        assert_eq!(asked(&env), ids);
        env.threads.stop().await;
    });
}

#[test]
fn a_stop_waits_for_the_wakes_that_began_and_starts_no_other() {
    run(async {
        let env = fleet();
        let ids = all_asleep(&env, 10);
        let gate = hang_all(&env);
        env.threads.begin();
        until("the first starts", || asked(&env).len() == AT_ONCE).await;
        let threads = Rc::clone(&env.threads);
        let stop = tokio::task::spawn_local(async move { threads.stop().await });
        sweeps().await;
        assert!(!stop.is_finished());
        gate.finish();
        stop.await.expect("stop");
        assert_eq!(asked(&env), ids[..AT_ONCE]);
        assert_eq!(env.panes.prompts.borrow().len(), AT_ONCE);
    });
}

#[test]
fn a_thread_gets_one_session_whatever_reaches_it_while_it_starts() {
    run(async {
        let env = fleet();
        env.record("t1", "p1");
        env.storage
            .set_thread_state("t1", ThreadState::Working, &ThreadFields::default())
            .expect("work");
        wake(&env, "t1", "resumed");
        let gate = hang(&env, "t1");
        env.threads.begin();
        until("the start", || asked(&env) == ["t1"]).await;

        let request = json!({"id": "t1", "request": "Look again."});
        steer(&env.storage, &Caller::Owner, Some(&request)).expect("steer");
        env.threads.messaged("t1");
        answered_question(&env, "t1");
        let question = env.storage.question("q1").expect("read").expect("q1");
        env.threads.answered("t1", &question).expect("answered");
        env.threads.woken("t1");
        wake(&env, "t1", "again");
        let id = json!({"id": "t1"});
        let busy = "thread t1 is busy; try again";
        assert_eq!(error_text(env.threads.sleep_owner(Some(&id)).await), busy);
        assert_eq!(error_text(env.threads.resolve(Some(&id)).await), busy);
        sweeps().await;
        assert_eq!(asked(&env), ["t1"]);

        gate.finish();
        until("everything typed", || {
            let prompts = env.panes.prompts.borrow();
            let told = |text: &str| prompts.iter().any(|prompt| prompt.text.contains(text));
            told("Look again.") && told("The first.")
        })
        .await;
        sweeps().await;
        assert_eq!(asked(&env), ["t1"]);
        assert_eq!(env.storage.thread_sessions("t1").expect("read").len(), 1);
        env.threads.stop().await;
    });
}

#[test]
fn threads_whose_start_fails_let_the_others_go_first() {
    run(async {
        let env = fleet();
        let hung: Vec<String> = (0..AT_ONCE).map(|index| format!("hung{index}")).collect();
        let gates: Vec<Done> = hung
            .iter()
            .map(|id| {
                asleep(&env, id);
                hang(&env, id)
            })
            .collect();
        *env.panes.start_hook.borrow_mut() = Some(Rc::new(|request| {
            request
                .name
                .starts_with("hung")
                .then(|| PaneStartResult::Failed {
                    error: "the agent never came up".into(),
                })
        }));
        let live = all_asleep(&env, 3 * AT_ONCE);
        env.threads.begin();
        until("the first starts", || asked(&env) == hung).await;
        gates[0].finish();
        until("the others work with one slot", || {
            live.iter()
                .all(|id| state(&env, id) == ThreadState::Working)
        })
        .await;
        for gate in gates {
            gate.finish();
        }
        until("a second try", || asked(&env).len() > AT_ONCE + live.len()).await;
        let begun = asked(&env).len();
        asleep(&env, "zz-later");
        until("a thread that never failed", || {
            state(&env, "zz-later") == ThreadState::Working
        })
        .await;
        let since = asked(&env).split_off(begun);
        let place = since.iter().position(|id| id == "zz-later");
        assert_eq!(place, Some(0), "{since:?}");
        env.threads.stop().await;
    });
}

#[test]
fn threads_that_lost_their_session_start_again_side_by_side() {
    run(async {
        let env = fleet();
        for id in ["hung", "live"] {
            let session = format!("s-{id}");
            env.record(id, "p1");
            env.session(&session, id, id);
            env.storage
                .set_thread_state(
                    id,
                    ThreadState::Working,
                    &ThreadFields {
                        session_id: Some(session.clone()),
                        error: None,
                    },
                )
                .expect("work");
            env.end_session(&session, SessionOutcome::Crashed);
        }
        let gate = hang(&env, "hung");
        env.threads.begin();
        until("the other thread has a session", || {
            env.thread("live").session_id.as_deref() != Some("s-live")
        })
        .await;
        assert_eq!(asked(&env), ["hung", "live"]);
        gate.finish();
        env.threads.stop().await;
    });
}

#[test]
fn a_thread_that_starts_is_held_from_the_later_steps_of_its_own_sweep() {
    run(async {
        let env = setup_with(vec![project()], |deps| deps.sweep_ms = Some(3_600_000));
        done_talk(&env, "/d/talk");
        wake(&env, "talk", "resumed");
        let gate = hang(&env, "talk");
        env.threads.begin();
        until("the start", || asked(&env) == ["talk"]).await;
        sweeps().await;
        assert_eq!(state(&env, "talk"), ThreadState::Working);
        gate.finish();
        env.threads.stop().await;
    });
}

#[test]
fn a_talk_that_is_done_gets_the_wake_that_waits_for_a_slot_before_it_ends() {
    run(async {
        let env = setup_with(vec![project()], |deps| deps.sweep_ms = Some(3_600_000));
        all_asleep(&env, AT_ONCE);
        done_talk(&env, "/d/talk");
        wake(&env, "talk", "resumed");
        let gate = hang_all(&env);
        env.threads.begin();
        sweeps().await;
        assert_eq!(asked(&env).len(), AT_ONCE);
        assert_eq!(state(&env, "talk"), ThreadState::Working);
        gate.finish();
        until("the last start", || asked(&env).len() == AT_ONCE + 1).await;
        env.threads.stop().await;
        assert_eq!(env.panes.prompts.borrow().len(), AT_ONCE + 1);
    });
}

#[test]
fn a_wake_that_fails_is_tried_once_per_sweep() {
    run(async {
        let env = setup_with(vec![project()], |deps| deps.sweep_ms = Some(3_600_000));
        asleep(&env, "t1");
        *env.panes.start_hook.borrow_mut() = Some(Rc::new(|_| {
            Some(PaneStartResult::Failed {
                error: "the agent never came up".into(),
            })
        }));
        env.threads.begin();
        sweeps().await;
        assert_eq!(asked(&env), ["t1"]);
        env.threads.stop().await;
    });
}

#[test]
fn a_coordinator_woken_while_its_pane_is_read_stays_held() {
    run(async {
        let mut sleeper = project();
        sleeper.rules.question_answered = Some(true);
        let env = setup_with(vec![sleeper], |deps| {
            deps.sweep_ms = Some(3_600_000);
            deps.sleep_after_ms = Some(0);
        });
        env.record("lead", "p1");
        env.session("s-lead", "lead", "lead");
        env.panes.set_screen("s-lead", "❯");
        let fields = ThreadFields {
            session_id: Some("s-lead".into()),
            error: None,
        };
        env.storage
            .set_thread_state("lead", ThreadState::Working, &fields)
            .expect("work");
        env.storage
            .record_thread(&NewThread {
                parent: Some("lead".into()),
                ..new_thread("worker")
            })
            .expect("record");
        env.storage
            .set_thread_state("worker", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        let typing = Done::new();
        *env.panes.hold.borrow_mut() = Some(typing.clone());
        let (threads, storage) = (Rc::clone(&env.threads), Rc::clone(&env.storage));
        let read = Cell::new(false);
        *env.panes.state_hook.borrow_mut() = Some(Rc::new(move |_| {
            if !read.replace(true) {
                let job = NewWake {
                    rule: WakeRuleName::JobDone,
                    ..new_wake("lead:job")
                };
                storage.record_wakes("lead", &[job]).expect("record");
                threads.woken("lead");
            }
            Box::pin(async { None })
        }));
        env.threads.begin();
        until("the wake is typed", || {
            env.panes.prompts.borrow().len() == 1
        })
        .await;
        sweeps().await;
        let slept = env.threads.sleep_owner(Some(&json!({"id": "lead"}))).await;
        assert_eq!(error_text(slept), "thread lead is busy; try again");
        typing.finish();
        env.threads.stop().await;
    });
}

/// `AT_ONCE` threads whose agents do not come up until the gates open.
async fn slots_taken(env: &Env) -> Vec<Done> {
    let ids = all_asleep(env, AT_ONCE);
    let gates = ids.iter().map(|id| hang(env, id)).collect();
    env.threads.begin();
    until("the starts that hang", || asked(env).len() == AT_ONCE).await;
    gates
}

#[test]
fn a_handover_an_ask_and_an_answer_wait_for_a_slot_and_take_it_when_a_start_ends() {
    run(async {
        let mut told = project();
        told.rules.question_answered = Some(true);
        let env = setup_with(vec![told], |deps| deps.sweep_ms = Some(SWEEP_MS));
        for id in ["handed", "steered", "answered"] {
            env.record(id, "p1");
            env.storage.prepare_thread(id, None).expect("prepare");
            env.storage
                .set_thread_state(id, ThreadState::Sleeping, &ThreadFields::default())
                .expect("sleep");
        }
        let gates = slots_taken(&env).await;

        env.storage
            .defer_handover(&NewDeferredHandover {
                id: "h1".into(),
                thread: "handed".into(),
                step: "Take it over.".into(),
                harness: None,
                profile: None,
                model: None,
                effort: None,
                author_kind: "owner".into(),
                author_name: None,
                waits_on: "pane-busy".into(),
            })
            .expect("defer");
        let request = json!({"id": "steered", "request": "Look again."});
        steer(&env.storage, &Caller::Owner, Some(&request)).expect("steer");
        answered_question(&env, "answered");
        let left = |id: &str| env.storage.pending_wakes(id).expect("wakes").len();
        until("the wakes are recorded", || {
            left("handed") == 1 && left("steered") == 1 && left("answered") == 1
        })
        .await;
        sweeps().await;
        assert_eq!(asked(&env).len(), AT_ONCE);

        gates[0].finish();
        until("they start", || asked(&env).len() == AT_ONCE + 3).await;
        until("they are told", || {
            let prompts = env.panes.prompts.borrow();
            let told = |text: &str| prompts.iter().any(|prompt| prompt.text.contains(text));
            told("Take it over.") && told("Look again.") && told("The first.")
        })
        .await;
        for id in ["handed", "steered", "answered"] {
            let started = asked(&env).iter().filter(|name| *name == id).count();
            assert_eq!((id, started), (id, 1));
        }
        gates.iter().for_each(Done::finish);
        env.threads.stop().await;
    });
}

#[test]
fn what_somebody_asks_for_starts_at_once_with_every_slot_taken() {
    run(async {
        let env = setup_with(vec![project()], |deps| deps.sweep_ms = Some(3_600_000));
        let gates = slots_taken(&env).await;
        for id in ["woken", "steered", "handed"] {
            env.record(id, "p1");
            env.storage.prepare_thread(id, None).expect("prepare");
            env.storage
                .set_thread_state(id, ThreadState::Sleeping, &ThreadFields::default())
                .expect("sleep");
        }
        wake(&env, "woken", "job");
        env.threads.woken("woken");
        assert_eq!(asked(&env).last().map(String::as_str), Some("woken"));
        let request = json!({"id": "steered", "request": "Look again."});
        steer(&env.storage, &Caller::Owner, Some(&request)).expect("steer");
        env.threads.steered("steered");
        until("the steered one", || {
            asked(&env).contains(&"steered".into())
        })
        .await;
        let next = json!({"id": "handed", "step": "Take it over."});
        let handed = env.threads.handover(&Caller::Owner, Some(&next)).await;
        assert!(handed.is_ok(), "{:?}", handed.err());
        assert!(asked(&env).contains(&"handed".into()));
        gates.iter().for_each(Done::finish);
        env.threads.stop().await;
    });
}

/// A context past its limit, quiet for a while.
fn past_its_limit() -> ContextSizeFn {
    Rc::new(|_, _, _, _| {
        Box::pin(async {
            Ok(Some(ContextSize {
                tokens: 160_000,
                transcript: "/x.jsonl".into(),
                at: iso_string(now_ms() - 11 * 60_000),
                compactions: 0,
            }))
        })
    })
}

/// A discussion that is done, at rest in its session `s-talk` with its note
/// written, so the next sweep resets its context.
fn talk_to_rotate() -> Env {
    let spec = project();
    let root = spec.dir.clone();
    let env = setup_with(vec![spec], |deps| {
        deps.context_size = Some(past_its_limit());
        deps.size_ms = Some(0);
    });
    done_talk(&env, &format!("{root}/threads/talk"));
    env.session("s-talk", "talk", "talk");
    env.panes.set_screen("s-talk", "❯");
    let fields = ThreadFields {
        session_id: Some("s-talk".into()),
        error: None,
    };
    env.storage
        .set_thread_state("talk", ThreadState::Working, &fields)
        .expect("work");
    for (folder, file) in [("threads", "talk.handoff.md"), ("reports", "talk-talk.md")] {
        std::fs::create_dir_all(format!("{root}/{folder}")).expect("folder");
        std::fs::write(format!("{root}/{folder}/{file}"), "Half done.").expect("file");
    }
    std::fs::File::options()
        .write(true)
        .open(format!("{root}/threads/talk.handoff.md"))
        .and_then(|note| note.set_modified(SystemTime::now() + Duration::from_secs(1)))
        .expect("the note is newer than the session");
    env
}

#[test]
fn a_talk_that_is_done_gets_the_fresh_pane_its_rotation_found_no_slot_for() {
    run(async {
        let env = talk_to_rotate();
        let gate = env.take_slots();
        env.panes
            .push_reply(Err(CallError::Other("pane gone".into())));
        env.threads.sweep().await.expect("sweep");
        assert_eq!(*env.panes.ends.borrow(), ["s-talk"], "{:?}", env.log());
        assert_eq!(state(&env, "talk"), ThreadState::Working, "{:?}", env.log());
        env.free_slots(gate).await;
        env.threads.sweep().await.expect("sweep");
        let started = asked(&env).iter().filter(|name| *name == "talk").count();
        assert_eq!(started, 1, "{:?}", env.log());
        env.threads.stop().await;
    });
}

#[test]
fn a_rotation_starts_no_agent_above_the_limit_when_its_session_ends_during_the_rename() {
    run(async {
        for ends in [true, false] {
            let env = talk_to_rotate();
            let args = ["--name", "fleet:p1/talk"].map(String::from);
            env.storage.set_session_args("s-talk", &args).expect("args");
            let slots = env.take_slots();
            let (reset, rename) = (Done::new(), Done::new());
            *env.panes.hold.borrow_mut() = Some(reset.clone());
            let threads = Rc::clone(&env.threads);
            let sweep = spawn_eager(async move { threads.sweep().await.expect("sweep") });
            let typed = |text: &str| {
                let prompts = env.panes.prompts.borrow();
                prompts.iter().any(|prompt| prompt.text.contains(text))
            };
            until("the reset", || typed("/clear")).await;
            *env.panes.hold.borrow_mut() = Some(rename.clone());
            reset.finish();
            until("the rename", || typed("/rename fleet:p1/talk")).await;
            *env.panes.hold.borrow_mut() = None;
            if ends {
                env.end_session("s-talk", SessionOutcome::Gone);
            }
            rename.finish();
            sweep.wait().await;
            let started = || asked(&env).iter().filter(|name| *name == "talk").count();
            let left = || env.storage.pending_wakes("talk").expect("wakes").len();
            assert_eq!(started(), 0, "{:?}", env.log());
            assert_eq!(left(), usize::from(ends), "{:?}", env.log());
            assert_eq!(typed("You are woken for:"), !ends);
            env.free_slots(slots).await;
            env.threads.sweep().await.expect("sweep");
            assert_eq!(started(), usize::from(ends), "{:?}", env.log());
            env.threads.stop().await;
        }
    });
}

#[test]
fn a_wake_that_was_never_tried_still_comes_before_the_next_handover_after_a_restart() {
    run(async {
        let env = fleet();
        asleep(&env, "late");
        env.storage
            .defer_handover(&NewDeferredHandover {
                id: "h2".into(),
                thread: "late".into(),
                step: "Second step.".into(),
                harness: None,
                profile: None,
                model: None,
                effort: None,
                author_kind: "owner".into(),
                author_name: None,
                waits_on: "pane-busy".into(),
            })
            .expect("defer");
        let env = reopened(env, vec![project()]);
        let gate = env.take_slots();
        let step = || env.thread("late").step;
        env.threads.sweep().await.expect("sweep");
        assert_ne!(step().as_deref(), Some("Second step."));
        env.free_slots(gate).await;
        env.threads.sweep().await.expect("sweep");
        assert!(asked(&env).iter().any(|name| name == "late"));
        env.threads.sweep().await.expect("sweep");
        assert_eq!(step().as_deref(), Some("Second step."));
        env.threads.stop().await;
    });
}

#[test]
fn a_thread_whose_waiting_wake_was_dropped_is_not_held() {
    run(async {
        let env = setup_with(vec![project()], |_| {});
        env.threads
            .sweep()
            .await
            .expect("the sweep after the start");
        done_talk(&env, "/d/talk");
        env.storage
            .record_wakes("talk", &[new_wake("talk:resumed")])
            .expect("record");
        let gate = env.take_slots();
        env.threads.sweep().await.expect("sweep");
        assert_eq!(state(&env, "talk"), ThreadState::Working);
        env.storage.drop_wake("talk:resumed").expect("drop");
        env.threads.sweep().await.expect("sweep");
        assert_eq!(state(&env, "talk"), ThreadState::Resolved);
        gate.finish();
        env.threads.stop().await;
    });
}

#[test]
fn a_talk_that_is_done_ends_after_a_start_that_failed() {
    run(async {
        for error in ["the agent never came up", "herdr server is not running"] {
            let env = setup_with(vec![project()], |_| {});
            done_talk(&env, "/d/talk");
            env.storage
                .record_wakes("talk", &[new_wake("talk:resumed")])
                .expect("record");
            *env.panes.start_hook.borrow_mut() = Some(Rc::new(move |_| {
                Some(PaneStartResult::Failed {
                    error: error.into(),
                })
            }));
            let gate = hang(&env, "talk");
            tokio::task::spawn_local(async move {
                tokio::time::sleep(Duration::from_millis(5)).await;
                gate.finish();
            });
            env.threads.sweep().await.expect("sweep");
            assert_eq!(asked(&env), ["talk"]);
            assert_eq!(state(&env, "talk"), ThreadState::Resolved, "{error}");
            env.threads.stop().await;
        }
    });
}

#[test]
fn a_talk_that_is_done_does_not_end_when_a_pause_stops_its_start() {
    run(async {
        let env = setup_with(vec![project()], |_| {});
        done_talk(&env, "/d/talk");
        env.storage
            .record_wakes("talk", &[new_wake("talk:resumed")])
            .expect("record");
        let storage = Rc::clone(&env.storage);
        *env.panes.start_hook.borrow_mut() = Some(Rc::new(move |_| {
            storage.set_paused(true).expect("pause");
            Some(PaneStartResult::Paused)
        }));
        env.threads.sweep().await.expect("sweep");
        assert_eq!(asked(&env), ["talk"]);
        assert_eq!(state(&env, "talk"), ThreadState::Working);
        env.threads.stop().await;
    });
}

#[test]
fn the_task_that_types_a_wake_leaves_the_end_of_a_done_talk_to_the_sweep() {
    run(async {
        let spec = project();
        let reports = format!("{}/reports", spec.dir);
        std::fs::create_dir_all(&reports).expect("folder");
        std::fs::write(format!("{reports}/talk-talk.md"), "Done.").expect("report");
        let env = setup_with(vec![spec], |_| {});
        done_talk(&env, "/d/talk");
        env.storage
            .record_wakes("talk", &[new_wake("talk:resumed")])
            .expect("record");
        let gate = hang(&env, "talk");
        tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            gate.finish();
        });
        env.threads.sweep().await.expect("sweep");
        assert_eq!(env.panes.prompts.borrow().len(), 1);
        assert_eq!(state(&env, "talk"), ThreadState::Working);
        env.threads.sweep().await.expect("the next sweep");
        assert_eq!(
            state(&env, "talk"),
            ThreadState::Resolved,
            "{:?}",
            env.log()
        );
        env.threads.stop().await;
    });
}

#[test]
fn a_wake_that_waits_for_a_slot_comes_before_the_rotation_of_its_agent() {
    run(async {
        let spec = project();
        let root = spec.dir.clone();
        let env = setup_with(vec![spec], |deps| {
            deps.context_size = Some(past_its_limit());
            deps.size_ms = Some(0);
        });
        env.storage
            .record_thread(&NewThread {
                dir: format!("{root}/threads/busy"),
                ..new_thread("busy")
            })
            .expect("record");
        env.session("s-busy", "busy", "busy");
        env.panes.set_screen("s-busy", "❯");
        let fields = ThreadFields {
            session_id: Some("s-busy".into()),
            error: None,
        };
        env.storage
            .set_thread_state("busy", ThreadState::Working, &fields)
            .expect("work");
        let gate = env.take_slots();
        let job = NewWake {
            rule: WakeRuleName::JobDone,
            event: "The job ended.".into(),
            ..new_wake("busy:job:1")
        };
        env.storage.record_wakes("busy", &[job]).expect("record");
        let typed = || -> Vec<String> {
            let prompts = env.panes.prompts.borrow();
            let own = prompts.iter().filter(|prompt| prompt.id == "s-busy");
            own.map(|prompt| prompt.text.clone()).collect()
        };
        env.threads.sweep().await.expect("sweep");
        assert_eq!(typed(), Vec::<String>::new());
        env.free_slots(gate).await;
        env.threads.sweep().await.expect("sweep");
        env.threads.sweep().await.expect("sweep");
        let typed = typed();
        assert!(typed[0].contains("The job ended."), "{typed:?}");
        assert!(typed[1].contains("past its limit"), "{typed:?}");
        env.threads.stop().await;
    });
}
