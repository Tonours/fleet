//! The steps of a thread (migration 69): stage and wait rows written by SQLite
//! triggers, the sample they feed, and the `progress` of the board snapshot.

mod common;

use common::database::open_storage;
use common::support::run;
use common::temp_dir;
use fleet::board::model::{BoardThread, Snapshot};
use fleet::board::topic::{Stage, thread_stage, topics};
use fleet::config::schema::FleetSpec;
use fleet::daemon::asks::thread_view;
use fleet::daemon::board::{BoardDeps, board_snapshot};
use fleet::daemon::panes::PaneStatus;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    Checkout, EventChanges, EventKind, MIGRATIONS, NewEvent, NewQuestion, NewThread, NewTick,
    NewWake, OwnerPr, OwnerPrReview, OwnerReviewState, PrState, QuestionAnswer, QuestionFrom,
    Resolved, SampleKey, SpecialistStart, Storage, ThreadFields, ThreadPr, ThreadResolution,
    ThreadState, ThreadStep, TickItems, TickOutcome, WakeRuleName,
};
use fleet::time::{iso_string, now_ms};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("fleet.sqlite")
}

fn thread(id: &str) -> NewThread {
    NewThread {
        id: id.to_string(),
        project: "p1".to_string(),
        slug: "s".to_string(),
        repo: None,
        dir: format!("/d/{id}"),
        task: "do it".to_string(),
        created_by: "owner".to_string(),
        kind: None,
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    }
}

fn question(id: &str, thread: &str, chain: &str, session: Option<&str>) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from: QuestionFrom::Thread(thread.to_string()),
        project: Some("p1".to_string()),
        chain: chain.to_string(),
        digest: id.to_string(),
        session_id: session.map(str::to_string),
        text: "Ship it?".to_string(),
        options: Vec::new(),
        created_at: "2026-10-16T00:00:00.000Z".to_string(),
    }
}

fn answer() -> QuestionAnswer {
    QuestionAnswer {
        key: None,
        text: Some("yes".into()),
        at: "2026-10-16T00:01:00.000Z".into(),
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    storage: Storage,
}

fn fixture() -> Fixture {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = open_storage(&path).expect("open");
    storage.record_thread(&thread("t1")).expect("thread");
    Fixture {
        _dir: dir,
        path,
        storage,
    }
}

fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).expect("raw");
    conn.execute_batch("PRAGMA foreign_keys = ON")
        .expect("pragma");
    conn
}

fn values(storage: &Storage, id: &str, kind: &str) -> Vec<String> {
    storage
        .thread_steps(id)
        .expect("steps")
        .into_iter()
        .filter(|step| step.kind == kind)
        .map(|step| step.value)
        .collect()
}

fn stages(storage: &Storage) -> Vec<String> {
    values(storage, "t1", "stage")
}

fn waits(storage: &Storage) -> Vec<String> {
    values(storage, "t1", "wait")
}

fn pr(waiting: Option<&str>) -> ThreadPr {
    ThreadPr {
        number: 7,
        url: "https://github.com/o/r/pull/7".into(),
        state: PrState::Open,
        waiting: waiting.map(str::to_string),
    }
}

fn working(storage: &Storage, id: &str) {
    storage
        .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
        .expect("working");
}

fn resolved(resolution: ThreadResolution, kept: Option<&str>) -> Resolved {
    Resolved {
        resolution,
        head: None,
        kept: kept.map(str::to_string),
    }
}

#[test]
fn a_new_thread_starts_at_progress_and_every_producer_writes_its_row() {
    let f = fixture();
    let s = &f.storage;
    let first = s.thread_steps("t1").expect("steps");
    assert_eq!(first.len(), 1);
    assert_eq!(
        (first[0].kind.as_str(), first[0].value.as_str()),
        ("stage", "progress")
    );
    assert!(
        first[0].at.ends_with('Z') && first[0].at.len() == 24,
        "{}",
        first[0].at
    );
    working(s, "t1");
    assert_eq!(stages(s), ["progress"], "same stage, no row");
    s.set_thread_pr("t1", Some(&pr(Some("checks running"))))
        .expect("pr");
    s.set_thread_pr("t1", Some(&pr(Some("checks failed"))))
        .expect("pr");
    s.set_thread_pr("t1", Some(&pr(Some("awaiting review"))))
        .expect("pr");
    s.set_thread_pr("t1", Some(&pr(Some("draft")))).expect("pr");
    s.set_thread_pr("t1", Some(&pr(None))).expect("pr");
    s.set_thread_ready("t1", Some("head")).expect("ready");
    s.set_thread_ready("t1", None).expect("ready");
    assert_eq!(
        stages(s),
        [
            "progress", "checks", "review", "progress", "review", "progress"
        ]
    );
    s.set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
        .expect("failed");
    working(s, "t1");
    assert_eq!(&stages(s)[6..], ["failed", "progress"]);
    s.set_thread_pr("t1", None).expect("pr");
    assert_eq!(stages(s).len(), 8, "a PR cleared at progress adds none");
}

#[test]
fn two_changes_in_one_statement_keep_both_ordered_by_seq() {
    let f = fixture();
    let conn = raw(&f.path);
    conn.execute_batch(
        "BEGIN; UPDATE threads SET pr_number = 1, pr_url = 'u', pr_state = 'OPEN', pr_waiting = 'checks running' WHERE id = 't1'; UPDATE threads SET pr_waiting = 'awaiting review' WHERE id = 't1'; COMMIT",
    )
    .expect("two");
    let steps = f.storage.thread_steps("t1").expect("steps");
    let seqs: Vec<i64> = steps.iter().map(|step| step.seq).collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(stages(&f.storage), ["progress", "checks", "review"]);
}

#[test]
fn the_trigger_stage_equals_thread_stage_over_the_column_matrix() {
    let f = fixture();
    let conn = raw(&f.path);
    let name = |stage: Stage| match stage {
        Stage::Progress => "progress",
        Stage::Checks => "checks",
        Stage::Review => "review",
        Stage::Done => "done",
        Stage::Failed => "failed",
        other => panic!("{other:?}"),
    };
    let prs: Vec<(Option<i64>, Option<&str>, Option<&str>)> = {
        let mut list = vec![
            (None, None, None),
            (Some(1), None, Some("OPEN")),
            (Some(1), Some("u"), None),
            (None, Some("u"), Some("OPEN")),
        ];
        for state in ["OPEN", "CLOSED", "MERGED"] {
            list.push((Some(1), Some("u"), Some(state)));
        }
        list
    };
    let waitings = [
        None,
        Some("checks running"),
        Some("checks failed"),
        Some("draft"),
        Some("awaiting review"),
        Some("changes requested"),
        Some("approved, waiting for a merge"),
        Some("other"),
    ];
    let mut checked = 0;
    for state in ["working", "blocked", "sleeping", "failed", "resolved"] {
        for kept in [None, Some("dirty")] {
            for (number, url, pr_state) in &prs {
                for waiting in waitings {
                    for ready in [None, Some("h")] {
                        conn.execute(
                            "UPDATE threads SET state = ?, kept = ?, pr_number = ?, pr_url = ?, pr_state = ?, pr_waiting = ?, pr_ready = ?, resolution = CASE WHEN ?1 = 'resolved' THEN 'owner' END, resolved_at = CASE WHEN ?1 = 'resolved' THEN '2026-01-01T00:00:00.000Z' END WHERE id = 't1'",
                            params![state, kept, number, url, pr_state, waiting, ready],
                        )
                        .expect("update");
                        let record = f.storage.thread("t1").expect("read").expect("row");
                        let view = thread_view(&f.storage, &record).expect("view");
                        let board: BoardThread = serde_json::from_value(view).expect("thread");
                        let last = stages(&f.storage).pop().expect("a row");
                        assert_eq!(
                            last,
                            name(thread_stage(&board)),
                            "{state} {kept:?} {number:?} {url:?} {pr_state:?} {waiting:?} {ready:?}"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 5 * 2 * 7 * 8 * 2);
}

#[test]
fn resolve_and_kept_record_done_or_failed() {
    let f = fixture();
    let s = &f.storage;
    working(s, "t1");
    s.resolve_thread("t1", &resolved(ThreadResolution::Owner, Some("dirty")))
        .expect("resolve");
    assert_eq!(stages(s), ["progress", "failed"]);
    s.set_thread_kept("t1", None).expect("clear");
    s.set_thread_kept("t1", Some("again")).expect("set");
    s.set_thread_kept("t1", None).expect("clear");
    assert_eq!(stages(s), ["progress", "failed", "done", "failed", "done"]);
    s.record_thread(&thread("t2")).expect("thread");
    working(s, "t2");
    s.resolve_thread("t2", &resolved(ThreadResolution::Done, None))
        .expect("resolve");
    assert_eq!(values(s, "t2", "stage"), ["progress", "done"]);
}

#[test]
fn waits_open_with_the_first_escalated_question_and_close_with_the_last() {
    let f = fixture();
    let s = &f.storage;
    working(s, "t1");
    s.ask_question(&question("q1", "t1", "c1", None), false, false)
        .expect("ask");
    assert!(waits(s).is_empty(), "an unescalated question opens none");
    s.escalate_question("q1", "text", None, "2026-10-16T00:00:30.000Z")
        .expect("escalate");
    s.ask_question(&question("q2", "t1", "c2", None), false, false)
        .expect("ask");
    s.escalate_question("q2", "text", None, "2026-10-16T00:00:40.000Z")
        .expect("escalate");
    assert_eq!(waits(s), ["open"]);
    s.answer_question("q1", &answer()).expect("answer");
    assert_eq!(waits(s), ["open"], "one is still open");
    s.withdraw_question("q2").expect("withdraw");
    assert_eq!(waits(s), ["open", "closed"]);
    s.ask_question(&question("q2", "t1", "c2", None), false, false)
        .expect("reopen");
    assert_eq!(
        waits(s),
        ["open", "closed"],
        "a reopen opens none until escalated"
    );
    s.escalate_question("q2", "text", None, "2026-10-16T00:02:00.000Z")
        .expect("escalate");
    assert_eq!(waits(s), ["open", "closed", "open"]);
}

#[test]
fn a_question_nobody_escalated_never_opens_a_wait() {
    let f = fixture();
    let s = &f.storage;
    s.ask_question(&question("q1", "t1", "c1", None), true, false)
        .expect("ask");
    s.answer_question_by("q1", &answer(), "coordinator")
        .expect("answer");
    assert!(waits(s).is_empty());
    assert_eq!(stages(s), ["progress"]);
}

#[test]
fn session_replacement_resolve_and_the_relay_withdraw_each_close_a_wait() {
    let f = fixture();
    let s = &f.storage;
    let run = s.begin_run(1).expect("run").0.id;
    s.begin_session("s1", run, "claude", None, None, None, None)
        .expect("session");
    s.begin_session("s2", run, "claude", None, None, None, None)
        .expect("session");
    s.ask_question(&question("q1", "t1", "c1", Some("s1")), false, false)
        .expect("ask");
    s.escalate_question("q1", "text", None, "2026-10-16T00:00:30.000Z")
        .expect("escalate");
    assert_eq!(waits(s), ["open"]);
    s.ask_question(&question("q2", "t1", "c1", Some("s2")), false, false)
        .expect("ask");
    assert_eq!(
        waits(s),
        ["open", "closed"],
        "the new session replaced the question"
    );
    working(s, "t1");
    s.ask_question(&question("q3", "t1", "c3", None), false, false)
        .expect("ask");
    s.escalate_question("q3", "text", None, "2026-10-16T00:00:40.000Z")
        .expect("escalate");
    s.resolve_thread("t1", &resolved(ThreadResolution::Owner, None))
        .expect("resolve");
    assert_eq!(waits(s), ["open", "closed", "open", "closed"]);
    assert_eq!(stages(s).last().map(String::as_str), Some("done"));
    s.record_thread(&thread("t3")).expect("thread");
    s.ask_question(&question("r1", "t3", "relay:x", None), false, false)
        .expect("ask");
    s.escalate_question("r1", "text", None, "2026-10-16T00:00:50.000Z")
        .expect("escalate");
    assert_eq!(values(s, "t3", "wait"), ["open"]);
    let mut owner = question("o1", "t3", "plan", None);
    owner.digest = "o1".into();
    s.ask_owner(&owner, None).expect("ask owner");
    assert_eq!(
        values(s, "t3", "wait"),
        ["open", "closed", "open"],
        "the relay question left, the owner question opened"
    );
}

fn steps_of(storage: &Storage, id: &str) -> Vec<(i64, String, String)> {
    storage
        .thread_steps(id)
        .expect("steps")
        .into_iter()
        .map(|step| (step.seq, step.kind, step.value))
        .collect()
}

fn open_wait(f: &Fixture) {
    working(&f.storage, "t1");
    f.storage
        .ask_question(&question("q1", "t1", "c1", None), false, false)
        .expect("ask");
    f.storage
        .escalate_question("q1", "text", None, "2026-10-16T00:00:30.000Z")
        .expect("escalate");
}

#[test]
fn a_business_write_failing_after_the_trigger_fired_rolls_its_rows_back() {
    let f = fixture();
    open_wait(&f);
    let before = steps_of(&f.storage, "t1");
    assert_eq!(before.len(), 2, "progress and the open wait");
    raw(&f.path)
        .execute_batch(
            "CREATE TRIGGER test_refuse_withdraw BEFORE UPDATE OF status ON questions WHEN NEW.status = 'withdrawn' BEGIN SELECT RAISE(ABORT, 'forced'); END",
        )
        .expect("trigger");
    let refused = f
        .storage
        .resolve_thread("t1", &resolved(ThreadResolution::Owner, None));
    assert!(refused.is_err(), "{refused:?}");
    let conn = raw(&f.path);
    let state: String = conn
        .query_row("SELECT state FROM threads WHERE id = 't1'", [], |row| {
            row.get(0)
        })
        .expect("state");
    assert_eq!(state, "working", "the thread update rolled back too");
    assert_eq!(steps_of(&f.storage, "t1"), before, "no done row, no close");
    conn.execute_batch("DROP TRIGGER test_refuse_withdraw")
        .expect("drop");
    f.storage
        .resolve_thread("t1", &resolved(ThreadResolution::Owner, None))
        .expect("resolve");
    assert_eq!(stages(&f.storage), ["progress", "done"]);
    assert_eq!(waits(&f.storage), ["open", "closed"]);
}

#[test]
fn a_refused_step_insert_refuses_the_thread_write() {
    let f = fixture();
    let conn = raw(&f.path);
    conn.execute_batch(
        "CREATE TRIGGER test_refuse_step BEFORE INSERT ON thread_steps WHEN NEW.value IN ('checks', 'open', 'new') BEGIN SELECT RAISE(ABORT, 'steps refused'); END",
    )
    .expect("trigger");
    let before = steps_of(&f.storage, "t1");
    let refused = f
        .storage
        .set_thread_pr("t1", Some(&pr(Some("checks running"))));
    assert!(refused.is_err(), "{refused:?}");
    let record = f.storage.thread("t1").expect("read").expect("row");
    assert!(record.pr.is_none(), "the PR columns did not change");
    assert_eq!(steps_of(&f.storage, "t1"), before);
    working(&f.storage, "t1");
    f.storage
        .ask_question(&question("q1", "t1", "c1", None), false, false)
        .expect("ask");
    let refused = f
        .storage
        .escalate_question("q1", "text", None, "2026-10-16T00:00:30.000Z");
    assert!(refused.is_err(), "{refused:?}");
    let escalated: Option<String> = conn
        .query_row(
            "SELECT escalated_at FROM questions WHERE id = 'q1'",
            [],
            |row| row.get(0),
        )
        .expect("question");
    assert_eq!(escalated, None, "the escalation rolled back");
    assert!(waits(&f.storage).is_empty());
    conn.execute_batch(
        "DROP TRIGGER test_refuse_step; CREATE TRIGGER test_refuse_first BEFORE INSERT ON thread_steps WHEN NEW.thread = 'new' BEGIN SELECT RAISE(ABORT, 'steps refused'); END",
    )
    .expect("trigger");
    let refused = f.storage.record_thread(&thread("new"));
    assert!(refused.is_err(), "{refused:?}");
    assert!(f.storage.thread("new").expect("read").is_none());
    assert!(f.storage.thread_steps("new").expect("steps").is_empty());
}

#[test]
fn a_failed_check_constraint_leaves_no_row() {
    let f = fixture();
    let refused = raw(&f.path).execute(
        "UPDATE threads SET state = 'bogus', pr_number = 1 WHERE id = 't1'",
        [],
    );
    assert!(refused.is_err());
    assert_eq!(stages(&f.storage), ["progress"]);
}

#[test]
fn pruning_a_thread_removes_its_rows_and_a_thread_from_before_the_migration_gains_none() {
    let dir = temp_dir();
    let path = db_path(&dir);
    let old = raw(&path);
    for migration in &MIGRATIONS[..68] {
        old.execute_batch(migration).expect("migrate");
    }
    old.execute_batch(
        "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES ('old', 'p1', 's', '/d', 't', 'working', 'owner', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'); PRAGMA user_version = 68;",
    )
    .expect("old thread");
    drop(old);
    let s = open_storage(&path).expect("open");
    s.set_thread_pr("old", Some(&pr(Some("checks running"))))
        .expect("pr");
    s.resolve_thread("old", &resolved(ThreadResolution::Owner, None))
        .expect("resolve");
    assert!(s.thread_steps("old").expect("steps").is_empty());
    s.record_thread(&thread("t1")).expect("thread");
    assert_eq!(stages(&s), ["progress"]);
    raw(&path)
        .execute("DELETE FROM threads WHERE id = 't1'", [])
        .expect("delete");
    assert!(s.thread_steps("t1").expect("steps").is_empty());
    s.close().expect("close");
    let again = Storage::open(&path).expect("reopen");
    again.record_thread(&thread("t2")).expect("thread");
    assert_eq!(values(&again, "t2", "stage"), ["progress"]);
    let version: i64 = raw(&path)
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, fleet::storage::db::SCHEMA_VERSION);
}

fn wake(key: &str) -> NewWake {
    NewWake {
        head: None,
        key: key.to_string(),
        rule: WakeRuleName::ChecksFailed,
        event: "lint".to_string(),
        cause: None,
        question_id: None,
        session_id: None,
    }
}

#[test]
fn a_specialist_pr_thread_records_its_pr_stage_once_in_the_admission_transaction() {
    let f = fixture();
    let s = &f.storage;
    let url = "https://github.com/o/r/pull/7";
    let head = "a".repeat(40);
    let at = "2026-11-11T10:00:00.000Z";
    let id = s
        .apply_events(
            &EventChanges {
                prs: vec![OwnerPr {
                    conflict: None,
                    repo: "o/r".into(),
                    number: 7,
                    url: url.into(),
                    title: "Seven".into(),
                    draft: false,
                    ready: false,
                    red: Some(head.clone()),
                    seen: vec![],
                    review: Some(OwnerPrReview {
                        head: head.clone(),
                        state: OwnerReviewState::Pending,
                        approvals: vec![],
                        feedback: false,
                        feedback_at: None,
                        observed_at: 1,
                    }),
                }],
                events: vec![NewEvent {
                    kind: EventKind::Red,
                    subject: "o/r#7".into(),
                    thread: None,
                    body: serde_json::json!({"repo": "o/r", "number": 7, "url": url, "head": head, "branch": "fix/7"}),
                }],
                ..Default::default()
            },
            at,
        )
        .expect("event")
        .remove(0);
    let tick = NewTick {
        id: "event-tick".into(),
        agent: "backend".into(),
        trigger: "events".into(),
        slot: at.into(),
        admitted_at: at.into(),
    };
    s.admit_event_tick(
        &tick,
        &TickItems {
            events: vec![id.clone()],
            ..Default::default()
        },
    )
    .expect("tick");
    s.end_tick(&tick.id, TickOutcome::Ok, None, at)
        .expect("end");
    assert!(s.claim_event(&id, at, at).expect("claim"));
    let event = s.event(&id).expect("read").expect("event");
    let guard = SpecialistStart::for_event(
        &event,
        Some(&tick.id),
        "backend",
        &[Checkout {
            project: "p1".into(),
            dir: "/repo".into(),
            upstream: Some("o/r".into()),
        }],
    );
    let record = s
        .record_specialist_pr_thread(&thread("w1"), &guard)
        .expect("admit");
    assert_eq!(record.pr.as_ref().map(|pr| pr.number), Some(7));
    assert_eq!(
        values(s, "w1", "stage"),
        ["progress"],
        "the PR stage, one row"
    );
    let again = s.record_specialist_pr_thread(&thread("w2"), &guard);
    assert!(again.is_err(), "the event is bound: {again:?}");
    assert!(s.thread("w2").expect("read").is_none());
    assert!(s.thread_steps("w2").expect("steps").is_empty());
    assert_eq!(values(s, "w1", "stage"), ["progress"]);
}

#[test]
fn sleep_interrupted_keeps_the_pr_stage_and_a_refused_sleep_writes_nothing() {
    let f = fixture();
    let s = &f.storage;
    working(s, "t1");
    s.set_thread_pr("t1", Some(&pr(Some("checks running"))))
        .expect("pr");
    let before = steps_of(s, "t1");
    assert!(s.sleep_interrupted("t1", &wake("w:1")).expect("sleep"));
    assert_eq!(steps_of(s, "t1"), before, "sleeping changes no stage");
    assert!(!s.sleep_interrupted("t1", &wake("w:2")).expect("again"));
    assert_eq!(steps_of(s, "t1"), before);
    s.resolve_thread("t1", &resolved(ThreadResolution::Owner, None))
        .expect("resolve");
    let done = steps_of(s, "t1");
    assert_eq!(done.last().map(|row| row.2.as_str()), Some("done"));
    assert!(!s.sleep_interrupted("t1", &wake("w:3")).expect("resolved"));
    assert_eq!(steps_of(s, "t1"), done);
}

#[test]
fn finish_wake_returns_a_failed_thread_to_its_pr_stage_and_adds_nothing_otherwise() {
    let f = fixture();
    let s = &f.storage;
    let run = s.begin_run(1).expect("run").0.id;
    s.begin_session("s1", run, "claude", None, None, None, None)
        .expect("session");
    working(s, "t1");
    s.set_thread_pr("t1", Some(&pr(Some("awaiting review"))))
        .expect("pr");
    s.set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
        .expect("failed");
    assert_eq!(stages(s), ["progress", "review", "failed"]);
    s.finish_wake("t1", &[], &[], "s1", ThreadState::Working)
        .expect("wake");
    assert_eq!(stages(s), ["progress", "review", "failed", "review"]);
    s.finish_wake("t1", &[], &[], "s1", ThreadState::Blocked)
        .expect("wake");
    s.finish_wake("t1", &[], &[], "s1", ThreadState::Working)
        .expect("wake");
    assert_eq!(
        stages(s),
        ["progress", "review", "failed", "review"],
        "working and blocked are the same stage"
    );
    s.set_thread_pr("t1", None).expect("pr");
    s.set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
        .expect("failed");
    s.finish_wake("t1", &[], &[], "s1", ThreadState::Working)
        .expect("wake");
    assert_eq!(&stages(s)[4..], ["progress", "failed", "progress"]);
}

#[test]
fn an_ignored_insert_writes_no_step() {
    let f = fixture();
    let s = &f.storage;
    open_wait(&f);
    let before = steps_of(s, "t1");
    let (_, created) = s
        .ask_question(&question("q1", "t1", "c1", None), false, false)
        .expect("ask again");
    assert!(!created, "the same chain and digest is ignored");
    assert_eq!(steps_of(s, "t1"), before);
    let duplicate = s.record_thread(&thread("t1"));
    assert!(duplicate.is_err(), "a thread id is unique");
    assert_eq!(steps_of(s, "t1"), before);
}

const TRIGGERS: [&str; 6] = [
    "thread_steps_question_delete",
    "thread_steps_question_insert",
    "thread_steps_question_update",
    "thread_steps_thread_delete",
    "thread_steps_thread_insert",
    "thread_steps_thread_update",
];

fn triggers(path: &Path) -> Vec<String> {
    let conn = raw(path);
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'thread_steps%' ORDER BY name")
        .expect("prepare");
    stmt.query_map([], |row| row.get(0))
        .expect("query")
        .map(|name| name.expect("name"))
        .collect()
}

#[test]
fn the_six_triggers_exist_fresh_and_after_the_upgrade_from_an_older_version() {
    let f = fixture();
    assert_eq!(triggers(&f.path), TRIGGERS);
    for from in [66_usize, 68] {
        let dir = temp_dir();
        let path = db_path(&dir);
        let old = raw(&path);
        for migration in &MIGRATIONS[..from] {
            old.execute_batch(migration).expect("migrate");
        }
        old.execute_batch(&format!(
            "INSERT INTO threads (id, project, slug, dir, task, state, created_by, created_at, updated_at) VALUES ('old', 'p1', 's', '/d', 't', 'working', 'owner', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'); INSERT INTO questions (id, from_thread, project, chain, digest, text, options, status, created_at, escalated_at) VALUES ('oq', 'old', 'p1', 'c', 'oq', 'Ship it?', '[]', 'open', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:10.000Z'); PRAGMA user_version = {from};",
        ))
        .expect("old rows");
        assert!(triggers(&path).is_empty());
        drop(old);
        let s = Storage::open(&path).expect("upgrade");
        assert_eq!(triggers(&path), TRIGGERS, "from {from}");
        s.answer_question("oq", &answer()).expect("answer");
        s.ask_question(&question("oq2", "old", "c2", None), false, false)
            .expect("ask");
        s.escalate_question("oq2", "text", None, "2026-10-16T00:00:30.000Z")
            .expect("escalate");
        s.withdraw_question("oq2").expect("withdraw");
        assert!(
            s.thread_steps("old").expect("steps").is_empty(),
            "a thread from before the migration gains no row from its questions"
        );
        let version: i64 = raw(&path)
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, fleet::storage::db::SCHEMA_VERSION, "from {from}");
    }
}

fn key() -> SampleKey {
    SampleKey {
        project: "p1".into(),
        kind: "thread".into(),
        repo: false,
        pr: false,
    }
}

/// A resolved thread `id` with rows, the way the columns say.
fn finished(f: &Fixture, id: &str, set: &str, at: &str) {
    f.storage.record_thread(&thread(id)).expect("thread");
    raw(&f.path)
        .execute(
            &format!("UPDATE threads SET state = 'resolved', resolved_at = ?, {set} WHERE id = ?"),
            params![at, id],
        )
        .expect("resolve");
}

fn sample(f: &Fixture, key: &SampleKey) -> Vec<Vec<ThreadStep>> {
    f.storage.step_sample(key, 20).expect("sample")
}

#[test]
fn the_sample_keeps_only_comparable_resolved_threads() {
    let cases: [(&str, &str, SampleKey, usize); 9] = [
        ("resolution = 'done'", "same", key(), 5),
        (
            "resolution = 'done'",
            "kind",
            SampleKey {
                kind: "discussion".into(),
                ..key()
            },
            0,
        ),
        (
            "resolution = 'done'",
            "project",
            SampleKey {
                project: "p2".into(),
                ..key()
            },
            0,
        ),
        (
            "resolution = 'done'",
            "repo",
            SampleKey {
                repo: true,
                ..key()
            },
            0,
        ),
        ("resolution = 'closed'", "closed", key(), 0),
        ("resolution = 'owner'", "owner", key(), 0),
        ("resolution = 'done', kept = 'dirty'", "kept", key(), 0),
        (
            "resolution = 'done'",
            "needs a PR",
            SampleKey { pr: true, ..key() },
            0,
        ),
        (
            "resolution = 'merged', pr_number = 3",
            "merged",
            SampleKey { pr: true, ..key() },
            5,
        ),
    ];
    for (set, label, key, want) in cases {
        let f = fixture();
        for index in 0..5 {
            finished(
                &f,
                &format!("r{index}"),
                set,
                &format!("2026-01-0{}T00:00:00.000Z", index + 1),
            );
        }
        assert_eq!(sample(&f, &key).len(), want, "{label}");
    }
    let f = fixture();
    for index in 0..5 {
        finished(
            &f,
            &format!("r{index}"),
            "resolution = 'merged', pr_number = 3",
            "2026-01-01T00:00:00.000Z",
        );
    }
    assert_eq!(
        sample(&f, &key()).len(),
        5,
        "a merged PR also fits a thread without one"
    );
}

#[test]
fn threads_without_recorded_rows_give_no_sample_and_the_latest_twenty_win() {
    let f = fixture();
    for index in 0..5 {
        finished(
            &f,
            &format!("r{index}"),
            "resolution = 'done'",
            "2026-01-01T00:00:00.000Z",
        );
    }
    raw(&f.path)
        .execute("DELETE FROM thread_steps WHERE thread LIKE 'r%'", [])
        .expect("clear");
    assert!(sample(&f, &key()).is_empty());
    let f = fixture();
    for index in 1..=21 {
        finished(
            &f,
            &format!("r{index:02}"),
            "resolution = 'done'",
            &format!("2026-01-01T00:00:{index:02}.000Z"),
        );
    }
    let picked = sample(&f, &key());
    assert_eq!(picked.len(), 20);
    let oldest = f.storage.thread_steps("r01").expect("steps")[0].seq;
    assert!(picked.iter().all(|rows| rows[0].seq != oldest));
    assert!(picked[0][0].seq > picked[1][0].seq, "newest first");
    let f = fixture();
    for index in 1..=21 {
        finished(
            &f,
            &format!("r{index:02}"),
            "resolution = 'done'",
            "2026-01-01T00:00:00.000Z",
        );
    }
    let picked = sample(&f, &key());
    assert_eq!(picked.len(), 20);
    let first = |id: &str| f.storage.thread_steps(id).expect("steps")[0].seq;
    assert_eq!(picked[0][0].seq, first("r21"), "the highest id wins a tie");
    assert_eq!(picked[19][0].seq, first("r02"));
    assert!(
        picked.iter().all(|rows| rows[0].seq != first("r01")),
        "the lowest id is the one left out"
    );
}

fn spec() -> FleetSpec {
    FleetSpec {
        timezone: "UTC".into(),
        agents: Vec::new(),
        projects: Vec::new().into(),
    }
}

fn deps(storage: &Rc<Storage>) -> BoardDeps {
    BoardDeps {
        github_orgs: vec![],
        storage: Rc::clone(storage),
        worker: None,
        fleet: spec(),
        pane_state: Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Idle)) })),
        blocked_since: Rc::new(|_| None),
        pending: None,
        untrusted: None,
        reviews: None,
        pr_reviews: None,
        routines: None,
        recap_at: Vec::new(),
        prs: None,
        homes: None,
        turns: Default::default(),
        pid: 1,
        started_at: iso_string(now_ms()),
        rss_bytes: Rc::new(|| 0),
        now: None,
        mode: None,
    }
}

fn snapshot(storage: &Rc<Storage>) -> Value {
    let board = deps(storage);
    run(async { board_snapshot(&board).await }).expect("snapshot")
}

#[test]
fn the_snapshot_carries_progress_and_a_resolved_thread_ends_at_done_without_an_estimate() {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(db_path(&dir)).expect("open"));
    for index in 0..5 {
        let id = format!("h{index}");
        storage.record_thread(&thread(&id)).expect("thread");
        working(&storage, &id);
        storage
            .resolve_thread(&id, &resolved(ThreadResolution::Done, None))
            .expect("resolve");
    }
    storage.record_thread(&thread("live")).expect("thread");
    working(&storage, "live");
    storage
        .set_thread_pr("live", Some(&pr(Some("checks running"))))
        .expect("pr");
    let live = snapshot(&storage);
    let row = live["threads"]["items"]
        .as_array()
        .expect("threads")
        .iter()
        .find(|row| row["id"] == "live")
        .expect("live row");
    assert_eq!(
        row["progress"]["visits"],
        serde_json::json!(["progress", "checks"])
    );
    assert_eq!(row["progress"]["waiting"], false);
    for name in ["progress", "checks", "review"] {
        assert!(row["progress"]["activeMs"][name].is_i64(), "{name}");
    }
    assert_eq!(
        row["progress"]["sample"], 0,
        "no merged PR among the history"
    );
    assert!(row["progress"]["estimate"].is_null());
    storage.set_thread_pr("live", None).expect("pr");
    let open = snapshot(&storage);
    let row = open["threads"]["items"][0].clone();
    assert_eq!(row["progress"]["sample"], 5);
    let estimate = &row["progress"]["estimate"];
    for name in ["elapsedMs", "remainingMs", "percent"] {
        assert!(estimate[name].is_i64(), "{name}");
    }
    assert!(estimate["late"].is_boolean());
    storage
        .resolve_thread("live", &resolved(ThreadResolution::Done, None))
        .expect("resolve");
    let after = snapshot(&storage);
    let recent = after["recent"]["items"]
        .as_array()
        .expect("recent")
        .iter()
        .find(|row| row["id"] == "live")
        .expect("recent row")
        .clone();
    let visits = recent["progress"]["visits"].as_array().expect("visits");
    assert_eq!(visits.last().expect("last"), "done");
    assert!(recent["progress"]["estimate"].is_null());
    let parsed = Snapshot::from_value(after.clone()).expect("parses");
    let member = parsed
        .recent
        .items
        .iter()
        .find(|t| t.id == "live")
        .expect("member");
    assert_eq!(
        member.progress.as_ref().map(|p| p.visits.last().cloned()),
        Some(Some("done".to_string()))
    );
    let mut stripped = after;
    for list in ["recent", "threads"] {
        for row in stripped[list]["items"].as_array_mut().expect("items") {
            row.as_object_mut().expect("row").remove("progress");
        }
    }
    let old = Snapshot::from_value(stripped).expect("a snapshot without progress parses");
    assert!(old.recent.items.iter().all(|t| t.progress.is_none()));
}

#[test]
fn a_kept_thread_outside_the_lists_keeps_its_trail() {
    let dir = temp_dir();
    let storage = Rc::new(open_storage(db_path(&dir)).expect("open"));
    storage.record_thread(&thread("kept")).expect("thread");
    working(&storage, "kept");
    storage
        .resolve_thread("kept", &resolved(ThreadResolution::Done, Some("dirty")))
        .expect("resolve");
    for index in 0..100 {
        storage
            .record_thread(&thread(&format!("w{index}")))
            .expect("thread");
    }
    let mut board = deps(&storage);
    let later = now_ms() + 25 * 60 * 60 * 1000;
    board.now = Some(Rc::new(move || later));
    let value = run(async { board_snapshot(&board).await }).expect("snapshot");
    for list in ["recent", "threads"] {
        let items = value[list]["items"].as_array().expect("items");
        assert!(items.iter().all(|row| row["id"] != "kept"), "{list}");
    }
    let row = value["needsYou"]["kept"]["items"]
        .as_array()
        .expect("kept")
        .iter()
        .find(|row| row["id"] == "kept")
        .expect("kept row")
        .clone();
    let visits = row["progress"]["visits"].as_array().expect("visits");
    assert_eq!(visits.last().expect("last"), "failed");
    assert!(row["progress"]["estimate"].is_null());
    let parsed = Snapshot::from_value(value).expect("parses");
    let member = parsed
        .needs_you
        .kept
        .items
        .iter()
        .find(|t| t.id == "kept")
        .expect("member");
    assert_eq!(
        member.progress.as_ref().map(|p| p.visits.last().cloned()),
        Some(Some("failed".to_string()))
    );
    let topic = topics(&parsed)
        .list
        .into_iter()
        .find(|topic| topic.members.iter().any(|m| m.thread.id == "kept"))
        .expect("kept topic");
    assert!(topic.members.iter().all(|m| m.thread.progress.is_some()));
}

/// Redates the stage rows of `id`, in `seq` order, to `base` plus `minutes`.
fn redate(path: &Path, id: &str, base: i64, minutes: &[i64]) {
    let conn = raw(path);
    let seqs: Vec<i64> = conn
        .prepare("SELECT seq FROM thread_steps WHERE thread = ?1 AND kind = 'stage' ORDER BY seq")
        .expect("prepare")
        .query_map(params![id], |row| row.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("seqs");
    assert_eq!(seqs.len(), minutes.len(), "{id}");
    for (seq, minute) in seqs.iter().zip(minutes) {
        conn.execute(
            "UPDATE thread_steps SET at = ?1 WHERE seq = ?2",
            params![iso_string(base + minute * 60_000), seq],
        )
        .expect("redate");
    }
}

#[test]
fn a_merged_pr_leaves_only_the_current_step_in_the_estimate() {
    finishing_leaves_only_the_current_step(PrState::Merged);
}

#[test]
fn a_closed_pr_leaves_only_the_current_step_in_the_estimate() {
    finishing_leaves_only_the_current_step(PrState::Closed);
}

fn finishing_leaves_only_the_current_step(state: PrState) {
    let dir = temp_dir();
    let path = db_path(&dir);
    let storage = Rc::new(open_storage(&path).expect("open"));
    let base = now_ms() - 60 * 60_000;
    for index in 0..5 {
        let id = format!("h{index}");
        storage.record_thread(&thread(&id)).expect("thread");
        working(&storage, &id);
        for waiting in ["checks running", "awaiting review"] {
            storage
                .set_thread_pr(&id, Some(&pr(Some(waiting))))
                .expect("pr");
        }
        storage
            .resolve_thread(&id, &resolved(ThreadResolution::Merged, None))
            .expect("resolve");
        redate(&path, &id, base, &[0, 10, 20, 40]);
    }
    storage.record_thread(&thread("live")).expect("thread");
    working(&storage, "live");
    storage
        .set_thread_pr("live", Some(&pr(Some("checks running"))))
        .expect("pr");
    let finished = ThreadPr {
        state,
        waiting: None,
        ..pr(None)
    };
    storage
        .set_thread_pr("live", Some(&finished))
        .expect("finished");
    redate(&path, "live", base, &[0, 5, 10]);
    let mut board = deps(&storage);
    let at = base + 11 * 60_000;
    board.now = Some(Rc::new(move || at));
    let value = run(async { board_snapshot(&board).await }).expect("snapshot");
    let row = value["threads"]["items"]
        .as_array()
        .expect("threads")
        .iter()
        .find(|row| row["id"] == "live")
        .expect("live row")
        .clone();
    assert_eq!(row["progress"]["sample"], 5);
    assert_eq!(
        row["progress"]["estimate"]["remainingMs"],
        4 * 60_000,
        "no checks or review is ahead of a {state:?} PR: {row}"
    );
}
