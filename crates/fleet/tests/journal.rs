//! The journal (migration 67): one event per write path, in the write's own
//! transaction, read back by `journal_after`.

mod common;

use common::database::open_storage;
use common::temp_dir;
use fleet::storage::db::{
    AheadJob, CiChecks, Handover, JournalEvent, JournalFilter, NewQuestion, NewThread, NewTick,
    NewWake, PaneFields, QuestionAnswer, QuestionFrom, RelayPhase, RelayRecord, SessionEnd,
    SessionLabel, SessionOutcome, SessionStage, SessionTokens, SourceEvent, Storage, ThreadFields,
    ThreadState, TickItems, TickOutcome, WakeRuleName,
};
use fleet::time::{iso_string, now_ms};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

const LIMIT: usize = 500;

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

fn wake(key: &str, rule: WakeRuleName) -> NewWake {
    NewWake {
        head: None,
        key: key.to_string(),
        rule,
        event: "e".to_string(),
        cause: None,
        question_id: None,
        session_id: None,
    }
}

fn question(id: &str, from: QuestionFrom, chain: &str) -> NewQuestion {
    NewQuestion {
        id: id.to_string(),
        from,
        project: Some("p1".to_string()),
        chain: chain.to_string(),
        digest: id.to_string(),
        session_id: None,
        text: "Ship it?".to_string(),
        options: Vec::new(),
        created_at: "2026-10-16T00:00:00.000Z".to_string(),
    }
}

fn answer(key: Option<&str>, text: Option<&str>) -> QuestionAnswer {
    QuestionAnswer {
        key: key.map(str::to_string),
        text: text.map(str::to_string),
        at: "2026-10-16T00:01:00.000Z".to_string(),
    }
}

fn handover(key: &str) -> Handover {
    Handover {
        harness: None,
        profile: None,
        model: None,
        effort: None,
        step: None,
        from: None,
        key: key.to_string(),
        event: "handed over".to_string(),
        primary: None,
    }
}

fn source_event(id: &str, key: &str) -> SourceEvent {
    SourceEvent {
        id: id.to_string(),
        source: "github".to_string(),
        key: key.to_string(),
        generation: "1".to_string(),
        text: "x".to_string(),
        mode: "auto".to_string(),
        state: "queued".to_string(),
        policy_version: 1,
        created_at: iso_string(now_ms()),
        decision: None,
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
    Connection::open(path).expect("raw")
}

fn all(storage: &Storage) -> Vec<JournalEvent> {
    storage
        .journal_after(None, 100_000, &JournalFilter::default())
        .expect("journal")
        .events
}

fn newest(storage: &Storage) -> i64 {
    all(storage).last().map_or(0, |event| event.seq)
}

/// Runs `write` and returns the events it added, checking each is above every
/// earlier `seq` and dated by the write's clock.
fn added(storage: &Storage, write: impl FnOnce()) -> Vec<JournalEvent> {
    let before = newest(storage);
    let from = iso_string(now_ms());
    write();
    let to = iso_string(now_ms());
    let events = storage
        .journal_after(Some(before), LIMIT, &JournalFilter::default())
        .expect("journal")
        .events;
    for event in &events {
        assert!(event.seq > before);
        assert!(
            event.at >= from && event.at <= to,
            "{} not in {from}..{to}",
            event.at
        );
    }
    events
}

fn one(events: Vec<JournalEvent>) -> JournalEvent {
    assert_eq!(events.len(), 1, "{events:?}");
    events.into_iter().next().expect("one")
}

fn check(event: &JournalEvent, kind: &str, thread: Option<&str>, subject: &str, text: &str) {
    assert_eq!(event.kind, kind);
    assert_eq!(event.thread.as_deref(), thread);
    assert_eq!(event.subject, subject);
    assert_eq!(event.text, text);
}

fn working(storage: &Storage) {
    storage
        .set_thread_state("t1", ThreadState::Working, &ThreadFields::default())
        .expect("working");
}

#[test]
fn a_session_started_and_ended_is_journaled_once_each() {
    let f = fixture();
    let run = f.storage.begin_run(1).expect("run").0.id;
    let pane = PaneFields {
        agent_name: "a".into(),
        cwd: "/tmp".into(),
        thread: Some("t1".into()),
    };
    let label = SessionLabel {
        profile: None,
        stage: Some(SessionStage::Plan),
        follow_up: false,
        launch: None,
    };
    let started = added(&f.storage, || {
        f.storage
            .begin_labeled_session("s1", run, "claude", Some(&pane), None, None, None, &label)
            .expect("begin");
    });
    check(
        &one(started),
        "session",
        Some("t1"),
        "s1",
        "started claude plan",
    );
    let plain = added(&f.storage, || {
        f.storage
            .begin_session("s2", run, "codex", None, None, None, None)
            .expect("begin");
    });
    check(&one(plain), "session", None, "s2", "started codex");
    let end = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: Some(SessionTokens {
            input_tokens: 1500,
            cached_input_tokens: 9000,
            output_tokens: 600,
        }),
    };
    let ended = added(&f.storage, || {
        f.storage.end_session("s1", &end).expect("end")
    });
    check(
        &one(ended),
        "session",
        Some("t1"),
        "s1",
        "ended ok 2k tokens",
    );
    let bare = SessionEnd {
        outcome: SessionOutcome::Crashed,
        exit_code: None,
        tokens: None,
    };
    let ended = added(&f.storage, || {
        f.storage.end_session("s2", &bare).expect("end")
    });
    check(&one(ended), "session", None, "s2", "ended crashed");
    let again = added(&f.storage, || {
        f.storage.end_session("s1", &end).expect("end")
    });
    assert!(again.is_empty(), "a second end adds none");
    f.storage
        .begin_session("s3", run, "codex", None, None, None, None)
        .expect("begin");
    let huge = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: Some(SessionTokens {
            input_tokens: i64::MAX,
            cached_input_tokens: 0,
            output_tokens: 1,
        }),
    };
    let ended = added(&f.storage, || {
        f.storage.end_session("s3", &huge).expect("end")
    });
    check(
        &one(ended),
        "session",
        None,
        "s3",
        &format!("ended ok {}k tokens", (i128::from(i64::MAX) + 501) / 1000),
    );
}

#[test]
fn a_tick_admitted_and_ended_is_journaled() {
    let f = fixture();
    let tick = |id: &str| NewTick {
        id: id.into(),
        agent: "gamma".into(),
        trigger: "morning".into(),
        slot: "s".into(),
        admitted_at: "2026-10-16T00:00:00.000Z".into(),
    };
    let admitted = added(&f.storage, || {
        assert!(
            f.storage
                .advance_schedule(
                    "gamma",
                    "morning",
                    "2026-10-16T00:00:00.000Z",
                    Some(&tick("k1"))
                )
                .expect("advance")
        );
    });
    check(&one(admitted), "tick", None, "k1", "admitted gamma morning");
    let again = added(&f.storage, || {
        assert!(
            !f.storage
                .advance_schedule(
                    "gamma",
                    "morning",
                    "2026-10-16T00:00:01.000Z",
                    Some(&tick("k1"))
                )
                .expect("advance")
        );
    });
    assert!(again.is_empty());
    let by_event = added(&f.storage, || {
        assert!(
            f.storage
                .admit_event_tick(&tick("k2"), &TickItems::default())
                .expect("admit")
        );
    });
    check(&one(by_event), "tick", None, "k2", "admitted gamma morning");
    let ended = added(&f.storage, || {
        assert!(
            f.storage
                .end_tick("k1", TickOutcome::Error, None, "2026-10-16T00:05:00.000Z")
                .expect("end")
        );
    });
    check(&one(ended), "tick", None, "k1", "error gamma morning");
    let twice = added(&f.storage, || {
        assert!(
            !f.storage
                .end_tick("k1", TickOutcome::Ok, None, "2026-10-16T00:06:00.000Z")
                .expect("end")
        );
    });
    assert!(twice.is_empty());
}

#[test]
fn a_wake_recorded_handed_over_slept_and_dropped_is_journaled() {
    let f = fixture();
    let mut cause = wake("t1:review:1", WakeRuleName::ReviewCommented);
    cause.cause = Some("by alice".into());
    let recorded = added(&f.storage, || {
        f.storage
            .record_wakes("t1", &[cause.clone()])
            .expect("wakes");
    });
    check(
        &one(recorded),
        "wake",
        Some("t1"),
        "t1:review:1",
        "review by alice",
    );
    let plain = added(&f.storage, || {
        f.storage
            .record_wakes("t1", &[wake("t1:r:1", WakeRuleName::Rotated)])
            .expect("wakes");
    });
    check(&one(plain), "wake", Some("t1"), "t1:r:1", "rotated");
    let duplicate = added(&f.storage, || {
        f.storage
            .record_wakes("t1", &[wake("t1:r:1", WakeRuleName::Rotated)])
            .expect("wakes");
    });
    assert!(duplicate.is_empty(), "a wake that was not new adds none");
    let handed = added(&f.storage, || {
        f.storage
            .hand_over("t1", &handover("t1:h:1"))
            .expect("handover");
    });
    check(&one(handed), "wake", Some("t1"), "t1:h:1", "handover");
    working(&f.storage);
    let slept = added(&f.storage, || {
        assert!(
            f.storage
                .sleep_interrupted("t1", &wake("t1:s:1", WakeRuleName::Resumed))
                .expect("sleep")
        );
    });
    check(&one(slept), "wake", Some("t1"), "t1:s:1", "resumed");
    let dropped = added(&f.storage, || f.storage.drop_wake("t1:s:1").expect("drop"));
    check(
        &one(dropped),
        "wake",
        Some("t1"),
        "t1:s:1",
        "dropped resumed",
    );
    let missing = added(&f.storage, || f.storage.drop_wake("t1:s:1").expect("drop"));
    assert!(missing.is_empty());
}

#[test]
fn a_wake_recorded_then_dropped_gives_both_events_and_touch_adds_none() {
    let f = fixture();
    let events = added(&f.storage, || {
        f.storage
            .record_wakes("t1", &[wake("t1:r:2", WakeRuleName::Rotated)])
            .expect("record");
        f.storage.touch_wake("t1:r:2").expect("touch");
        f.storage.touch_wake("t1:r:2").expect("touch");
        f.storage.drop_wake("t1:r:2").expect("drop");
    });
    assert_eq!(events.len(), 2, "{events:?}");
    check(&events[0], "wake", Some("t1"), "t1:r:2", "rotated");
    check(&events[1], "wake", Some("t1"), "t1:r:2", "dropped rotated");
    let touched = added(&f.storage, || {
        f.storage
            .record_wakes("t1", &[wake("t1:r:3", WakeRuleName::Rotated)])
            .expect("record");
    });
    let seq = one(touched).seq;
    let moved = added(&f.storage, || {
        f.storage.touch_wake("t1:r:3").expect("touch")
    });
    assert!(moved.is_empty());
    let page = f
        .storage
        .journal_after(Some(seq), LIMIT, &JournalFilter::default())
        .expect("page");
    assert!(page.events.is_empty());
}

#[test]
fn questions_asked_reopened_and_answered_are_journaled() {
    let f = fixture();
    let agent = question("q1", QuestionFrom::Agent("alpha".into()), "c1");
    let asked = added(&f.storage, || {
        f.storage.record_question(&agent).expect("record");
    });
    check(&one(asked), "question", None, "q1", "asked c1");
    let again = added(&f.storage, || {
        f.storage.record_question(&agent).expect("record");
    });
    assert!(again.is_empty());
    let from_thread = question("q2", QuestionFrom::Thread("t1".into()), "c2");
    let asked = added(&f.storage, || {
        f.storage
            .ask_question(&from_thread, false, false)
            .expect("ask");
    });
    check(&one(asked), "question", Some("t1"), "q2", "asked c2");
    f.storage.withdraw_question("q2").expect("withdraw");
    let reopened = added(&f.storage, || {
        f.storage
            .ask_question(&from_thread, false, false)
            .expect("ask");
        f.storage.withdraw_question("q2").expect("withdraw");
        f.storage
            .ask_question(&from_thread, false, false)
            .expect("ask");
    });
    assert_eq!(reopened.len(), 2, "{reopened:?}");
    check(
        &reopened[0],
        "question",
        Some("t1"),
        "q2",
        "asked again c2 (1)",
    );
    check(
        &reopened[1],
        "question",
        Some("t1"),
        "q2",
        "asked again c2 (2)",
    );
    let by_key = added(&f.storage, || {
        assert!(
            f.storage
                .answer_question("q2", &answer(Some("go"), None))
                .expect("answer")
        );
    });
    check(&one(by_key), "question", Some("t1"), "q2", "answered go");
    let by_text = added(&f.storage, || {
        assert!(
            f.storage
                .answer_question_by("q1", &answer(None, Some("free")), "owner")
                .expect("answer")
        );
    });
    check(
        &one(by_text),
        "question",
        None,
        "q1",
        "answered text by owner",
    );
    let late = added(&f.storage, || {
        assert!(
            !f.storage
                .answer_question("q1", &answer(Some("go"), None))
                .expect("answer")
        );
    });
    assert!(late.is_empty());
}

#[test]
fn ci_steps_are_journaled_and_outlive_the_step_prune() {
    let f = fixture();
    let observe = |head: &str, checks: CiChecks, minute: usize| {
        f.storage
            .observe_ci(
                "t1",
                "one/app#7",
                head,
                checks,
                &format!("2026-10-01T09:{minute:02}:00Z"),
            )
            .expect("observe");
    };
    let failed = added(&f.storage, || observe("abcdef0123", CiChecks::Failed, 0));
    check(
        &one(failed),
        "ci",
        Some("t1"),
        "one/app#7",
        "failure abcdef0",
    );
    let run = f.storage.begin_run(1).expect("run").0.id;
    f.storage
        .begin_session("s1", run, "codex", None, None, None, None)
        .expect("session");
    let pending = f
        .storage
        .record_wakes(
            "t1",
            &[wake(
                "t1:checks-failed:abcdef0123",
                WakeRuleName::ChecksFailed,
            )],
        )
        .expect("wake");
    let delivered = added(&f.storage, || {
        f.storage
            .finish_wake(
                "t1",
                &[pending[0].id],
                &[pending[0].id],
                "s1",
                ThreadState::Working,
            )
            .expect("finish");
    });
    check(
        &one(delivered),
        "ci",
        Some("t1"),
        "one/app#7",
        "delivered abcdef0",
    );
    let mut steps = 0;
    let pushed = added(&f.storage, || {
        for minute in 1..=50 {
            let head = format!("{minute:040x}");
            observe(&head, CiChecks::Running, minute);
            steps += 1;
        }
    });
    let kept: i64 = raw(&f.path)
        .query_row("SELECT count(*) FROM ci_steps", [], |row| row.get(0))
        .expect("count");
    assert!(kept < 2 + 2 * steps, "the step table was pruned: {kept}");
    assert_eq!(pushed.len(), 100, "a commit and a running step each time");
    assert!(pushed.iter().all(|event| event.kind == "ci"));
    assert!(pushed.len() as i64 > kept);
}

#[test]
fn relay_phases_are_journaled_and_other_relay_writes_are_not() {
    let f = fixture();
    let relay = RelayRecord::new("t1", "fable", "sonnet", "anthropic");
    let created = added(&f.storage, || {
        f.storage.create_relay(&relay).expect("create")
    });
    check(&one(created), "relay", Some("t1"), "t1", "planning");
    let judging = RelayRecord {
        phase: RelayPhase::Judging,
        attempt: Some("a1".into()),
        ..relay.clone()
    };
    let put = added(&f.storage, || {
        assert!(
            f.storage
                .put_relay(&judging, RelayPhase::Planning)
                .expect("put")
        );
    });
    check(&one(put), "relay", Some("t1"), "t1", "planning -> judging");
    let stale = added(&f.storage, || {
        assert!(
            !f.storage
                .put_relay(&judging, RelayPhase::Planning)
                .expect("put")
        );
    });
    assert!(stale.is_empty());
    let same = RelayRecord {
        runs: 1,
        ..judging.clone()
    };
    let unchanged = added(&f.storage, || {
        assert!(
            f.storage
                .put_relay(&same, RelayPhase::Judging)
                .expect("put")
        );
        f.storage.relay_author("t1", "zai").expect("author");
        f.storage
            .relay_verdict("t1", "a1", "approve", "none")
            .expect("verdict");
    });
    assert!(unchanged.is_empty(), "{unchanged:?}");
    let implementing = RelayRecord {
        phase: RelayPhase::Implementing,
        ..same.clone()
    };
    let handed = added(&f.storage, || {
        assert!(
            f.storage
                .relay_hand_over(&handover("t1:relay:1"), &implementing, RelayPhase::Judging)
                .expect("hand over")
                .is_some()
        );
    });
    assert_eq!(handed.len(), 2, "{handed:?}");
    check(&handed[1], "wake", Some("t1"), "t1:relay:1", "handover");
    check(
        &handed[0],
        "relay",
        Some("t1"),
        "t1",
        "judging -> implementing",
    );
}

#[test]
fn source_events_and_shadow_receipts_are_journaled() {
    let f = fixture();
    let received = added(&f.storage, || {
        assert!(
            f.storage
                .record_source_event(&source_event("e1", "o/r#3"), &[], None)
                .expect("event")
        );
    });
    check(
        &one(received),
        "source",
        None,
        "github:o/r#3",
        "github o/r#3 auto",
    );
    let again = added(&f.storage, || {
        assert!(
            !f.storage
                .record_source_event(&source_event("e1", "o/r#3"), &[], None)
                .expect("event")
        );
    });
    assert!(again.is_empty());
    let key = format!("o/r:ci:{}", "f".repeat(40));
    let at = iso_string(now_ms());
    let job = AheadJob {
        id: "ahead-1".into(),
        event: "shadow-1".into(),
        repo: "o/r".into(),
        key: key.clone(),
        kind: "ci".into(),
        number: 1,
        base: "f".repeat(40),
        base_branch: "main".into(),
        rule_hash: "fixture".into(),
        state: "observed".into(),
        phase: "admitted".into(),
        candidate: None,
        gitdir: None,
        session_id: None,
        url: None,
        note: None,
        created_at: at.clone(),
        updated_at: at.clone(),
    };
    let mut shadow = source_event("shadow-1", &key);
    shadow.generation = "ahead:ci:fixture".into();
    shadow.mode = "observe".into();
    shadow.state = "observed".into();
    shadow.decision = Some(serde_json::json!({"ahead": "ahead-1"}).to_string());
    let receipt = added(&f.storage, || {
        assert!(f.storage.record_ahead(&job, &shadow).expect("ahead"));
    });
    check(
        &one(receipt),
        "source",
        None,
        &format!("github:{key}"),
        &format!("github {key} observe"),
    );
}

#[test]
fn a_text_is_cut_to_200_characters() {
    let f = fixture();
    let long = "c".repeat(300);
    let events = added(&f.storage, || {
        f.storage
            .record_question(&question("q9", QuestionFrom::Agent("a".into()), &long))
            .expect("record");
    });
    assert_eq!(one(events).text.chars().count(), 200);
}

#[test]
fn a_business_transaction_aborted_by_a_trigger_leaves_no_event() {
    let f = fixture();
    raw(&f.path)
        .execute_batch(
            "CREATE TRIGGER wake_refused BEFORE INSERT ON wakes WHEN NEW.key = 'bad' BEGIN SELECT RAISE(ABORT, 'injected failure'); END",
        )
        .expect("trigger");
    let events = added(&f.storage, || {
        let result = f.storage.record_wakes(
            "t1",
            &[
                wake("t1:good:1", WakeRuleName::Rotated),
                wake("bad", WakeRuleName::Rotated),
            ],
        );
        assert!(result.is_err());
    });
    assert!(events.is_empty(), "{events:?}");
    let wakes = f.storage.pending_wakes("t1").expect("wakes");
    assert!(wakes.is_empty());
}

/// Every write that gained its own transaction for the journal: with the
/// journal refusing inserts, each call fails and its business row stays as it was.
#[test]
fn each_wrapped_write_rolls_back_with_its_event() {
    let f = fixture();
    f.storage.record_thread(&thread("t2")).expect("thread");
    let run = f.storage.begin_run(1).expect("run").0.id;
    let pane = PaneFields {
        agent_name: "a".into(),
        cwd: "/tmp".into(),
        thread: Some("t1".into()),
    };
    let label = SessionLabel {
        profile: None,
        stage: Some(SessionStage::Plan),
        follow_up: false,
        launch: None,
    };
    let begin = |id: &str| {
        f.storage
            .begin_labeled_session(id, run, "claude", Some(&pane), None, None, None, &label)
    };
    begin("open").expect("begin");
    let tick = NewTick {
        id: "k1".into(),
        agent: "gamma".into(),
        trigger: "morning".into(),
        slot: "s".into(),
        admitted_at: "2026-10-16T00:00:00.000Z".into(),
    };
    assert!(
        f.storage
            .advance_schedule("gamma", "morning", "2026-10-16T00:00:00.000Z", Some(&tick))
            .expect("advance")
    );
    f.storage
        .record_wakes("t1", &[wake("t1:s:1", WakeRuleName::Rotated)])
        .expect("wake");
    for (id, chain) in [("q1", "c1"), ("q2", "c2")] {
        f.storage
            .record_question(&question(id, QuestionFrom::Agent("alpha".into()), chain))
            .expect("ask");
    }
    let relay = RelayRecord::new("t1", "fable", "sonnet", "anthropic");
    f.storage.create_relay(&relay).expect("relay");
    raw(&f.path)
        .execute_batch(
            "CREATE TRIGGER journal_refused BEFORE INSERT ON journal BEGIN SELECT RAISE(ABORT, 'injected failure'); END",
        )
        .expect("trigger");
    let before = newest(&f.storage);

    assert!(begin("fresh").is_err());
    assert!(f.storage.session("fresh").expect("read").is_none());

    let end = SessionEnd {
        outcome: SessionOutcome::Ok,
        exit_code: Some(0),
        tokens: None,
    };
    assert!(f.storage.end_session("open", &end).is_err());
    let open = f.storage.session("open").expect("read").expect("row");
    assert!(open.ended_at.is_none() && open.outcome.is_none());

    let incoming = question("q3", QuestionFrom::Agent("alpha".into()), "c3");
    assert!(f.storage.record_question(&incoming).is_err());
    assert!(f.storage.question("q3").expect("read").is_none());

    assert!(
        f.storage
            .answer_question("q1", &answer(Some("go"), None))
            .is_err()
    );
    assert!(
        f.storage
            .answer_question_by("q2", &answer(None, Some("free")), "owner")
            .is_err()
    );
    for id in ["q1", "q2"] {
        let open = f.storage.question(id).expect("read").expect("row");
        assert!(open.answer.is_none() && open.answered_by.is_none(), "{id}");
    }

    let ended = f
        .storage
        .end_tick("k1", TickOutcome::Ok, None, "2026-10-16T00:05:00.000Z");
    assert!(ended.is_err());
    let ticks = f
        .storage
        .ticks_since("gamma", "2026-01-01T00:00:00.000Z", 10)
        .expect("ticks");
    assert_eq!(ticks.len(), 1);
    assert!(ticks[0].outcome.is_none() && ticks[0].ended_at.is_none());

    assert!(f.storage.drop_wake("t1:s:1").is_err());
    assert_eq!(f.storage.pending_wakes("t1").expect("wakes").len(), 1);

    let second = RelayRecord::new("t2", "fable", "sonnet", "anthropic");
    assert!(f.storage.create_relay(&second).is_err());
    assert!(f.storage.relay("t2").expect("read").is_none());

    let judging = RelayRecord {
        phase: RelayPhase::Judging,
        attempt: Some("a1".into()),
        ..relay.clone()
    };
    assert!(f.storage.put_relay(&judging, RelayPhase::Planning).is_err());
    let kept = f.storage.relay("t1").expect("read").expect("row");
    assert_eq!(kept.phase, RelayPhase::Planning);

    assert_eq!(newest(&f.storage), before);
}

fn fill(storage: &Storage, count: usize) {
    let wakes: Vec<NewWake> = (0..count)
        .map(|n| wake(&format!("t1:fill:{n}"), WakeRuleName::Rotated))
        .collect();
    storage.record_wakes("t1", &wakes).expect("fill");
}

#[test]
fn a_page_is_strict_ascending_and_bounded() {
    let f = fixture();
    fill(&f.storage, 12);
    let all = f
        .storage
        .journal_after(None, 10_000, &JournalFilter::default())
        .expect("all")
        .events
        .len() as i64;
    let page = f
        .storage
        .journal_after(None, 5, &JournalFilter::default())
        .expect("page");
    assert_eq!(page.events.len(), 5);
    assert_eq!(
        page.skipped,
        all - 5,
        "a first page counts the older events"
    );
    assert!(!page.reset);
    let seqs: Vec<i64> = page.events.iter().map(|event| event.seq).collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(page.events[4].subject, "t1:fill:11", "the newest limit");
    assert_eq!(page.next, Some(seqs[4]));
    let after = f
        .storage
        .journal_after(Some(seqs[2]), LIMIT, &JournalFilter::default())
        .expect("page");
    assert_eq!(after.events.first().map(|event| event.seq), Some(seqs[3]));
    assert!(after.events.iter().all(|event| event.seq > seqs[2]));
}

#[test]
fn skipped_counts_only_what_a_full_page_leaves_behind() {
    let f = fixture();
    let start = newest(&f.storage);
    fill(&f.storage, 5);
    let exact = f
        .storage
        .journal_after(Some(start), 5, &JournalFilter::default())
        .expect("page");
    assert_eq!((exact.events.len(), exact.skipped), (5, 0));
    fill_more(&f.storage, 5, 1);
    let over = f
        .storage
        .journal_after(Some(start), 5, &JournalFilter::default())
        .expect("page");
    assert_eq!((over.events.len(), over.skipped), (5, 1));
    assert_eq!(over.events[4].seq, newest(&f.storage));
    assert_eq!(over.next, Some(newest(&f.storage)));
}

fn fill_more(storage: &Storage, from: usize, count: usize) {
    let wakes: Vec<NewWake> = (from..from + count)
        .map(|n| wake(&format!("t1:fill:{n}"), WakeRuleName::Rotated))
        .collect();
    storage.record_wakes("t1", &wakes).expect("fill");
}

#[test]
fn nothing_new_gives_no_event_and_the_same_cursor() {
    let f = fixture();
    fill(&f.storage, 3);
    let last = newest(&f.storage);
    let page = f
        .storage
        .journal_after(Some(last), LIMIT, &JournalFilter::default())
        .expect("page");
    assert!(page.events.is_empty());
    assert_eq!(
        (page.next, page.skipped, page.reset),
        (Some(last), 0, false)
    );
}

#[test]
fn an_after_above_the_newest_seq_is_answered_as_no_after() {
    let f = fixture();
    fill(&f.storage, 4);
    let last = newest(&f.storage);
    let all = f
        .storage
        .journal_after(None, 10_000, &JournalFilter::default())
        .expect("all")
        .events
        .len() as i64;
    let page = f
        .storage
        .journal_after(Some(last + 10), 3, &JournalFilter::default())
        .expect("page");
    assert!(page.reset);
    assert_eq!(page.events.len(), 3);
    assert_eq!(page.skipped, all - 3);
    assert_eq!(page.next, Some(last));
}

#[test]
fn two_pages_then_a_resume_lose_and_repeat_nothing() {
    let f = fixture();
    let start = newest(&f.storage);
    let mut seen = Vec::new();
    let mut cursor = Some(start);
    for round in 0..2 {
        fill_more(&f.storage, round * 3, 3);
        let page = f
            .storage
            .journal_after(cursor, 3, &JournalFilter::default())
            .expect("page");
        assert_eq!(page.skipped, 0);
        seen.extend(page.events.iter().map(|event| event.seq));
        cursor = page.next;
    }
    let saved = cursor;
    drop(f.storage);
    let reopened = Storage::open(&f.path).expect("reopen");
    fill_more(&reopened, 6, 3);
    let resumed = reopened
        .journal_after(saved, 3, &JournalFilter::default())
        .expect("page");
    assert_eq!(resumed.skipped, 0);
    seen.extend(resumed.events.iter().map(|event| event.seq));
    let expected: Vec<i64> = ((start + 1)..=(start + 9)).collect();
    assert_eq!(seen, expected);
}

#[test]
fn prune_removes_events_older_than_its_cut() {
    let f = fixture();
    fill(&f.storage, 4);
    let first = all(&f.storage)[0].seq;
    raw(&f.path)
        .execute(
            "UPDATE journal SET at = '2000-01-01T00:00:00.000Z' WHERE seq <= ?",
            [first + 1],
        )
        .expect("age");
    f.storage.prune("2020-01-01T00:00:00.000Z").expect("prune");
    let left = all(&f.storage);
    assert!(left.iter().all(|event| event.seq > first + 1), "{left:?}");
    assert_eq!(left.len() as i64, newest(&f.storage) - first - 1);
}

#[test]
fn a_seq_is_never_reused_after_a_prune() {
    let f = fixture();
    fill(&f.storage, 2);
    let last = newest(&f.storage);
    raw(&f.path)
        .execute("UPDATE journal SET at = '2000-01-01T00:00:00.000Z'", [])
        .expect("age");
    f.storage.prune("2020-01-01T00:00:00.000Z").expect("prune");
    assert!(all(&f.storage).is_empty());
    fill_more(&f.storage, 2, 1);
    assert!(newest(&f.storage) > last);
}

#[test]
fn a_rollback_gap_resumes_above_the_old_seq() {
    let f = fixture();
    fill(&f.storage, 3);
    let old = newest(&f.storage);
    raw(&f.path)
        .execute(
            "INSERT INTO wakes (key, thread, rule, event, created_at) VALUES ('t1:silent', 't1', 'rotated', 'e', '2026-10-16T00:00:00.000Z')",
            [],
        )
        .expect("unhooked write");
    drop(f.storage);
    let reopened = Storage::open(&f.path).expect("reopen");
    assert_eq!(newest(&reopened), old);
    reopened
        .record_wakes("t1", &[wake("t1:after", WakeRuleName::Rotated)])
        .expect("write");
    let page = reopened
        .journal_after(Some(old), LIMIT, &JournalFilter::default())
        .expect("page");
    assert_eq!(page.events.len(), 1);
    assert!(page.events[0].seq > old);
    assert_eq!(page.events[0].subject, "t1:after");
}

#[test]
fn the_epoch_is_random_per_database_and_stable_across_reopens() {
    let dir = temp_dir();
    let open = |name: &str| Storage::open(dir.path().join(name)).expect("open");
    let first = open("first.sqlite");
    let epoch = first.journal_epoch().expect("epoch");
    assert_eq!(epoch.len(), 32);
    let second = open("second.sqlite");
    assert_ne!(epoch, second.journal_epoch().expect("epoch"));
    drop(first);
    let reopened = open("first.sqlite");
    assert_eq!(reopened.journal_epoch().expect("epoch"), epoch);
}

fn in_project(id: &str, project: &str) -> NewThread {
    NewThread {
        project: project.to_string(),
        slug: format!("slug-{id}"),
        ..thread(id)
    }
}

fn wakes_of(storage: &Storage, id: &str, count: usize) {
    let wakes: Vec<NewWake> = (0..count)
        .map(|n| wake(&format!("{id}:w:{n}"), WakeRuleName::Rotated))
        .collect();
    storage.record_wakes(id, &wakes).expect("wakes");
}

fn filter(thread: Option<&str>, project: Option<&str>, since: Option<&str>) -> JournalFilter {
    JournalFilter {
        thread: thread.map(str::to_string),
        project: project.map(str::to_string),
        since: since.map(str::to_string),
    }
}

#[test]
fn a_thread_or_project_filter_keeps_its_events_and_counts_skipped_among_them() {
    let f = fixture();
    f.storage
        .record_thread(&in_project("t2", "p1"))
        .expect("t2");
    f.storage
        .record_thread(&in_project("t3", "p2"))
        .expect("t3");
    wakes_of(&f.storage, "t1", 3);
    wakes_of(&f.storage, "t3", 4);
    wakes_of(&f.storage, "t2", 2);
    let everything = all(&f.storage);

    let t3 = f
        .storage
        .journal_after(None, 2, &filter(Some("t3"), None, None))
        .expect("t3");
    assert_eq!(t3.events.len(), 2);
    assert!(
        t3.events
            .iter()
            .all(|event| event.thread.as_deref() == Some("t3"))
    );
    assert_eq!(t3.skipped, 2, "the skipped count is among t3's events only");
    assert_eq!(t3.events[0].slug.as_deref(), Some("slug-t3"));
    assert_eq!(t3.events[0].project.as_deref(), Some("p2"));

    let p1: Vec<i64> = everything
        .iter()
        .filter(|event| event.project.as_deref() == Some("p1"))
        .map(|event| event.seq)
        .collect();
    assert!(p1.len() >= 5, "{everything:?}");
    let page = f
        .storage
        .journal_after(None, 1, &filter(None, Some("p1"), None))
        .expect("p1");
    assert_eq!(
        page.events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        vec![*p1.last().expect("p1")]
    );
    assert_eq!(page.skipped, p1.len() as i64 - 1);

    let both = f
        .storage
        .journal_after(None, LIMIT, &filter(Some("t3"), Some("p1"), None))
        .expect("both");
    assert!(both.events.is_empty(), "filters combine with AND");
}

#[test]
fn since_keeps_an_event_at_the_limit_and_drops_one_a_millisecond_older() {
    let f = fixture();
    let conn = raw(&f.path);
    for (at, subject) in [
        ("2026-01-01T09:59:59.999Z", "before"),
        ("2026-01-01T10:00:00.000Z", "at"),
    ] {
        conn.execute(
            "INSERT INTO journal (at, kind, thread, subject, text) VALUES (?, 'tick', NULL, ?, 'x')",
            rusqlite::params![at, subject],
        )
        .expect("insert");
    }
    let page = f
        .storage
        .journal_after(
            None,
            LIMIT,
            &filter(None, None, Some("2026-01-01T10:00:00.000Z")),
        )
        .expect("since");
    let subjects: Vec<&str> = page
        .events
        .iter()
        .map(|event| event.subject.as_str())
        .collect();
    assert!(subjects.contains(&"at"), "{subjects:?}");
    assert!(!subjects.contains(&"before"), "{subjects:?}");
}

#[test]
fn an_event_of_a_thread_without_a_row_has_no_slug_and_no_project() {
    let f = fixture();
    raw(&f.path)
        .execute(
            "INSERT INTO journal (at, kind, thread, subject, text) VALUES (?, 'wake', 'gone', 'k', 'x')",
            rusqlite::params![iso_string(now_ms())],
        )
        .expect("insert");
    let gone = one(f
        .storage
        .journal_after(None, LIMIT, &filter(Some("gone"), None, None))
        .expect("gone")
        .events);
    assert_eq!((gone.slug, gone.project), (None, None));
    let p1 = f
        .storage
        .journal_after(None, LIMIT, &filter(None, Some("p1"), None))
        .expect("p1");
    assert!(
        p1.events
            .iter()
            .all(|event| event.thread.as_deref() != Some("gone"))
    );
}
