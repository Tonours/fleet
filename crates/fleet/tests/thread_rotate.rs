mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/scripted.rs"]
mod scripted;
#[path = "common/threads.rs"]
mod support;

use common::support::{Setup, run};
use common::{FleetFixture, files, project_file_default, temp_dir, write_fleet};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::exchange::ContextSizeFn;
use fleet::daemon::panes::PanePromptResult;
use fleet::daemon::socket::{CallError, CallResult};
use fleet::daemon::tasks::spawn_eager;
use fleet::harness::transcripts::ContextSize;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewAsk, NewQuestion, NewThread, NewWake, PaneFields, QuestionAnswer, QuestionFrom,
    QuestionOption, ThreadFields, ThreadState, WakeRuleName,
};
use fleet::time::{iso_string, now_ms, parse_ms, skew_clock};
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use regex::Regex;
use scripted::{BLOCKED, Gate, IDLE, Scripted, WORKING, scripted};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};
use support::{Env, project_with};

const QUIET_MS: i64 = 11 * 60_000;
const NOTE_ASK: &str = "Your context is past its limit (160k > 150k).";
const EVENT: &str = "your context passed its limit (160k > 150k); this is a fresh context, and your handoff note follows if you wrote one";

#[derive(Debug, Clone, PartialEq)]
struct SizeCall {
    harness: String,
    cwd: String,
    since: f64,
    marker: String,
}

struct T {
    env: Env,
    panes: Rc<Scripted>,
    size: ContextSizeFn,
    tokens: Rc<RefCell<(u64, String)>>,
    compactions: Rc<Cell<u64>>,
    size_calls: Rc<RefCell<Vec<SizeCall>>>,
    size_error: Rc<RefCell<Option<CallError>>>,
    dir: String,
    note: String,
}

#[derive(Default)]
struct Options {
    no_project: bool,
    throttled: bool,
    discussion: bool,
    /// The session's harness, `codex` unless set.
    harness: Option<&'static str>,
    /// The args recorded on the session.
    args: Option<Vec<String>>,
    /// Custom context limit for the project's `thread_harness`.
    context_limit: Option<u64>,
}

fn setup() -> T {
    setup_with(Options::default())
}

fn setup_with(options: Options) -> T {
    let root = fs::canonicalize(support::keep_dir())
        .expect("realpath")
        .display()
        .to_string();
    let dir = format!("{root}/threads/t1");
    fs::create_dir_all(&dir).expect("mkdir");
    let tokens = Rc::new(RefCell::new((160_000u64, iso_string(now_ms() - QUIET_MS))));
    let compactions = Rc::new(Cell::new(0u64));
    let size_calls: Rc<RefCell<Vec<SizeCall>>> = Rc::default();
    let size_error: Rc<RefCell<Option<CallError>>> = Rc::default();
    let projects = if options.no_project {
        Vec::new()
    } else {
        vec![project_with(|spec| {
            spec.dir = root.clone();
            spec.thread_harness.context_limit = options.context_limit;
        })]
    };
    let size: ContextSizeFn = {
        let (tokens, compactions, calls, error) = (
            Rc::clone(&tokens),
            Rc::clone(&compactions),
            Rc::clone(&size_calls),
            Rc::clone(&size_error),
        );
        Rc::new(move |harness, cwd, since, marker| {
            calls.borrow_mut().push(SizeCall {
                harness,
                cwd,
                since,
                marker,
            });
            let failure = error.borrow().clone();
            let (tokens, at) = tokens.borrow().clone();
            let compactions = compactions.get();
            Box::pin(async move {
                if let Some(failure) = failure {
                    return Err(failure);
                }
                Ok(Some(ContextSize {
                    tokens,
                    transcript: "/x.jsonl".into(),
                    at,
                    compactions,
                }))
            })
        })
    };
    let (env, panes) = scripted(projects, true, |deps| {
        deps.context_size = Some(Rc::clone(&size));
        if !options.throttled {
            deps.size_ms = Some(0);
        }
    });
    env.storage
        .record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "login".into(),
            repo: None,
            dir: dir.clone(),
            task: "Fix the login.".into(),
            created_by: "owner".into(),
            kind: options
                .discussion
                .then_some(fleet::storage::db::ThreadKind::Discussion),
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
            options.harness.unwrap_or("codex"),
            Some(&PaneFields {
                agent_name: "t1".into(),
                cwd: dir.clone(),
                thread: Some("t1".into()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
    if let Some(args) = &options.args {
        env.storage.set_session_args("s1", args).expect("args");
    }
    working(&env, "s1");
    T {
        env,
        panes,
        size,
        tokens,
        compactions,
        size_calls,
        size_error,
        note: format!("{root}/threads/t1.handoff.md"),
        dir,
    }
}

fn working(env: &Env, session: &str) {
    env.storage
        .set_thread_state(
            "t1",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some(session.into()),
                error: None,
            },
        )
        .expect("working");
}

impl T {
    async fn sweep(&self) {
        self.env.threads.sweep().await.expect("sweep");
    }

    /// A new threads module on the same storage and panes, as after a daemon restart.
    fn restart(&self) -> Rc<fleet::daemon::threads::Threads> {
        let (panes, size) = (Rc::clone(&self.panes), Rc::clone(&self.size));
        (self.env.restart)(&|deps| {
            deps.panes = Rc::new(scripted::Handle(Rc::clone(&panes)));
            deps.context_size = Some(Rc::clone(&size));
            deps.size_ms = Some(0);
        })
    }

    fn texts(&self) -> Vec<String> {
        self.panes.texts()
    }

    fn log(&self) -> Vec<String> {
        self.env.log()
    }

    /// Then a millisecond passes: a rotation in the same one would take this
    /// note for a new one.
    fn write_note(&self) {
        self.write_note_at(now_ms());
        skew_clock(1);
    }

    fn write_note_at(&self, at: i64) {
        fs::write(&self.note, "Done: the form. Left: the tests.").expect("write note");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&self.note)
            .expect("open note");
        file.set_modified(UNIX_EPOCH + Duration::from_millis(u64::try_from(at).expect("time")))
            .expect("mtime");
    }

    fn state(&self) -> ThreadState {
        self.env.thread("t1").state
    }

    /// The thread worked on after its note, then went quiet.
    fn worked_after_note(&self) {
        self.tokens.borrow_mut().1 = iso_string(now_ms() + 31_000);
        skew_clock(QUIET_MS + 31_000);
    }

    fn started_at(&self, session: &str) -> i64 {
        let session = self
            .env
            .storage
            .session(session)
            .expect("read")
            .expect("session");
        parse_ms(&session.started_at).expect("date")
    }

    fn ask(&self, id: &str, at: &str) -> fleet::storage::db::QuestionRecord {
        self.env
            .storage
            .record_question(&NewQuestion {
                id: id.into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "t1".into(),
                digest: id.into(),
                session_id: None,
                text: "Which?".into(),
                options: Vec::new(),
                created_at: at.into(),
            })
            .expect("question")
            .0
    }

    fn breaker(&self) -> Option<fleet::storage::db::QuestionRecord> {
        self.env
            .storage
            .latest_question(&QuestionFrom::Thread("t1".into()), "breaker:rotated")
            .expect("latest")
    }

    fn wakes(&self) -> usize {
        self.env.storage.pending_wakes("t1").expect("wakes").len()
    }

    fn starts(&self) -> usize {
        self.panes.start_count()
    }
}

fn now_iso() -> String {
    iso_string(now_ms())
}

fn answer(t: &T, id: &str, key: Option<&str>, text: Option<&str>) {
    t.env
        .storage
        .answer_question(
            id,
            &QuestionAnswer {
                key: key.map(str::to_string),
                text: text.map(str::to_string),
                at: now_iso(),
            },
        )
        .expect("answer");
}

fn tripped(t: &T) {
    let wakes: Vec<NewWake> = (1..=3)
        .map(|n| NewWake {
            head: None,
            key: format!("t1:rotated:s1:{n}"),
            rule: WakeRuleName::Rotated,
            event: "rotated".into(),
            cause: None,
            question_id: None,
            session_id: Some("s1".into()),
        })
        .collect();
    let rotated = t.env.storage.record_wakes("t1", &wakes).expect("wakes");
    let ids: Vec<i64> = rotated.iter().map(|wake| wake.id).collect();
    t.env
        .storage
        .finish_wake("t1", &ids, &[], "s1", ThreadState::Working)
        .expect("finish");
    t.tokens.borrow_mut().1 = iso_string(now_ms() + 1);
    skew_clock(QUIET_MS);
}

type Sweep = (
    fleet::daemon::tasks::Done,
    Rc<RefCell<Option<CallResult<()>>>>,
);

/// `const sweeping = t.threads.sweep()`: runs to its first await at once.
fn start_sweep(t: &T) -> Sweep {
    let result: Rc<RefCell<Option<CallResult<()>>>> = Rc::default();
    let done = {
        let (threads, result) = (Rc::clone(&t.env.threads), Rc::clone(&result));
        spawn_eager(async move {
            *result.borrow_mut() = Some(threads.sweep().await);
        })
    };
    (done, result)
}

// it: types neither the note request nor the reset while the input box holds a draft
#[test]
fn types_neither_the_note_request_nor_the_reset_while_the_input_box_holds_a_draft() {
    run(async {
        let t = setup();
        t.panes.set_screen("› half a sentence");
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        assert_eq!(
            t.log(),
            vec!["thread t1: rotation waits: the input box is not empty"]
        );
        t.panes.set_screen("›");
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains(NOTE_ASK));
        t.write_note();
        t.panes.set_screen("› another draft");
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 1);
        assert_eq!(t.wakes(), 0);
        t.panes.set_screen("›");
        t.sweep().await;
        assert_eq!(t.texts()[1], "/new");
    });
}

// it: asks the owner after 3 rotations in 30 minutes and rotates again only on continue
#[test]
fn asks_the_owner_after_3_rotations_in_30_minutes_and_rotates_again_only_on_continue() {
    run(async {
        let t = setup();
        tripped(&t);
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        let question = t.breaker().expect("question");
        assert_eq!(question.status.as_str(), "open");
        assert_eq!(
            question.text,
            "thread p1/login rotated 3 times in 30 min (last 160k), keep rotating?"
        );
        assert_eq!(
            question.options,
            vec![
                QuestionOption {
                    key: "continue".into(),
                    label: "Continue".into()
                },
                QuestionOption {
                    key: "stop".into(),
                    label: "Stop".into()
                },
            ]
        );
        assert_eq!(
            t.log(),
            vec![
                format!(
                    "breaker thread t1 tripped after 3 rotations in 30 min: question {}",
                    question.id
                ),
                format!(
                    "thread t1: rotation held by the breaker: question {}",
                    question.id
                ),
            ]
        );
        answer(&t, &question.id, Some("continue"), None);
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains(NOTE_ASK));
    });
}

// it: holds rotation for good once the owner stops it, in a later session too, and asks nothing again
#[test]
fn holds_rotation_for_good_once_the_owner_stops_it_in_a_later_session_too() {
    run(async {
        let t = setup();
        tripped(&t);
        t.sweep().await;
        let question = t.breaker().expect("question");
        answer(&t, &question.id, Some("stop"), None);
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: rotation stopped by the owner")
        );
        assert_eq!(t.breaker().map(|q| q.id), Some(question.id.clone()));
        tokio::time::sleep(Duration::from_millis(5)).await;
        t.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        t.env
            .storage
            .begin_session(
                "s2",
                t.env.run_id,
                "codex",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: t.dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        working(&t.env, "s2");
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        assert_eq!(t.breaker().map(|q| q.id), Some(question.id));
    });
}

// it: drops a pending note request once the owner stops rotation
#[test]
fn drops_a_pending_note_request_once_the_owner_stops_rotation() {
    run(async {
        let t = setup();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains(NOTE_ASK));
        let (question, _) = t
            .env
            .storage
            .record_question(&NewQuestion {
                id: "q-stop".into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "breaker:rotated".into(),
                digest: "d".into(),
                session_id: None,
                text: "keep rotating?".into(),
                options: vec![QuestionOption {
                    key: "stop".into(),
                    label: "Stop".into(),
                }],
                created_at: now_iso(),
            })
            .expect("question");
        answer(&t, &question.id, Some("stop"), None);
        t.write_note();
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.texts().len(), 1);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: rotation stopped by the owner")
        );
    });
}

// it: asks a thread past its limit for its note, then resets its pane and types the wake handoff with the note
#[test]
fn asks_a_thread_past_its_limit_for_its_note_then_resets_its_pane_and_types_the_wake_handoff() {
    run(async {
        let t = setup();
        t.tokens.borrow_mut().0 = 100_000;
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        assert_eq!(
            *t.size_calls.borrow(),
            vec![SizeCall {
                harness: "codex".into(),
                cwd: t.dir.clone(),
                since: t.started_at("s1") as f64,
                marker: "You are thread t1 of project p1 (login)".into(),
            }]
        );
        t.tokens.borrow_mut().0 = 160_000;
        t.sweep().await;
        let prompts = t.panes.prompts.borrow().clone();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].id, "s1");
        assert_eq!(
            prompts[0].text,
            format!(
                "{NOTE_ASK} Write your handoff note to {} now: what is done, what you tried and dropped, what is left to do. Keep the note under 300 words with short sections: Done, Checks, Blockers, Next, Links. Link to files, reports or PRs instead of pasting logs, diffs or transcripts. Once you are idle, a fresh context of this thread takes over from that note. When this folder holds a root PLAN.md, its `## Notes / Handoff` is your full handoff: keep it current there, and let the note give the plan's status and next step and point to it.",
                t.note
            )
        );
        assert_eq!(prompts[0].wait, Some(false));
        assert_eq!(
            t.log(),
            vec!["thread t1 rotates: over the limit (160k > 150k); its handoff note is asked"]
        );
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 1);
        t.write_note();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts[1], "/new");
        assert!(texts[2].contains(&format!("You are woken for:\n- {EVENT}\n")));
        assert_eq!(texts.len(), 3);
        let prompts = t.panes.prompts.borrow().clone();
        assert_eq!((prompts[1].id.as_str(), prompts[1].wait), ("s1", None));
        assert!(prompts[2].text.contains("Done: the form. Left: the tests."));
        assert_eq!(t.starts(), 0);
        assert_eq!(
            t.log()[1..],
            ["thread t1 rotated (160k)", "thread t1 woken: rotated"]
        );
        let thread = t.env.thread("t1");
        assert_eq!(thread.state, ThreadState::Working);
        assert_eq!(thread.session_id.as_deref(), Some("s1"));
        assert_eq!(t.wakes(), 0);
        let fence = t
            .env
            .storage
            .rotated_at("t1", "s1")
            .expect("rotated")
            .expect("fence");
        let fence_ms = parse_ms(&fence).expect("date");
        // The rotation can land in the note's millisecond, which reads as a fresh note.
        t.write_note_at(fence_ms - 1);
        t.tokens.borrow_mut().1 = iso_string(fence_ms - 1);
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 3);
        assert_eq!(
            t.size_calls.borrow().last().map(|call| call.since),
            Some(fence_ms as f64)
        );
        t.tokens.borrow_mut().1 = iso_string(fence_ms + 1);
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 3);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: rotation waits: its transcript moved in the last 10 min")
        );
        skew_clock(QUIET_MS);
        t.sweep().await;
        assert!(t.texts().last().expect("prompt").contains(NOTE_ASK));
    });
}

// it: rotates a thread that compacted 3 times even under its token limit, once idle and quiet, and not before
#[test]
fn rotates_a_thread_that_compacted_3_times_even_under_its_limit() {
    run(async {
        let t = setup();
        t.tokens.borrow_mut().0 = 90_000;
        t.compactions.set(2);
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        t.compactions.set(3);
        t.sweep().await;
        let prompts = t.panes.prompts.borrow().clone();
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].text.starts_with(
            "Your context is past its limit (compacted 3 times). Write your handoff note to "
        ));
        assert_eq!(
            t.log(),
            vec![
                "thread t1 rotates: over the limit (compacted 3 times); its handoff note is asked"
            ]
        );
        t.write_note();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts[1], "/new");
        assert!(texts[2].contains(
            "your context passed its limit (90k after repeated compactions); this is a fresh context"
        ));
        // The fresh context starts a transcript with no compaction: nothing more to do.
        t.compactions.set(0);
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 3);
    });
}

// it: waits for the transcript to be quiet before rotating a thread on its compactions
#[test]
fn holds_a_compaction_rotation_while_the_transcript_moves() {
    run(async {
        let t = setup();
        t.tokens.borrow_mut().0 = 90_000;
        t.tokens.borrow_mut().1 = iso_string(now_ms());
        t.compactions.set(5);
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        assert_eq!(
            t.log(),
            vec!["thread t1: rotation waits: its transcript moved in the last 10 min"]
        );
    });
}

// it: wakes a discussion past its limit with the discussion's handoff and its report line
#[test]
fn wakes_a_discussion_past_its_limit_with_the_discussions_handoff_and_its_report_line() {
    run(async {
        let t = setup_with(Options {
            discussion: true,
            ..Options::default()
        });
        t.sweep().await;
        t.write_note();
        t.sweep().await;
        let wake = t.texts().last().cloned().unwrap_or_default();
        let lines: Vec<&str> = wake.split('\n').collect();
        assert_eq!(
            lines[0],
            format!(
                "You are discussion t1 of project p1 (login), in {} (a folder, no repository).",
                t.dir
            )
        );
        assert!(lines.contains(&format!("- {EVENT}").as_str()));
        assert!(lines.iter().any(|line| line.starts_with(
            "When the discussion is over (the owner ends it, or you both reach its end), write its report to "
        )));
        assert!(!lines.contains(&"Work only in this folder."));
    });
}

// it: rotates on a note written earlier in the session after 30 s, and on no note after 10 min
#[test]
fn rotates_on_a_note_written_earlier_in_the_session_after_30_s_and_on_no_note_after_10_min() {
    run(async {
        let t = setup();
        skew_clock(2000);
        t.write_note();
        t.worked_after_note();
        t.sweep().await;
        assert_eq!(t.texts().len(), 1);
        skew_clock(29_000);
        t.sweep().await;
        assert_eq!(t.texts().len(), 1);
        skew_clock(1000);
        t.sweep().await;
        assert_eq!(t.texts()[1], "/new");
        let u = setup();
        u.sweep().await;
        skew_clock(9 * 60_000);
        u.sweep().await;
        assert_eq!(u.texts().len(), 1);
        skew_clock(60_000);
        u.sweep().await;
        assert_eq!(u.texts()[1], "/new");
        assert!(u.log().contains(
            &"thread t1: no handoff note in 10 min; rotating with the note as it is".to_string()
        ));
    });
}

// it: never counts a note that is a symlink or older than the session
#[test]
fn never_counts_a_note_that_is_a_symlink_or_older_than_the_session() {
    run(async {
        let t = setup();
        let elsewhere = format!("{}/note.md", support::keep_dir());
        fs::write(&elsewhere, "x").expect("write");
        std::os::unix::fs::symlink(&elsewhere, &t.note).expect("symlink");
        t.sweep().await;
        skew_clock(60_000);
        t.sweep().await;
        assert_eq!(t.texts().len(), 1);
        let u = setup();
        u.write_note_at(u.started_at("s1") - 5000);
        u.sweep().await;
        skew_clock(60_000);
        u.sweep().await;
        assert_eq!(u.texts().len(), 1);
    });
}

// it: rotates at once, with no note request, on a note written in this context within 30 s of the transcript's last write
#[test]
fn rotates_at_once_on_a_note_written_in_this_context_within_30_s_of_the_transcripts_last_write() {
    run(async {
        let t = setup();
        let at = now_ms();
        t.write_note_at(at);
        t.tokens.borrow_mut().1 = iso_string(at + 29_000);
        skew_clock(QUIET_MS + 29_000);
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts[0], "/new");
        assert!(texts[1].contains(&format!("You are woken for:\n- {EVENT}\n")));
        assert!(texts[1].contains("Done: the form. Left: the tests."));
        assert!(!texts.iter().any(|text| text.contains(NOTE_ASK)));
        assert_eq!(
            t.log(),
            vec![
                "thread t1 rotates: over the limit (160k > 150k); its handoff note is fresh",
                "thread t1 rotated (160k)",
                "thread t1 woken: rotated"
            ]
        );
        let u = setup();
        u.write_note();
        u.worked_after_note();
        u.sweep().await;
        assert_eq!(u.texts().len(), 1);
        assert!(u.texts()[0].contains(NOTE_ASK));
    });
}

// it: keeps the context of an agent for 30 s after a steer
#[test]
fn does_not_reset_a_context_just_given_a_steer() {
    run(async {
        let t = setup();
        let at = now_ms();
        t.write_note_at(at);
        t.tokens.borrow_mut().1 = iso_string(at + 29_000);
        skew_clock(QUIET_MS + 29_000);
        fleet::daemon::routing::steer(
            &t.env.storage,
            &fleet::peer::caller::Caller::Owner,
            Some(&json!({"id": "t1", "request": "Look again."})),
        )
        .expect("steer");
        t.env.threads.steered("t1");
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        assert_eq!(t.texts().len(), 1);
        t.sweep().await;
        assert_eq!(t.texts().len(), 1, "{:?}", t.texts());
        skew_clock(30_000);
        t.sweep().await;
        assert_eq!(t.texts()[1], "/new");
    });
}

// it: keeps no note request when the reset of a fresh-note rotation meets a dialog, so the next sweep checks again
#[test]
fn keeps_no_note_request_when_the_reset_of_a_fresh_note_rotation_meets_a_dialog() {
    run(async {
        let t = setup();
        *t.panes.reply_with.borrow_mut() = Some(Rc::new(|text| {
            if text == "/new" {
                return Ok(PanePromptResult::RuntimeError {
                    code: "agent_blocked".into(),
                    message: "dialog".into(),
                });
            }
            Ok(PanePromptResult::Settled {
                status: AgentStatus::Idle,
            })
        }));
        t.write_note();
        t.sweep().await;
        assert_eq!(t.texts(), ["/new"]);
        assert_eq!(t.wakes(), 0);
        t.sweep().await;
        assert_eq!(t.texts(), ["/new", "/new"]);
        let fresh = "thread t1 rotates: over the limit (160k > 150k); its handoff note is fresh";
        assert_eq!(t.log().iter().filter(|line| *line == fresh).count(), 1);
        assert_eq!(t.log().len(), 2);
        t.tokens.borrow_mut().1 = iso_string(now_ms());
        skew_clock(31_000);
        t.sweep().await;
        assert_eq!(t.texts(), ["/new", "/new"]);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: rotation waits: its transcript moved in the last 10 min")
        );
    });
}

fn outcome(index: usize) -> CallResult<PanePromptResult> {
    let herdr = |code: &str, message: &str| {
        Ok(PanePromptResult::RuntimeError {
            code: code.into(),
            message: message.into(),
        })
    };
    match index {
        0 => herdr("agent_prompt_stalled", "x"),
        1 => herdr("agent_not_found", "gone"),
        2 => herdr("herdr_failed", "boom"),
        3 => Ok(PanePromptResult::Settled {
            status: AgentStatus::Blocked,
        }),
        4 => Ok(PanePromptResult::Paused),
        _ => Err(CallError::other("pane gone")),
    }
}

// it: goes on after a stalled reset, and starts a fresh pane after any reset that does not settle
#[test]
fn goes_on_after_a_stalled_reset_and_starts_a_fresh_pane_after_any_reset_that_does_not_settle() {
    run(async {
        let lines = [
            "thread t1 rotated (160k)",
            "thread t1: cannot reset its context: agent_not_found: gone; starting a fresh pane",
            "thread t1: cannot reset its context: herdr_failed: boom; starting a fresh pane",
            "thread t1: cannot reset its context: it is blocked; starting a fresh pane",
            "thread t1: cannot reset its context: the fleet paused; starting a fresh pane",
            "thread t1: cannot reset its context: pane gone; starting a fresh pane",
        ];
        for (index, line) in lines.iter().enumerate() {
            let t = setup();
            let pausing = index == 4;
            {
                let storage = Rc::clone(&t.env.storage);
                *t.panes.reply_with.borrow_mut() = Some(Rc::new(move |text| {
                    if text != "/new" {
                        return Ok(PanePromptResult::Settled {
                            status: AgentStatus::Idle,
                        });
                    }
                    if pausing {
                        storage.set_paused(true).expect("pause");
                    }
                    outcome(index)
                }));
            }
            t.sweep().await;
            t.write_note();
            t.sweep().await;
            assert_eq!(t.log()[1], *line, "{index}");
            if pausing {
                assert_eq!(t.panes.ended(), vec!["s1"]);
                assert_eq!(t.starts(), 0);
                assert_eq!(t.log().len(), 2);
                t.env.storage.set_paused(false).expect("resume");
                t.tokens.borrow_mut().0 = 1000;
                t.sweep().await;
            }
            assert_eq!(
                t.log().last().map(String::as_str),
                Some("thread t1 woken: rotated"),
                "{index}"
            );
            let fresh = index > 0;
            assert_eq!(
                t.panes.ended(),
                if fresh { vec!["s1"] } else { vec![] },
                "{index}"
            );
            assert_eq!(t.starts(), usize::from(fresh), "{index}");
            let want = if fresh { "w1" } else { "s1" };
            assert_eq!(t.panes.prompt_ids().last().map(String::as_str), Some(want));
            assert_eq!(t.env.thread("t1").session_id.as_deref(), Some(want));
        }
    });
}

// it: keeps the wake pending when it cannot end a session whose reset failed, logged once in a row
#[test]
fn keeps_the_wake_pending_when_it_cannot_end_a_session_whose_reset_failed() {
    run(async {
        let t = setup();
        *t.panes.reply_with.borrow_mut() = Some(Rc::new(|text| {
            if text == "/new" {
                Ok(PanePromptResult::RuntimeError {
                    code: "herdr_failed".into(),
                    message: "boom".into(),
                })
            } else {
                Ok(PanePromptResult::Settled {
                    status: AgentStatus::Idle,
                })
            }
        }));
        *t.panes.end_error.borrow_mut() = Some(CallError::other("herdr down"));
        t.sweep().await;
        t.write_note();
        t.sweep().await;
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: cannot rotate: herdr down")
        );
        let wakes = t.env.storage.pending_wakes("t1").expect("wakes");
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].rule, WakeRuleName::Rotated);
        assert_eq!(wakes[0].session_id.as_deref(), Some("s1"));
        t.panes.set_status(WORKING);
        t.sweep().await;
        assert_eq!(
            t.log()
                .iter()
                .filter(|line| line.contains("cannot rotate"))
                .count(),
            1
        );
    });
}

// it: logs a refused note prompt once per error in a row and asks again on a later size read; a paused one waits
#[test]
fn logs_a_refused_note_prompt_once_per_error_in_a_row_and_asks_again_on_a_later_size_read() {
    run(async {
        let t = setup();
        let set = |reply: PanePromptResult| {
            *t.panes.reply_with.borrow_mut() = Some(Rc::new(move |_| Ok(reply.clone())));
        };
        set(PanePromptResult::RuntimeError {
            code: "agent_prompt_stalled".into(),
            message: "slow".into(),
        });
        t.sweep().await;
        t.sweep().await;
        assert_eq!(
            t.log(),
            vec!["thread t1: cannot rotate: agent_prompt_stalled: slow"]
        );
        set(PanePromptResult::Paused);
        t.sweep().await;
        assert_eq!(t.log().len(), 1);
        set(PanePromptResult::Settled {
            status: AgentStatus::Idle,
        });
        t.sweep().await;
        assert!(
            t.log()
                .last()
                .expect("log")
                .contains("its handoff note is asked")
        );
        t.sweep().await;
        assert_eq!(t.texts().len(), 4);
    });
}

// it: drops the asked note when the thread gets a wake or another session
#[test]
fn drops_the_asked_note_when_the_thread_gets_a_wake_or_another_session() {
    run(async {
        let u = setup();
        u.sweep().await;
        u.env
            .storage
            .begin_session(
                "s2",
                u.env.run_id,
                "codex",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: u.dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        working(&u.env, "s2");
        u.write_note_at(u.started_at("s2") - 1);
        u.sweep().await;
        assert!(u.texts()[1].contains(NOTE_ASK));
        assert_eq!(u.panes.prompt_ids()[1], "s2");
        let v = setup();
        v.sweep().await;
        v.env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "k".into(),
                    rule: WakeRuleName::ChecksFailed,
                    event: "lint".into(),
                    cause: None,
                    question_id: None,
                    session_id: Some("s1".into()),
                }],
            )
            .expect("wake");
        v.panes.set_status(WORKING);
        v.sweep().await;
        v.panes.set_status(IDLE);
        v.write_note();
        v.worked_after_note();
        v.sweep().await;
        assert!(!v.texts().iter().any(|text| text == "/new"));
    });
}

// it: forgets the asked note when the thread blocks on a question, and asks again at once as a Blocked thread rotates
#[test]
fn forgets_the_asked_note_when_the_thread_blocks_on_a_question_and_asks_again_at_once() {
    run(async {
        let t = setup();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains(NOTE_ASK));
        let question = t.ask("q1", &now_iso());
        t.env
            .threads
            .questioned("t1", &question.id)
            .expect("questioned");
        assert_eq!(t.state(), ThreadState::Blocked);
        t.sweep().await;
        assert_eq!(
            t.texts()
                .iter()
                .filter(|text| text.starts_with(NOTE_ASK))
                .count(),
            2
        );
        assert!(!t.texts().iter().any(|text| text == "/new"));
        assert!(!t.log().join("\n").contains("no handoff note in 10 min"));
    });
}

// it: skips a thread whose pane is not idle, whose project is gone, or while paused, and reads the size once a minute
#[test]
fn skips_a_thread_whose_pane_is_not_idle_whose_project_is_gone_or_while_paused() {
    run(async {
        let t = setup_with(Options {
            throttled: true,
            ..Options::default()
        });
        t.panes.set_status(WORKING);
        t.sweep().await;
        t.panes.set_status(BLOCKED);
        t.sweep().await;
        assert!(t.size_calls.borrow().is_empty());
        t.env.storage.set_paused(true).expect("pause");
        t.panes.set_status(IDLE);
        t.sweep().await;
        assert!(t.size_calls.borrow().is_empty());
        t.env.storage.set_paused(false).expect("resume");
        t.tokens.borrow_mut().0 = 1000;
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.size_calls.borrow().len(), 1);
        skew_clock(60_000);
        t.sweep().await;
        assert_eq!(t.size_calls.borrow().len(), 2);
        let u = setup_with(Options {
            no_project: true,
            ..Options::default()
        });
        u.sweep().await;
        assert!(u.size_calls.borrow().is_empty());
    });
}

// it: abandons the rotation for a question asked while the pane was read, asks again at the next sweep, and ignores a failed size read
#[test]
fn abandons_the_rotation_for_a_question_asked_during_the_step_and_ignores_a_failed_size_read() {
    run(async {
        let t = setup();
        *t.size_error.borrow_mut() = Some(CallError::other("unreadable"));
        t.sweep().await;
        assert!(t.texts().is_empty());
        *t.size_error.borrow_mut() = None;
        t.sweep().await;
        let gate = Gate::default();
        *t.panes.state_gate.borrow_mut() = Some(gate.clone());
        let (sweeping, result) = start_sweep(&t);
        t.ask("q1", "2026-10-17T00:00:00.000Z");
        let second = t.ask("q2", "2026-10-17T00:00:00.000Z");
        answer(&t, "q2", None, Some("this"));
        let second = t
            .env
            .storage
            .question(&second.id)
            .expect("read")
            .expect("question");
        t.env.threads.answered("t1", &second).expect("answered");
        t.write_note();
        gate.open();
        sweeping.wait().await;
        assert!(matches!(result.borrow().as_ref(), Some(Ok(()))));
        assert!(!t.texts().iter().any(|text| text == "/new"));
        assert_eq!(t.state(), ThreadState::Blocked);
        *t.panes.state_gate.borrow_mut() = None;
        t.worked_after_note();
        t.sweep().await;
        assert!(!t.texts().iter().any(|text| text == "/new"));
        assert!(t.texts().last().expect("prompt").contains(NOTE_ASK));
        assert_eq!(t.wakes(), 0);
    });
}

// it: logs an unreadable context size once per cause, keeps the thread running and logs a returning cause again
#[test]
fn logs_an_unreadable_context_size_once_per_cause_and_changes_nothing_else() {
    run(async {
        let t = setup();
        assert_eq!(t.state(), ThreadState::Working);
        *t.size_error.borrow_mut() = Some(CallError::other("reader: task 7 panicked"));
        t.sweep().await;
        *t.size_error.borrow_mut() = Some(CallError::other("reader: task 9 panicked"));
        t.sweep().await;
        assert_eq!(
            t.log(),
            vec!["thread t1: context size unreadable: reader: task 7 panicked"]
        );
        *t.size_error.borrow_mut() = Some(CallError::other("disk full"));
        t.sweep().await;
        *t.size_error.borrow_mut() = Some(CallError::other("line 12 failed"));
        t.sweep().await;
        *t.size_error.borrow_mut() = Some(CallError::other("line 340 failed"));
        t.sweep().await;
        assert_eq!(
            t.log(),
            vec![
                "thread t1: context size unreadable: reader: task 7 panicked",
                "thread t1: context size unreadable: disk full",
                "thread t1: context size unreadable: line 12 failed",
                "thread t1: context size unreadable: line 340 failed",
            ]
        );
        *t.size_error.borrow_mut() = None;
        t.tokens.borrow_mut().0 = 1000;
        t.sweep().await;
        *t.size_error.borrow_mut() = Some(CallError::other("line 340 failed"));
        t.sweep().await;
        assert_eq!(t.log().len(), 5);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: context size unreadable: line 340 failed")
        );
        assert!(t.texts().is_empty());
        assert_eq!(t.state(), ThreadState::Working);
    });
}

// it: logs a pane it cannot read once in a row, silently while stopping
#[test]
fn logs_a_pane_it_cannot_read_once_in_a_row_silently_while_stopping() {
    run(async {
        let t = setup();
        let gate = Gate::default();
        gate.reject(CallError::other("herdr down"));
        *t.panes.state_gate.borrow_mut() = Some(gate);
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.log(), vec!["thread t1: cannot rotate: herdr down"]);
        let u = setup();
        let gate = Gate::default();
        *u.panes.state_gate.borrow_mut() = Some(gate.clone());
        let (sweeping, _) = start_sweep(&u);
        let stopping = {
            let threads = Rc::clone(&u.env.threads);
            spawn_eager(async move { threads.stop().await })
        };
        gate.reject(CallError::other("herdr down"));
        sweeping.wait().await;
        stopping.wait().await;
        assert!(u.log().is_empty());
    });
}

// it: reports a storage error as fatal through the sweep, from the size read, the reset and the close
#[test]
fn reports_a_storage_error_as_fatal_through_the_sweep_from_the_size_read_the_reset_and_the_close() {
    run(async {
        let is_storage = |result: CallResult<()>| match result {
            Err(CallError::Storage(_)) => true,
            other => panic!("{other:?}"),
        };
        let t = setup();
        *t.size_error.borrow_mut() = Some(fixtures::storage_error());
        assert!(is_storage(t.env.threads.sweep().await));
        let u = setup();
        *u.panes.reply_with.borrow_mut() = Some(Rc::new(|text| {
            if text == "/new" {
                Err(fixtures::storage_error())
            } else {
                Ok(PanePromptResult::Settled {
                    status: AgentStatus::Idle,
                })
            }
        }));
        u.sweep().await;
        u.write_note();
        assert!(is_storage(u.env.threads.sweep().await));
        let v = setup();
        *v.panes.reply_with.borrow_mut() = Some(Rc::new(|text| {
            Ok(PanePromptResult::Settled {
                status: if text == "/new" {
                    AgentStatus::Blocked
                } else {
                    AgentStatus::Idle
                },
            })
        }));
        *v.panes.end_error.borrow_mut() = Some(fixtures::storage_error());
        v.sweep().await;
        v.write_note();
        assert!(is_storage(v.env.threads.sweep().await));
    });
}

// it: rotates a thread past its limit in its own pane: the note request, /clear, then the wake handoff with the note
#[test]
fn rotates_a_thread_past_its_limit_in_its_own_pane_the_note_request_clear_then_the_wake_handoff() {
    run(async {
        let project_dir = support::keep_dir();
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = fixtures::bound_herdr(&fake.binary, &fake.dir);
        let home = support::keep_dir();
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n[homes]\nclaude = \"{home}\"\n",
                node_path().display(),
                herdr.display(),
                harness.display()
            )),
            agents: None,
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {project_dir}\nthreadHarness:\n  kind: claude"
                )),
            )]),
        });
        let setup = Setup::with_fleet(fleet);
        let lines: Rc<RefCell<Vec<String>>> = Rc::default();
        let mut options = setup.options();
        {
            let lines = Rc::clone(&lines);
            options.log = Some(Rc::new(move |line: &str| {
                lines.borrow_mut().push(line.to_string());
            }));
        }
        options.thread_sweep_ms = Some(50);
        options.thread_size_ms = Some(50);
        let daemon = start_daemon(options).await.expect("start");
        let socket = setup.socket();
        let started = tokio::task::spawn_blocking(move || {
            fleet::client::request(
                &socket,
                &json!({
                    "method": "thread-start",
                    "params": { "project": "p1", "slug": "login", "task": "Fix the login." }
                }),
                30_000,
            )
        })
        .await
        .expect("join")
        .expect("request");
        let id = started["result"]["thread"]
            .as_str()
            .expect("id")
            .to_string();
        let dir = started["result"]["dir"].as_str().expect("dir").to_string();
        let began = format!("thread {id} started in {dir}");
        let logged = |line: &str| lines.borrow().iter().any(|logged| logged == line);
        wait_for(|| logged(&began), 20_000).await;
        let encoded = Regex::new("[^A-Za-z0-9]")
            .expect("pattern")
            .replace_all(&dir, "-")
            .into_owned();
        let transcripts = format!("{home}/projects/{encoded}");
        fs::create_dir_all(&transcripts).expect("mkdir");
        let opening = fake
            .calls()
            .iter()
            .find(|call| {
                call.first().map(String::as_str) == Some("agent")
                    && call.get(1).map(String::as_str) == Some("prompt")
            })
            .and_then(|call| call.get(3).cloned())
            .expect("opening");
        assert!(opening.contains(&format!("You are thread {id} of project p1 (login)")));
        let turn = |tokens: u64| {
            json!({
                "type": "assistant",
                "isSidechain": false,
                "cwd": dir,
                "message": {
                    "role": "assistant",
                    "usage": {
                        "input_tokens": 2000,
                        "cache_creation_input_tokens": 8000,
                        "cache_read_input_tokens": tokens,
                        "output_tokens": 1000,
                    },
                },
            })
            .to_string()
        };
        let user =
            |text: &str| json!({ "type": "user", "message": { "content": text } }).to_string();
        fs::write(
            format!("{transcripts}/t1.jsonl"),
            format!("{}\n{}\n", user(&opening), turn(149_000)),
        )
        .expect("write");
        fs::write(
            format!("{transcripts}/worker.jsonl"),
            format!("{}\n{}\n", user("Read common.md"), turn(290_000)),
        )
        .expect("write");
        skew_clock(QUIET_MS);
        let asked =
            format!("thread {id} rotates: over the limit (160k > 150k); its handoff note is asked");
        wait_for(|| logged(&asked), 20_000).await;
        let note = format!("{project_dir}/threads/{id}.handoff.md");
        fs::write(&note, "Left: the tests.").expect("note");
        fs::File::options()
            .write(true)
            .open(&note)
            .and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_millis(now_ms() as u64)))
            .expect("note time");
        let woken = format!("thread {id} woken: rotated");
        wait_for(|| logged(&woken), 20_000).await;
        assert!(logged(&format!("thread {id} rotated (160k)")));
        let calls = fake.calls();
        let is = |call: &Vec<String>, verb: &str| {
            call.first().map(String::as_str) == Some("agent")
                && call.get(1).map(String::as_str) == Some(verb)
        };
        assert_eq!(calls.iter().filter(|call| is(call, "start")).count(), 1);
        let prompts: Vec<(String, String)> = calls
            .iter()
            .filter(|call| is(call, "prompt"))
            .map(|call| {
                (
                    call.get(2).cloned().unwrap_or_default(),
                    call.get(3).cloned().unwrap_or_default(),
                )
            })
            .collect();
        let pane = &prompts[0].0;
        let reset = prompts
            .iter()
            .position(|(_, text)| text == "/clear")
            .expect("reset");
        assert!(reset > 0);
        assert_eq!(&prompts[reset].0, pane);
        let wake = prompts[reset + 1..]
            .iter()
            .find(|(_, text)| text.contains("You are woken for:"))
            .expect("wake");
        assert_eq!(&wake.0, pane);
        assert!(
            wake.1
                .contains("You are woken for:\n- your context passed its limit (160k > 150k)")
        );
        assert!(wake.1.contains("Left: the tests."));
        let log = fs::read_to_string(fake.dir.join("calls.jsonl")).expect("calls");
        assert!(log.contains("Your context is past its limit"));
        daemon.stop().await.expect("stop");
        let _: Option<Value> = None;
    });
}

fn blocked_with_question(t: &T) {
    let question = t.ask("q1", &now_iso());
    t.env
        .threads
        .questioned("t1", &question.id)
        .expect("questioned");
    assert_eq!(t.state(), ThreadState::Blocked);
}

// it: rotates a Blocked thread whose pane is idle, tells it about its open question and keeps it Blocked
#[test]
fn rotates_a_blocked_thread_with_an_open_question_and_names_the_question_in_the_wake() {
    run(async {
        let t = setup();
        blocked_with_question(&t);
        t.sweep().await;
        assert!(t.texts()[0].contains(NOTE_ASK));
        t.write_note();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts.len(), 3);
        assert_eq!(texts[1], "/new");
        assert!(texts[2].contains(&format!(
            "- {EVENT}; your question q1 is still open: \"Which?\"; withdraw it if it is stale (fleet withdraw-question q1)\n"
        )));
        assert_eq!(t.state(), ThreadState::Blocked);
        assert_eq!(t.wakes(), 0);
        assert_eq!(t.starts(), 0);
    });
}

// it: leaves a Blocked thread alone while its pane shows a dialog
#[test]
fn leaves_a_blocked_thread_alone_while_its_pane_shows_a_dialog() {
    run(async {
        let t = setup();
        blocked_with_question(&t);
        t.panes.set_status(BLOCKED);
        t.sweep().await;
        t.sweep().await;
        assert!(t.texts().is_empty());
        assert!(t.panes.ended().is_empty());
        assert_eq!(t.wakes(), 0);
    });
}

// it: postpones the rotation when herdr refuses the reset for a dialog: pane kept, wake dropped, retried by a later sweep
#[test]
fn postpones_the_rotation_when_the_reset_finds_a_dialog_and_retries_on_a_later_sweep() {
    run(async {
        let t = setup();
        let refuse = Rc::new(RefCell::new(true));
        {
            let refuse = Rc::clone(&refuse);
            *t.panes.reply_with.borrow_mut() = Some(Rc::new(move |text| {
                if text == "/new" && *refuse.borrow() {
                    return Ok(PanePromptResult::RuntimeError {
                        code: "agent_blocked".into(),
                        message: "dialog".into(),
                    });
                }
                Ok(PanePromptResult::Settled {
                    status: AgentStatus::Idle,
                })
            }));
        }
        t.sweep().await;
        t.write_note();
        t.sweep().await;
        assert_eq!(t.texts().len(), 2);
        assert_eq!(t.texts()[1], "/new");
        assert!(t.panes.ended().is_empty());
        assert_eq!(t.starts(), 0);
        assert_eq!(t.wakes(), 0);
        assert_eq!(t.env.thread("t1").session_id.as_deref(), Some("s1"));
        assert_eq!(t.state(), ThreadState::Working);
        assert_eq!(
            t.log().last().map(String::as_str),
            Some("thread t1: its pane shows a dialog; the rotation waits")
        );
        *refuse.borrow_mut() = false;
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(
            texts
                .last()
                .map(String::as_str)
                .map(|text| text.contains(EVENT)),
            Some(true)
        );
        assert_eq!(texts.iter().filter(|text| *text == "/new").count(), 2);
        assert_eq!(
            texts.iter().filter(|text| text.contains(NOTE_ASK)).count(),
            1
        );
        assert!(t.panes.ended().is_empty());
        assert_eq!(t.wakes(), 0);
    });
}

// it: types no reset when an answer settles the thread while the step reads its pane
#[test]
fn types_no_reset_when_an_answer_settles_the_thread_while_the_step_reads_its_pane() {
    run(async {
        let t = setup();
        t.ask("q1", &now_iso());
        t.sweep().await;
        t.write_note();
        let threads = Rc::clone(&t.env.threads);
        *t.panes.state_fn.borrow_mut() = Some(Rc::new(move || {
            let threads = Rc::clone(&threads);
            Box::pin(async move {
                threads.questioned("t1", "q1").expect("questioned");
                Ok(IDLE)
            })
        }));
        t.sweep().await;
        assert_eq!(t.state(), ThreadState::Blocked);
        assert!(!t.texts().iter().any(|text| text == "/new"));
        assert_eq!(t.wakes(), 0);
    });
}

// it: types no reset when an answer to one of two open questions lands during the step, and asks for the note again
#[test]
fn types_no_reset_when_an_answer_to_one_of_two_questions_lands_while_the_step_reads_its_pane() {
    run(async {
        let t = setup();
        t.ask("q1", &now_iso());
        t.ask("q2", &now_iso());
        t.env.threads.questioned("t1", "q1").expect("questioned");
        t.env.threads.questioned("t1", "q2").expect("questioned");
        t.sweep().await;
        assert!(t.texts()[0].contains(NOTE_ASK));
        t.write_note();
        let threads = Rc::clone(&t.env.threads);
        let storage = Rc::clone(&t.env.storage);
        *t.panes.state_fn.borrow_mut() = Some(Rc::new(move || {
            let (threads, storage) = (Rc::clone(&threads), Rc::clone(&storage));
            Box::pin(async move {
                let answer = QuestionAnswer {
                    key: None,
                    text: Some("a".into()),
                    at: now_iso(),
                };
                storage.answer_question("q1", &answer).expect("answer");
                let answered = storage.question("q1").expect("read").expect("question");
                threads.answered("t1", &answered).expect("answered");
                Ok(IDLE)
            })
        }));
        t.sweep().await;
        assert_eq!(t.state(), ThreadState::Blocked);
        assert!(!t.texts().iter().any(|text| text == "/new"));
        assert_eq!(t.wakes(), 0);
        *t.panes.state_fn.borrow_mut() = None;
        t.worked_after_note();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(
            texts.iter().filter(|text| text.contains(NOTE_ASK)).count(),
            2
        );
        assert!(!texts.iter().any(|text| text == "/new"));
    });
}

#[test]
fn custom_non_round_context_limit_reports_exact_token_counts_in_handoff_and_wake_notices() {
    run(async {
        let t = setup_with(Options {
            context_limit: Some(4_999),
            ..Options::default()
        });
        *t.tokens.borrow_mut() = (5_000, iso_string(now_ms() - QUIET_MS));
        t.sweep().await;
        let ask = t.texts().first().cloned().expect("handoff ask");
        assert!(
            ask.contains("Your context is past its limit (5000 > 4999)."),
            "unexpected handoff prompt: {ask}"
        );
        assert!(
            t.log()
                .iter()
                .any(|line| line.contains("over the limit (5000 > 4999)")),
            "unexpected rotate log: {:?}",
            t.log()
        );
        t.write_note();
        t.sweep().await;
        let texts = t.texts();
        let wake = texts.last().expect("wake notice");
        assert!(
            wake.contains("your context passed its limit (5000 > 4999); this is a fresh context"),
            "unexpected wake notice: {wake}"
        );
    });
}

// it: asks for the note again when a question moved during a reset refused for a dialog
#[test]
fn asks_for_the_note_again_when_a_question_moved_during_a_reset_refused_for_a_dialog() {
    run(async {
        let t = setup();
        t.ask("q1", &now_iso());
        t.ask("q2", &now_iso());
        t.env.threads.questioned("t1", "q1").expect("questioned");
        t.env.threads.questioned("t1", "q2").expect("questioned");
        let (threads, storage) = (Rc::clone(&t.env.threads), Rc::clone(&t.env.storage));
        let refuse = Rc::new(RefCell::new(true));
        {
            let refuse = Rc::clone(&refuse);
            *t.panes.reply_with.borrow_mut() = Some(Rc::new(move |text| {
                if text == "/new" && *refuse.borrow() {
                    *refuse.borrow_mut() = false;
                    let answer = QuestionAnswer {
                        key: None,
                        text: Some("a".into()),
                        at: now_iso(),
                    };
                    storage.answer_question("q1", &answer).expect("answer");
                    let answered = storage.question("q1").expect("read").expect("question");
                    threads.answered("t1", &answered).expect("answered");
                    return Ok(PanePromptResult::RuntimeError {
                        code: "agent_blocked".into(),
                        message: "dialog".into(),
                    });
                }
                Ok(PanePromptResult::Settled {
                    status: AgentStatus::Idle,
                })
            }));
        }
        t.sweep().await;
        t.write_note();
        t.sweep().await;
        assert_eq!(t.texts().iter().filter(|text| *text == "/new").count(), 1);
        t.worked_after_note();
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(
            texts.iter().filter(|text| text.contains(NOTE_ASK)).count(),
            2
        );
        assert_eq!(texts.iter().filter(|text| *text == "/new").count(), 1);
    });
}

// it: remembers a note request across a daemon restart: no second ask, a held ask stays held
#[test]
fn remembers_a_note_request_across_a_daemon_restart_and_holds_an_ask_for_the_thread() {
    run(async {
        let t = setup();
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 1);
        let recorded = t.env.storage.handoff_asks().expect("asks");
        assert_eq!(recorded.len(), 1);
        assert_eq!(
            (recorded[0].thread.as_str(), recorded[0].session.as_str()),
            ("t1", "s1")
        );
        assert_eq!(recorded[0].tokens, 160_000);
        let threads = t.restart();
        threads.sweep().await.expect("sweep");
        assert_eq!(t.panes.prompt_count(), 1);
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
                created_at: now_iso(),
                deadline_at: iso_string(now_ms() + 3_600_000),
            })
            .expect("ask");
        threads.sweep().await.expect("sweep");
        assert_eq!(t.panes.prompt_count(), 1);
        assert!(
            !t.texts()
                .iter()
                .any(|text| text.contains("How far are you?"))
        );
    });
}

// it: counts the 10 min of a remembered note request from the recorded time, and a rotation clears it
#[test]
fn counts_the_10_min_of_a_remembered_note_request_from_the_recorded_time_and_a_rotation_clears_it()
{
    run(async {
        let t = setup();
        t.sweep().await;
        skew_clock(9 * 60_000);
        let threads = t.restart();
        threads.sweep().await.expect("sweep");
        assert_eq!(t.texts().len(), 1);
        skew_clock(60_000);
        threads.sweep().await.expect("sweep");
        assert_eq!(t.texts()[1], "/new");
        assert!(t.env.storage.handoff_asks().expect("asks").is_empty());
        let session = t.env.storage.session("s1").expect("read").expect("row");
        assert_eq!(session.thread.as_deref(), Some("t1"));
    });
}

fn claude_screen(t: &T) {
    let rule = "─".repeat(20);
    t.panes
        .set_screen(&format!("{rule}\n❯\n{rule}\n  ⏵⏵ bypass permissions on"));
}

fn named(harness: &'static str, args: &[&str]) -> T {
    let t = setup_with(Options {
        harness: Some(harness),
        args: Some(args.iter().map(|arg| (*arg).to_string()).collect()),
        ..Options::default()
    });
    if harness == "claude" {
        claude_screen(&t);
    }
    t
}

async fn rotate(t: &T) {
    t.sweep().await;
    t.write_note();
    t.sweep().await;
}

// it: types neither the note request nor the reset while a claude thread's background work still runs
#[test]
fn types_neither_the_note_request_nor_the_reset_while_a_claude_threads_background_work_still_runs()
{
    run(async {
        let t = named("claude", &[]);
        let rule = "─".repeat(20);
        let running = format!(
            "✻ Worked for 36s · done 3:36 PM · 1 shell still running\n\n{rule}\n❯\n{rule}\n  ⏵⏵ bypass permissions on"
        );
        t.panes.set_screen(&running);
        t.sweep().await;
        assert_eq!(t.panes.prompt_count(), 0);
        assert_eq!(
            t.log(),
            vec!["thread t1: rotation waits: 1 shell still running in the background"]
        );
        claude_screen(&t);
        t.sweep().await;
        let texts = t.texts();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains(NOTE_ASK));
        t.write_note();
        t.panes.set_screen(&running);
        t.sweep().await;
        assert_eq!(t.texts().len(), 1);
        claude_screen(&t);
        t.sweep().await;
        assert!(t.texts().len() > 1);
    });
}

// it: types /rename with the pane's title between the reset and the wake handoff of a Claude thread
#[test]
fn types_rename_with_the_panes_title_between_the_clear_and_the_wake_handoff_of_a_claude_thread() {
    run(async {
        let t = named("claude", &["--name", "fleet:p1/login"]);
        rotate(&t).await;
        let texts = t.texts();
        assert_eq!(texts.len(), 4);
        assert_eq!(texts[1], "/clear");
        assert_eq!(texts[2], "/rename fleet:p1/login");
        assert!(texts[3].contains("You are woken for:"));
        assert_eq!(t.log()[1], "thread t1 rotated (160k)");
    });
}

// it: still types the handoff after a stalled or failed rename, logs a failure and never resets twice
#[test]
fn still_types_the_handoff_after_a_stalled_or_failed_rename_logs_a_failure_and_never_resets_twice()
{
    run(async {
        for (index, code) in ["agent_prompt_stalled", "herdr_failed"].iter().enumerate() {
            let t = named("claude", &["-n", "fleet:chief-of-staff"]);
            let code = (*code).to_string();
            *t.panes.reply_with.borrow_mut() = Some(Rc::new(move |text| {
                if text.starts_with("/rename") {
                    return Ok(PanePromptResult::RuntimeError {
                        code: code.clone(),
                        message: "boom".into(),
                    });
                }
                Ok(PanePromptResult::Settled {
                    status: AgentStatus::Idle,
                })
            }));
            rotate(&t).await;
            let texts = t.texts();
            assert_eq!(texts.len(), 4, "{index}");
            assert_eq!(texts.iter().filter(|text| *text == "/clear").count(), 1);
            assert_eq!(texts[2], "/rename fleet:chief-of-staff");
            assert!(texts[3].contains("You are woken for:"), "{index}");
            let failures: Vec<String> = t
                .log()
                .into_iter()
                .filter(|line| line.contains("cannot rename"))
                .collect();
            if index == 0 {
                assert!(failures.is_empty());
            } else {
                assert_eq!(
                    failures,
                    ["thread t1: cannot rename its pane after the reset: herdr_failed: boom"]
                );
            }
            assert_eq!(t.starts(), 0, "{index}");
        }
    });
}

// it: types no rename for a codex thread or a Claude thread without a recorded name
#[test]
fn types_no_rename_for_a_codex_thread_or_a_claude_thread_without_a_recorded_name() {
    run(async {
        for t in [
            named("codex", &["--name", "fleet:p1/login"]),
            named("claude", &["--model", "x"]),
            {
                let t = setup_with(Options {
                    harness: Some("claude"),
                    ..Options::default()
                });
                claude_screen(&t);
                t
            },
        ] {
            rotate(&t).await;
            let texts = t.texts();
            assert_eq!(texts.len(), 3);
            assert!(!texts.iter().any(|text| text.starts_with("/rename")));
        }
    });
}
