mod common;
#[path = "common/scripted.rs"]
mod scripted;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use fleet::daemon::exchange::{ContextSizeFn, TurnFn};
use fleet::daemon::panes::{PaneStartResult, PaneStatus};
use fleet::daemon::socket::CallError;
use fleet::harness::transcripts::{ContextSize, Failed, Turn};
use fleet::storage::db::{
    Handover, NewAsk, NewThread, NewWake, PaneFields, SessionEnd, SessionOutcome, SlackReview,
    SlackReviewExecutor, ThreadFields, ThreadState, WakeRecord, WakeRuleName,
};
use fleet::time::{iso_string, now_ms};
use scripted::{IDLE, Scripted, WORKING, scripted};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use support::{Env, owner, project_with};

const MESSAGE: &str = "429 Rate limit reached for requests";

struct T {
    env: Env,
    panes: Rc<Scripted>,
    turn: Rc<RefCell<Option<Turn>>>,
    reads: Rc<RefCell<usize>>,
}

fn failed_at(minutes: i64, message: &str) -> Turn {
    Turn {
        tool_at: None,
        tool: None,
        running: false,
        failed: Some(Failed {
            at: iso_string(now_ms() - minutes * 60_000),
            message: message.into(),
            until: None,
        }),
        at: iso_string(now_ms() - minutes * 60_000),
    }
}

fn setup(harness: &str, tokens: Option<u64>) -> T {
    let root = fs::canonicalize(support::keep_dir())
        .expect("realpath")
        .display()
        .to_string();
    let dir = format!("{root}/threads/t1");
    fs::create_dir_all(&dir).expect("mkdir");
    let turn: Rc<RefCell<Option<Turn>>> = Rc::default();
    let reads: Rc<RefCell<usize>> = Rc::default();
    let read: TurnFn = {
        let (turn, reads) = (Rc::clone(&turn), Rc::clone(&reads));
        Rc::new(move |_, _, _, _| {
            *reads.borrow_mut() += 1;
            let turn = turn.borrow().clone();
            Box::pin(async move { Ok(turn) })
        })
    };
    let size: Option<ContextSizeFn> = tokens.map(|tokens| {
        let size: ContextSizeFn = Rc::new(move |_, _, _, _| {
            Box::pin(async move {
                Ok(Some(ContextSize {
                    tokens,
                    transcript: "/x.jsonl".into(),
                    at: iso_string(now_ms() - 11 * 60_000),
                    compactions: 0,
                }))
            })
        });
        size
    });
    let (env, panes) = scripted(
        vec![project_with(|spec| spec.dir = root.clone())],
        true,
        |deps| {
            deps.turn = Some(read);
            deps.context_size = size;
            deps.size_ms = Some(0);
        },
    );
    env.storage
        .record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "login".into(),
            repo: None,
            dir: dir.clone(),
            task: "Fix the login.".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("record");
    env.storage.prepare_thread("t1", None).expect("prepare");
    env.storage
        .begin_session(
            "s1",
            env.run_id,
            harness,
            Some(&PaneFields {
                agent_name: "t1".into(),
                cwd: dir,
                thread: Some("t1".into()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
    env.storage
        .set_thread_state(
            "t1",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some("s1".into()),
                error: None,
            },
        )
        .expect("working");
    T {
        env,
        panes,
        turn,
        reads,
    }
}

impl T {
    async fn sweep(&self) {
        self.env.threads.sweep().await.expect("sweep");
    }

    fn fail(&self, minutes: i64) {
        *self.turn.borrow_mut() = Some(failed_at(minutes, MESSAGE));
    }

    fn pending(&self) -> Vec<WakeRecord> {
        self.env.storage.pending_wakes("t1").expect("pending")
    }

    fn recorded(&self) -> usize {
        self.env
            .storage
            .cause_wakes("t1", WakeRuleName::TurnFailed, None, 100)
            .expect("wakes")
            .len()
    }

    fn keeps_failing(&self) -> usize {
        self.env
            .log()
            .iter()
            .filter(|line| line.contains("keep failing on API errors"))
            .count()
    }
}

// it: records one wake with the error line for a Pi turn that failed 6 minutes ago, none at 4 minutes
#[test]
fn wakes_a_pi_thread_whose_turn_stopped_on_an_api_error_at_least_5_minutes_ago() {
    run(async {
        let t = setup("pi", None);
        t.fail(4);
        t.sweep().await;
        assert_eq!(t.recorded(), 0);
        t.fail(6);
        let at = t
            .turn
            .borrow()
            .clone()
            .and_then(|turn| turn.failed)
            .expect("failed")
            .at;
        t.sweep().await;
        let wakes = t.pending();
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].rule, WakeRuleName::TurnFailed);
        assert_eq!(wakes[0].key, format!("t1:failed:{at}"));
        assert_eq!(wakes[0].session_id.as_deref(), Some("s1"));
        assert_eq!(
            wakes[0].event,
            format!(
                "your last turn stopped on an API error at {at} ({MESSAGE}); continue the task from where it stopped"
            )
        );
    });
}

// it: records no wake for a turn that did not fail, a busy pane, a plain Claude error, a Codex session or a thread not working
#[test]
fn leaves_alone_a_turn_that_did_not_fail_a_busy_pane_a_plain_claude_error_a_codex_session_and_a_stopped_thread()
 {
    run(async {
        let t = setup("pi", None);
        *t.turn.borrow_mut() = Some(Turn {
            tool_at: None,
            failed: None,
            ..failed_at(30, MESSAGE)
        });
        t.sweep().await;
        t.fail(30);
        t.panes.set_status(WORKING);
        t.sweep().await;
        assert_eq!(t.recorded(), 0);
        t.panes.set_status(IDLE);
        t.env
            .storage
            .set_thread_state(
                "t1",
                ThreadState::Sleeping,
                &ThreadFields {
                    session_id: Some("s1".into()),
                    error: None,
                },
            )
            .expect("sleep");
        t.sweep().await;
        assert_eq!(t.recorded(), 0);
        let claude = setup("claude", None);
        claude.fail(30);
        claude.sweep().await;
        assert_eq!(claude.recorded(), 0);
        assert!(claude.pending().is_empty());
        let codex = setup("codex", None);
        codex.fail(30);
        codex.sweep().await;
        assert_eq!(*codex.reads.borrow(), 0);
    });
}

// it: records one wake for the same error entry read again after the wake was delivered
#[test]
fn records_one_wake_for_the_same_error_entry_read_twice() {
    run(async {
        let t = setup("pi", None);
        t.fail(6);
        t.sweep().await;
        t.sweep().await;
        assert!(t.pending().is_empty());
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.recorded(), 1);
    });
}

// it: records no wake past 3 in an hour and logs the failing turns once
#[test]
fn records_no_wake_past_3_in_an_hour_and_logs_once() {
    run(async {
        let t = setup("pi", None);
        for index in 0..3 {
            t.env
                .storage
                .record_wakes(
                    "t1",
                    &[NewWake {
                        head: None,
                        key: format!("t1:failed:old{index}"),
                        rule: WakeRuleName::TurnFailed,
                        event: "old".into(),
                        cause: None,
                        question_id: None,
                        session_id: Some("s1".into()),
                    }],
                )
                .expect("record");
        }
        let ids: Vec<i64> = t.pending().iter().map(|wake| wake.id).collect();
        t.env
            .storage
            .finish_wake("t1", &ids, &[], "s1", ThreadState::Working)
            .expect("finish");
        t.fail(6);
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.recorded(), 3);
        assert!(t.pending().is_empty());
        assert_eq!(t.keeps_failing(), 1);
        assert!(t.env.log().iter().any(|line| line
            == &format!("thread t1: its turns keep failing on API errors ({MESSAGE}); the owner continues it")));
    });
}

// it: records the wake, not a rotation, for a thread over the size limit
#[test]
fn records_the_wake_and_not_a_rotation_for_a_thread_over_the_size_limit() {
    run(async {
        let t = setup("pi", Some(160_000));
        t.fail(6);
        t.sweep().await;
        assert_eq!(t.pending().len(), 1);
        assert!(t.panes.texts().is_empty());
    });
}

const LIMIT: &str = "You've hit your limit · resets 3pm (Europe/Paris)";

impl T {
    /// A turn stopped on a usage limit `minutes` ago, resetting `reset` minutes from now.
    fn limit(&self, minutes: i64, reset: i64) -> String {
        let mut turn = failed_at(minutes, LIMIT);
        let failed = turn.failed.as_mut().expect("failed");
        failed.until = Some(iso_string(now_ms() + reset * 60_000));
        let at = failed.at.clone();
        *self.turn.borrow_mut() = Some(turn);
        at
    }

    fn limited_until(&self) -> Option<String> {
        self.env
            .storage
            .thread("t1")
            .expect("thread")
            .expect("t1")
            .limited_until
    }

    fn limited_logs(&self) -> usize {
        self.env
            .log()
            .iter()
            .filter(|line| line.starts_with("thread t1 stopped on a usage limit until "))
            .count()
    }
}

// it: shows a usage-limit stop until its reset, then records one resumed wake the failed-turn cap does not count
#[test]
fn resumes_a_thread_stopped_on_a_usage_limit_once_it_resets() {
    for harness in ["claude", "pi"] {
        run(async {
            let t = setup(harness, None);
            if harness == "claude" {
                t.panes.set_screen("❯");
            }
            let at = t.limit(1, 30);
            let until = t
                .turn
                .borrow()
                .clone()
                .and_then(|turn| turn.failed)
                .and_then(|failed| failed.until);
            t.sweep().await;
            t.sweep().await;
            assert!(t.pending().is_empty(), "{harness}");
            assert_eq!(t.limited_until(), until, "{harness}");
            assert_eq!(t.limited_logs(), 1, "{harness}");
            let view = fleet::daemon::asks::thread_view(
                &t.env.storage,
                &t.env.storage.thread("t1").expect("thread").expect("t1"),
            )
            .expect("view");
            assert_eq!(view["limitedUntil"], serde_json::json!(until), "{harness}");
            t.limit(1, -1);
            let reset = {
                let mut turn = t.turn.borrow_mut();
                let failed = turn
                    .as_mut()
                    .and_then(|turn| turn.failed.as_mut())
                    .expect("failed");
                failed.at = at.clone();
                failed.until.clone().expect("until")
            };
            t.sweep().await;
            let wakes = t.pending();
            assert_eq!(wakes.len(), 1, "{harness}");
            assert_eq!(wakes[0].rule, WakeRuleName::Resumed);
            assert_eq!(wakes[0].key, format!("t1:limit:{at}"));
            assert_eq!(wakes[0].session_id.as_deref(), Some("s1"));
            assert_eq!(
                wakes[0].event,
                format!(
                    "your turn stopped on a usage limit that reset at {reset}; continue the task from where it stopped"
                )
            );
            assert_eq!(t.limited_until(), None);
            assert_eq!(t.recorded(), 0);
            t.sweep().await;
            t.sweep().await;
            assert_eq!(t.limited_until(), None, "{harness}");
            assert_eq!(t.limited_logs(), 2, "{harness}");
            assert!(
                t.panes
                    .texts()
                    .iter()
                    .any(|text| text.contains("stopped on a usage limit")),
                "{harness}"
            );
            let resumed = |t: &T| {
                t.env
                    .storage
                    .cause_wakes("t1", WakeRuleName::Resumed, None, 100)
                    .expect("wakes")
                    .len()
            };
            assert_eq!(resumed(&t), 1, "{harness}");
            let again = t.limit(0, -1);
            assert_ne!(again, at);
            t.sweep().await;
            t.sweep().await;
            assert_eq!(resumed(&t), 2, "{harness}");
            assert!(
                t.env
                    .storage
                    .wake(&format!("t1:limit:{again}"))
                    .expect("wake")
                    .is_some(),
                "{harness}: the second stop has its own wake"
            );
        });
    }
}

// it: drops the usage-limit mark once a later turn ran past it
#[test]
fn drops_the_usage_limit_mark_once_a_later_turn_ran_past_it() {
    run(async {
        let t = setup("pi", None);
        t.limit(1, 30);
        t.sweep().await;
        assert!(t.limited_until().is_some());
        *t.turn.borrow_mut() = Some(Turn {
            tool_at: None,
            failed: None,
            ..failed_at(0, MESSAGE)
        });
        t.sweep().await;
        assert_eq!(t.limited_until(), None);
        assert!(t.pending().is_empty());
    });
}

// it: wakes a thread that fell asleep on a usage limit once the limit resets, never before
#[test]
fn wakes_a_thread_that_fell_asleep_on_a_usage_limit_once_it_resets() {
    run(async {
        let t = setup("pi", None);
        t.env
            .storage
            .set_thread_state(
                "t1",
                ThreadState::Sleeping,
                &ThreadFields {
                    session_id: Some("s1".into()),
                    error: None,
                },
            )
            .expect("sleep");
        let resumed = |t: &T| {
            t.env
                .storage
                .cause_wakes("t1", WakeRuleName::Resumed, None, 100)
                .expect("wakes")
        };
        let later = iso_string(now_ms() + 30 * 60_000);
        t.env
            .storage
            .set_limited_until("t1", Some(&later))
            .expect("limited");
        t.sweep().await;
        assert!(resumed(&t).is_empty());
        assert_eq!(t.limited_until(), Some(later));
        let past = iso_string(now_ms() - 60_000);
        t.env
            .storage
            .set_limited_until("t1", Some(&past))
            .expect("limited");
        t.sweep().await;
        t.sweep().await;
        let wakes = resumed(&t);
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].key, format!("t1:limit:{past}"));
        assert!(wakes[0].started_at.is_some(), "typed into a fresh pane");
        assert_eq!(t.limited_until(), None);
    });
}

// it: stops waking a thread after four usage-limit wakes in a day, so a limit that never lifts stops spending turns
#[test]
fn stops_waking_a_thread_after_four_usage_limit_wakes_in_a_day() {
    for (earlier, woken) in [(3, true), (4, false)] {
        run(async {
            let t = setup("pi", None);
            let keys: Vec<String> = (0..earlier).map(|n| format!("t1:limit:old{n}")).collect();
            t.env
                .storage
                .record_wakes(
                    "t1",
                    &keys
                        .iter()
                        .map(|key| NewWake {
                            head: None,
                            key: key.clone(),
                            rule: WakeRuleName::Resumed,
                            event: "resumed".into(),
                            cause: None,
                            question_id: None,
                            session_id: Some("s1".into()),
                        })
                        .collect::<Vec<_>>(),
                )
                .expect("wakes");
            let ids: Vec<i64> = t.pending().iter().map(|wake| wake.id).collect();
            t.env
                .storage
                .finish_wake("t1", &ids, &[], "s1", ThreadState::Working)
                .expect("delivered");
            let at = t.limit(1, -1);
            t.sweep().await;
            let key = format!("t1:limit:{at}");
            assert_eq!(
                t.pending().iter().any(|wake| wake.key == key),
                woken,
                "after {earlier}"
            );
            assert_eq!(t.limited_until(), None, "after {earlier}");
            let capped = t
                .env
                .log()
                .iter()
                .filter(|line| line.contains("it keeps stopping on usage limits"))
                .count();
            assert_eq!(capped, usize::from(!woken), "after {earlier}");
        });
    }
}

impl T {
    fn state(&self) -> ThreadState {
        self.env.thread("t1").state
    }

    fn end(&self, outcome: SessionOutcome) {
        self.env
            .storage
            .end_session(
                "s1",
                &SessionEnd {
                    outcome,
                    exit_code: None,
                    tokens: None,
                },
            )
            .expect("end");
    }

    fn sql(&self, statement: &str) {
        rusqlite::Connection::open(format!("{}/fleet.sqlite", self.env.dir))
            .expect("open")
            .execute_batch(&format!("PRAGMA foreign_keys = OFF; {statement}"))
            .expect("sql");
    }

    /// Loses the session 3 times: the first 2 relaunch the thread on a new
    /// session, the third fails it.
    async fn lost(&self) {
        let mut sessions = vec![self.env.thread("t1").session_id];
        for loss in 1..=3 {
            self.sweep().await;
            assert_eq!(self.state(), ThreadState::Working, "loss {loss}, one sweep");
            self.sweep().await;
            let thread = self.env.thread("t1");
            if loss == 3 {
                assert_eq!(thread.state, ThreadState::Failed, "loss {loss}");
                assert_eq!(thread.error.as_deref(), Some("session lost"));
                break;
            }
            assert_eq!(thread.state, ThreadState::Working, "loss {loss}");
            assert!(!sessions.contains(&thread.session_id), "loss {loss}");
            assert!(self.env.log().contains(&format!(
                "thread t1: its session was lost; relaunching it ({loss} of 2 in a day)"
            )));
            let session = thread.session_id.clone().expect("relaunched");
            let (ids, texts) = (self.panes.prompt_ids(), self.panes.texts());
            assert_eq!(ids.last(), Some(&session), "loss {loss}");
            assert!(
                texts
                    .last()
                    .is_some_and(|text| text.contains("your session ended unexpectedly")),
                "loss {loss}"
            );
            sessions.push(thread.session_id);
            self.env
                .storage
                .end_session(
                    &session,
                    &SessionEnd {
                        outcome: SessionOutcome::Ended,
                        exit_code: None,
                        tokens: None,
                    },
                )
                .expect("end");
        }
    }
}

impl T {
    /// The owner puts the order of the thread aside, or takes it up again.
    fn order(&self, kind: &str) {
        self.sql(&format!(
            "INSERT OR IGNORE INTO factory_orders (id, request, project, slug, repo, thread, tier, recipe, recipe_digest, phase, seq, created_at)
             VALUES ('o1', 'r', 'p1', 's', '/r', 't1', 'standard', '{{}}', 'd', 'building', 1, '2026-10-17T00:00:00.000Z');
             INSERT INTO factory_facts (order_id, source_key, kind, producer, body, observed_at)
             VALUES ('o1', '{kind}', '{kind}', 'owner', '{{\"reason\":\"later\"}}', '2026-10-17T00:00:00.000Z');"
        ));
    }
}

// it: starts nothing for a thread whose order is put aside, whatever stopped it, and goes on once it is taken up
#[test]
fn a_thread_whose_order_is_put_aside_is_started_again_only_once_it_is_taken_up() {
    run(async {
        type Stop = fn(&T);
        let stops: [(&str, Stop); 6] = [
            ("a lost session", |t| t.end(SessionOutcome::Crashed)),
            ("a session to start", |t| {
                t.end(SessionOutcome::Interrupted);
                t.sql("UPDATE threads SET state = 'starting', session_id = NULL WHERE id = 't1'");
            }),
            ("a session that waits for its handoff", |t| {
                t.sql("UPDATE threads SET state = 'starting' WHERE id = 't1'");
            }),
            ("a failed turn", |t| t.fail(6)),
            ("a full context", |_| {}),
            ("a usage limit", |t| {
                t.limit(20, -5);
            }),
        ];
        for (what, stop) in stops {
            let t = setup("pi", (what == "a full context").then_some(160_000));
            t.order("suspend");
            stop(&t);
            let state = t.state();
            for _ in 0..4 {
                t.sweep().await;
            }
            assert_eq!(t.state(), state, "{what}: {:?}", t.env.thread("t1").error);
            assert_eq!(
                (t.panes.start_count(), t.panes.prompt_count()),
                (0, 0),
                "{what}"
            );
            assert!(t.pending().is_empty(), "{what}");
            t.order("resume");
            for _ in 0..4 {
                t.sweep().await;
            }
            assert!(t.panes.prompt_count() > 0, "{what}");
        }
    });
}

impl T {
    fn wake(&self, rule: WakeRuleName) {
        let wake = NewWake {
            head: None,
            key: format!("t1:kept:{}", rule.as_str()),
            rule,
            event: "kept news".into(),
            cause: None,
            question_id: None,
            session_id: Some("s1".into()),
        };
        self.env
            .storage
            .record_wakes("t1", &[wake])
            .expect("recorded");
    }
}

// it: keeps every wake of a thread whose order is put aside, types what somebody says to it, and gives the wake once it is taken up
#[test]
fn a_wake_of_an_order_put_aside_is_kept_and_holds_back_no_message() {
    run(async {
        for rule in [
            WakeRuleName::QuestionAnswered,
            WakeRuleName::Resumed,
            WakeRuleName::Rotated,
            WakeRuleName::Handover,
            WakeRuleName::Worker,
            WakeRuleName::JobDone,
            WakeRuleName::TurnFailed,
        ] {
            let t = setup("pi", None);
            t.wake(rule);
            t.order("suspend");
            t.sweep().await;
            assert_eq!(t.panes.prompt_count(), 0, "{rule:?}");
            t.env
                .storage
                .record_ask(&NewAsk {
                    id: "a1".into(),
                    from: "chief-of-staff".into(),
                    to: "thread:t1".into(),
                    chain: "c1".into(),
                    stack: Vec::new(),
                    request: "How far are you?".into(),
                    session_id: "s1".into(),
                    created_at: iso_string(now_ms()),
                    deadline_at: iso_string(now_ms() + 3_600_000),
                })
                .expect("ask");
            t.sweep().await;
            t.sweep().await;
            let texts = t.panes.texts();
            assert_eq!(texts.len(), 1, "{rule:?}");
            assert!(texts[0].contains("How far are you?"), "{}", texts[0]);
            assert_eq!(t.pending().len(), 1, "{rule:?}");
            t.order("resume");
            t.sweep().await;
            assert!(t.pending().is_empty(), "{rule:?}");
            assert!(t.panes.texts()[1].contains("kept news"), "{rule:?}");
        }
    });
}

// it: types nothing for an order put aside while the wake was on its way
#[test]
fn a_wake_on_its_way_stops_when_the_order_is_put_aside() {
    run(async {
        let t = Rc::new(setup("pi", None));
        t.wake(WakeRuleName::JobDone);
        let (looked, aside) = (Rc::clone(&t), Cell::new(false));
        *t.panes.state_fn.borrow_mut() = Some(Rc::new(move || {
            if !aside.replace(true) {
                looked.order("suspend");
            }
            Box::pin(async { Ok(IDLE) })
        }));
        t.sweep().await;
        t.sweep().await;
        assert_eq!((t.panes.prompt_count(), t.pending().len()), (0, 1));
        t.order("resume");
        t.sweep().await;
        assert_eq!((t.panes.prompt_count(), t.pending().len()), (1, 0));
        *t.panes.state_fn.borrow_mut() = None;
    });
}

// it: relaunches a working thread twice a day when its session ended or crashed, then fails it with "session lost"
#[test]
fn fails_a_working_thread_whose_session_ended_on_the_second_sweep() {
    run(async {
        for outcome in [SessionOutcome::Ended, SessionOutcome::Crashed] {
            let t = setup("pi", None);
            t.end(outcome);
            t.lost().await;
        }
    });
}

// it: a lost review of another author's PR fails at once, since it starts again by itself; one of
// the owner's PR, or one already settled, is relaunched as any thread
#[test]
fn a_lost_review_that_starts_again_by_itself_is_not_relaunched() {
    run(async {
        for (own, reaction, relaunched) in [
            (false, "pending", false),
            (true, "pending", true),
            (false, "done", true),
        ] {
            let t = setup("pi", None);
            t.env
                .storage
                .insert_slack_review(&SlackReview {
                    thread: "t1".into(),
                    channel: "D0DMCHAN".into(),
                    root_ts: "1.0".into(),
                    request_ts: "1.0".into(),
                    repo: "o/r".into(),
                    number: 7,
                    head: "a".repeat(40),
                    reviewer: "me".into(),
                    own,
                    baseline_review: 0,
                    executor: SlackReviewExecutor::Thread,
                    receipt: None,
                    created_at: "2026-12-04T08:00:00.000Z".into(),
                    verify_started_at: None,
                    result: None,
                    reaction: "pending".into(),
                    reacted_at: None,
                })
                .expect("review row");
            t.sql(&format!("UPDATE slack_reviews SET reaction = '{reaction}'"));
            t.end(SessionOutcome::Crashed);
            t.sweep().await;
            t.sweep().await;
            let state = if relaunched {
                ThreadState::Working
            } else {
                ThreadState::Failed
            };
            assert_eq!(t.state(), state, "{own} {reaction}");
        }
    });
}

// it: relaunches, then fails, a working thread with no session reference (a missing session row cannot exist: the foreign key forbids it)
#[test]
fn fails_a_working_thread_with_no_session_reference() {
    run(async {
        let none = setup("pi", None);
        none.sql("UPDATE threads SET session_id = NULL WHERE id = 't1'");
        none.lost().await;
    });
}

// it: fails a lost thread whose project left the configuration instead of relaunching it
#[test]
fn fails_a_lost_thread_whose_project_is_gone() {
    run(async {
        let t = setup("pi", None);
        t.end(SessionOutcome::Ended);
        t.sql("UPDATE threads SET project = 'gone' WHERE id = 't1'");
        t.sweep().await;
        t.sweep().await;
        let thread = t.env.thread("t1");
        assert_eq!(thread.state, ThreadState::Failed);
        assert_eq!(thread.error.as_deref(), Some("session lost"));
        assert!(t.panes.prompt_ids().is_empty());
    });
}

// it: fails a thread whose relaunched sessions keep dying before their handoff
#[test]
fn fails_a_thread_whose_relaunched_sessions_keep_dying_before_their_handoff() {
    run(async {
        let t = setup("pi", None);
        t.end(SessionOutcome::Ended);
        t.panes.set_status(PaneStatus::Gone);
        for _ in 0..8 {
            t.sweep().await;
        }
        let thread = t.env.thread("t1");
        assert_eq!(thread.state, ThreadState::Failed);
        assert_eq!(thread.error.as_deref(), Some("session lost"));
        // The original session and 2 relaunches: a pending relaunch is not
        // started again.
        assert_eq!(t.panes.start_count(), 2);
    });
}

// it: keeps one relaunch pending while the runtime is down instead of charging the cap
#[test]
fn keeps_one_relaunch_pending_while_the_runtime_is_down() {
    run(async {
        let t = setup("pi", None);
        t.end(SessionOutcome::Ended);
        // The runtime stays down past every sweep below.
        for _ in 0..50 {
            t.panes
                .start_replies
                .borrow_mut()
                .push_back(Ok(PaneStartResult::Failed {
                    error: fleet::daemon::panes::RUNTIME_DOWN.into(),
                }));
        }
        for _ in 0..8 {
            t.sweep().await;
        }
        assert_eq!(t.state(), ThreadState::Working);
        let relaunches: Vec<String> = t
            .env
            .storage
            .pending_wakes("t1")
            .expect("wakes")
            .into_iter()
            .map(|wake| wake.key)
            .filter(|key| key.starts_with("t1:lost:"))
            .collect();
        assert_eq!(relaunches.len(), 1, "{relaunches:?}");
        assert!(
            !t.env
                .log()
                .iter()
                .any(|line| line.contains("2 of 2 in a day"))
        );
        let queued_a_day_ago =
            "UPDATE wakes SET created_at = '2000-01-01T00:00:00.000Z' WHERE key LIKE 't1:lost:%'";
        t.sql(queued_a_day_ago);
        t.panes.start_replies.borrow_mut().clear();
        t.sweep().await;
        let wake = t
            .env
            .storage
            .wake(&relaunches[0])
            .expect("wake")
            .expect("row");
        assert!(wake.started_at.is_some());
        assert!(
            wake.created_at.as_str() > "2001",
            "counts from its pane start: {}",
            wake.created_at
        );
    });
}

// it: job results do not start panes past the lost cap for relaunches that died before their handoff
#[test]
fn job_results_do_not_start_panes_past_the_lost_cap() {
    run(async {
        let t = setup("pi", None);
        t.end(SessionOutcome::Ended);
        t.panes.set_status(PaneStatus::Gone);
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.panes.start_count(), 1, "the first relaunch");
        for job in 0..4 {
            if t.state() != ThreadState::Working {
                break;
            }
            t.env
                .storage
                .record_wakes(
                    "t1",
                    &[NewWake {
                        head: None,
                        key: format!("t1:job{job}"),
                        rule: WakeRuleName::JobDone,
                        event: "job done".into(),
                        cause: None,
                        question_id: None,
                        session_id: None,
                    }],
                )
                .expect("wake");
            t.env.threads.woken("t1");
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let thread = t.env.thread("t1");
        assert_eq!(thread.state, ThreadState::Failed);
        assert_eq!(thread.error.as_deref(), Some("session lost"));
        assert_eq!(t.panes.start_count(), 2);
    });
}

// it: counts only consecutive sweeps, so a session seen live again resets the count
#[test]
fn forgets_a_lost_session_seen_live_again() {
    run(async {
        let t = setup("pi", None);
        t.sql("UPDATE threads SET session_id = NULL WHERE id = 't1'");
        t.sweep().await;
        t.sql("UPDATE threads SET session_id = 's1' WHERE id = 't1'");
        t.sweep().await;
        t.sql("UPDATE threads SET session_id = NULL WHERE id = 't1'");
        t.sweep().await;
        assert_eq!(t.state(), ThreadState::Working);
    });
}

// it: leaves a live pane, a blocked thread, a thread mid-handover and a thread with a pending wake alone
#[test]
fn leaves_alone_a_live_pane_a_blocked_thread_a_handover_and_a_pending_wake() {
    run(async {
        let live = setup("pi", None);
        live.sweep().await;
        live.sweep().await;
        live.sweep().await;
        assert_eq!(live.state(), ThreadState::Working);

        let blocked = setup("pi", None);
        blocked.end(SessionOutcome::Ended);
        blocked
            .env
            .storage
            .set_thread_state("t1", ThreadState::Blocked, &ThreadFields::default())
            .expect("block");
        blocked.sweep().await;
        blocked.sweep().await;
        assert_eq!(blocked.state(), ThreadState::Blocked);

        let handover = setup("pi", None);
        handover.end(SessionOutcome::Ended);
        handover
            .env
            .storage
            .hand_over(
                "t1",
                &Handover {
                    harness: None,
                    profile: None,
                    model: None,
                    effort: None,
                    step: Some("Go on.".into()),
                    from: Some("s1".into()),
                    key: "k1".into(),
                    event: "handed over".into(),
                    primary: None,
                },
            )
            .expect("hand over");
        handover.sweep().await;
        handover.sweep().await;
        assert_eq!(handover.state(), ThreadState::Working);
        assert_ne!(handover.env.thread("t1").session_id.as_deref(), Some("s1"));

        let waking = setup("pi", None);
        waking.end(SessionOutcome::Ended);
        waking
            .env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "t1:failed:x".into(),
                    rule: WakeRuleName::TurnFailed,
                    event: "continue".into(),
                    cause: None,
                    question_id: None,
                    session_id: Some("s1".into()),
                }],
            )
            .expect("wake");
        waking.sweep().await;
        waking.sweep().await;
        assert_eq!(waking.state(), ThreadState::Working);
    });
}

// it: a handover restarts a thread that lost its session
#[test]
fn a_handover_restarts_a_thread_that_lost_its_session() {
    run(async {
        let t = setup("pi", None);
        t.end(SessionOutcome::Ended);
        t.lost().await;
        t.env
            .threads
            .handover(&owner(), Some(&json!({"id": "t1", "step": "Go on."})))
            .await
            .expect("handover");
        let thread = t.env.thread("t1");
        assert_eq!(thread.state, ThreadState::Working);
        assert_eq!(thread.error, None);
        assert_ne!(thread.session_id.as_deref(), Some("s1"));
    });
}

impl T {
    /// Ends the session, makes every pane start fail, and sweeps 4 times.
    async fn stuck(&self) {
        self.end(SessionOutcome::Ended);
        for _ in 0..40 {
            self.panes
                .start_replies
                .borrow_mut()
                .push_back(Ok(PaneStartResult::Failed {
                    error: "herdr refused".into(),
                }));
        }
        for _ in 0..4 {
            self.sweep().await;
        }
        let thread = self.env.thread("t1");
        assert_eq!(thread.state, ThreadState::Working);
        assert_eq!(thread.error, None);
        let open = thread
            .session_id
            .as_deref()
            .and_then(|id| self.env.storage.session(id).expect("session"))
            .is_some_and(|session| session.ended_at.is_none());
        assert!(!open, "no session may be open");
    }
}

// it: a pending wake that cannot start its pane holds the thread working
#[test]
fn holds_a_thread_whose_pending_wake_cannot_start() {
    run(async {
        let t = setup("pi", None);
        t.env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "t1:failed:x".into(),
                    rule: WakeRuleName::TurnFailed,
                    event: "continue".into(),
                    cause: None,
                    question_id: None,
                    session_id: Some("s1".into()),
                }],
            )
            .expect("wake");
        t.stuck().await;
        assert!(!t.pending().is_empty());
    });
}

// it: a handover that cannot end its old pane holds the thread working
#[test]
fn holds_a_thread_whose_handover_cannot_finish() {
    run(async {
        let t = setup("pi", None);
        t.env
            .storage
            .begin_session("s0", t.env.run_id, "pi", None, None, None, None)
            .expect("old session");
        t.sql("UPDATE threads SET handover_from = 's0' WHERE id = 't1'");
        *t.panes.end_error.borrow_mut() = Some(CallError::Other("herdr refused".into()));
        t.stuck().await;
        assert!(t.env.thread("t1").handover_from.is_some());
    });
}
