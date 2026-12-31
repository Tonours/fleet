//! The records of thread starts sent to another machine.

mod common;

use common::database::open_storage;
use common::temp_dir;
use fleet::daemon::asks::thread_of_ref;
use fleet::storage::db::{
    DispatchRecord, DispatchState, NewDispatch, NewThread, Storage, ThreadFields, ThreadKind,
    ThreadState,
};
use rusqlite::Connection;
use std::path::Path;

fn thread(id: &str, slug: &str) -> NewThread {
    NewThread {
        id: id.to_string(),
        project: "p1".to_string(),
        slug: slug.to_string(),
        repo: None,
        dir: format!("/d/{id}"),
        task: "do it".to_string(),
        created_by: "owner".to_string(),
        kind: Some(ThreadKind::Discussion),
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    }
}

fn dispatch(id: &str, slug: &str) -> NewDispatch {
    NewDispatch {
        id: id.to_string(),
        project: "p1".to_string(),
        slug: slug.to_string(),
        kind: ThreadKind::Discussion,
        machine: "mini".to_string(),
        ssh: "mini".to_string(),
        fleet: "f1".to_string(),
        repo: "acme/web".into(),
        branch: None,
    }
}

fn open(path: &Path) -> Storage {
    open_storage(path).unwrap()
}

fn only(storage: &Storage) -> DispatchRecord {
    let mut open = storage.open_dispatches().unwrap();
    assert_eq!(open.len(), 1);
    open.remove(0)
}

fn raw(path: &Path, sql: &str) {
    Connection::open(path).unwrap().execute_batch(sql).unwrap();
}

// it: gives a slug to a thread or to a dispatch, whichever comes first, in its project only
#[test]
fn gives_a_slug_to_a_thread_or_to_a_dispatch_whichever_comes_first_in_its_project_only() {
    let dir = temp_dir();
    let storage = open(&dir.path().join("fleet.sqlite"));
    storage.record_thread(&thread("t1", "a")).unwrap();
    let error = storage.record_dispatch(&dispatch("d1", "a")).unwrap_err();
    assert!(error.message().contains("p1/a is already taken"), "{error}");

    storage.record_dispatch(&dispatch("d2", "b")).unwrap();
    let error = storage.record_dispatch(&dispatch("d3", "b")).unwrap_err();
    let elsewhere = "p1/b is already a thread on another machine";
    assert!(error.message().contains(elsewhere), "{error}");
    let error = storage.record_thread(&thread("t2", "b")).unwrap_err();
    assert!(
        error
            .message()
            .contains("p1/b is already a thread on another machine"),
        "{error}"
    );
    assert_eq!(storage.thread("t2").unwrap(), None);
    assert_eq!(
        storage.dispatch_on("p1", "b").unwrap().as_deref(),
        Some("d2")
    );
    assert_eq!(storage.dispatch_on("p2", "b").unwrap(), None);
    let elsewhere = NewThread {
        project: "p2".to_string(),
        ..thread("t3", "b")
    };
    storage.record_thread(&elsewhere).unwrap();
}

// it: follows a dispatch to its one thread, then frees the slug once it is closed
#[test]
fn follows_a_dispatch_to_its_one_thread_then_frees_the_slug_once_it_is_closed() {
    let dir = temp_dir();
    let storage = open(&dir.path().join("fleet.sqlite"));
    let started = |thread: &str, state, error| {
        storage
            .dispatch_started("d1", thread, state, error)
            .unwrap()
    };
    storage.record_dispatch(&dispatch("d1", "a")).unwrap();
    let sent = only(&storage);
    assert_eq!(sent.state, DispatchState::Sent);
    assert_eq!((sent.thread, sent.read_at), (None, None));
    assert!(
        !storage.close_dispatch("d1").unwrap(),
        "nothing started yet"
    );

    assert!(started("r1", ThreadState::Working, None));
    assert!(!started("r2", ThreadState::Working, None), "another thread");
    assert!(!storage.fail_dispatch("d1", "gone").unwrap());
    assert!(
        storage
            .record_taken_over_thread(&thread("t1", "a"), "d1")
            .is_err(),
        "a started dispatch is not taken over"
    );
    assert!(started("r1", ThreadState::Failed, Some("no login")));
    let read = only(&storage);
    assert_eq!(read.state, DispatchState::Started);
    assert_eq!(read.thread.as_deref(), Some("r1"));
    assert_eq!(read.thread_state, Some(ThreadState::Failed));
    assert_eq!(read.error.as_deref(), Some("no login"));
    assert!(read.read_at.is_some());
    assert!(storage.record_thread(&thread("t1", "a")).is_err());

    assert!(storage.close_dispatch("d1").unwrap());
    assert!(
        !started("r1", ThreadState::Working, None),
        "it stays closed"
    );
    assert_eq!(storage.open_dispatches().unwrap(), []);
    storage.record_thread(&thread("t1", "a")).unwrap();
}

// it: hands the slug of an unconfirmed dispatch to the hub's thread in one step, once
#[test]
fn hands_the_slug_of_an_unconfirmed_dispatch_to_the_hubs_thread_in_one_step_once() {
    let dir = temp_dir();
    let storage = open(&dir.path().join("fleet.sqlite"));
    storage.record_thread(&thread("t0", "other")).unwrap();
    storage.record_thread(&thread("old", "a")).unwrap();
    storage
        .set_thread_state("old", ThreadState::Resolved, &ThreadFields::default())
        .unwrap();
    storage.record_dispatch(&dispatch("d1", "a")).unwrap();
    storage.set_thread_kept("old", Some("review")).unwrap();
    let error = storage
        .record_taken_over_thread(&thread("t1", "a"), "d1")
        .unwrap_err();
    assert!(error.message().contains("already taken"), "{error}");
    storage.set_thread_kept("old", None).unwrap();
    assert!(
        storage
            .record_taken_over_thread(&thread("t0", "a"), "d1")
            .is_err()
    );
    assert_eq!(
        only(&storage).state,
        DispatchState::Sent,
        "no thread, so the dispatch still waits"
    );
    let code = NewThread {
        kind: Some(ThreadKind::Thread),
        ..thread("t2", "a")
    };
    let elsewhere = NewThread {
        project: "p2".to_string(),
        ..thread("t2", "a")
    };
    for other in [thread("t2", "b"), code, elsewhere] {
        let error = storage.record_taken_over_thread(&other, "d1").unwrap_err();
        assert!(error.message().contains("no longer waits"), "{error}");
        assert_eq!(storage.thread("t2").unwrap(), None);
        assert_eq!(only(&storage).state, DispatchState::Sent);
    }
    storage
        .record_taken_over_thread(&thread("t1", "a"), "d1")
        .unwrap();
    assert_eq!(storage.open_dispatches().unwrap(), []);
    assert!(!storage.fail_dispatch("d1", "late").unwrap());
    assert!(
        !storage
            .dispatch_started("d1", "r1", ThreadState::Working, None)
            .unwrap()
    );
    let error = storage
        .record_taken_over_thread(&thread("t2", "a"), "d1")
        .unwrap_err();
    assert!(error.message().contains("no longer waits"), "{error}");
    assert_eq!(storage.thread("t2").unwrap(), None);
}

// it: shows a dispatch that no machine started, and frees its slug
#[test]
fn shows_a_dispatch_that_no_machine_started_and_frees_its_slug() {
    let dir = temp_dir();
    let storage = open(&dir.path().join("fleet.sqlite"));
    storage.record_dispatch(&dispatch("d1", "a")).unwrap();
    assert!(storage.fail_dispatch("d1", "never started").unwrap());
    let failed = storage.failed_dispatches("").unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].state, DispatchState::Failed);
    assert_eq!(failed[0].error.as_deref(), Some("never started"));
    assert!(storage.failed_dispatches("9999").unwrap().is_empty());
    storage.record_dispatch(&dispatch("d2", "a")).unwrap();
    assert_eq!(storage.failed_dispatches("").unwrap(), [], "sent again");
    storage.fail_dispatch("d2", "never started").unwrap();
    assert_eq!(storage.failed_dispatches("").unwrap().len(), 1);
    storage.record_thread(&thread("t1", "a")).unwrap();
    assert_eq!(storage.failed_dispatches("").unwrap(), [], "started here");

    storage
        .set_thread_state("t1", ThreadState::Resolved, &ThreadFields::default())
        .unwrap();
    raw(
        &dir.path().join("fleet.sqlite"),
        "UPDATE threads SET created_at = '2999-01-01T00:00:00.000Z'",
    );
    storage.record_dispatch(&dispatch("d3", "a")).unwrap();
    storage.fail_dispatch("d3", "never started").unwrap();
    let failed = storage.failed_dispatches("").unwrap();
    assert_eq!(failed.len(), 1, "the clock stepped back since the thread");
}

// it: keeps a freed review resolved while a thread on another machine has its name
#[test]
fn keeps_a_freed_review_resolved_while_a_thread_on_another_machine_has_its_name() {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = open(&path);
    storage.record_thread(&thread("t1", "a")).unwrap();
    raw(
        &path,
        "UPDATE threads SET state = 'resolved', resolution = 'owner', resolved_at = 'now', resolve_reason = 'retried' WHERE id = 't1'",
    );
    let state = || storage.thread("t1").unwrap().unwrap().state;
    storage.record_dispatch(&dispatch("d1", "a")).unwrap();
    storage
        .postpone_slack_review_retry("t1", "2030-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(state(), ThreadState::Resolved);
    storage.fail_dispatch("d1", "never started").unwrap();
    storage
        .postpone_slack_review_retry("t1", "2030-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(state(), ThreadState::Failed);
}

// it: holds the branch of a thread on another machine, in its repository, until that thread is over
#[test]
fn holds_the_branch_of_a_thread_on_another_machine_in_its_repository_until_it_is_over() {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = open(&path);
    let on = |id: &str, repo: &str, branch: Option<&str>| NewDispatch {
        repo: repo.to_string(),
        branch: branch.map(str::to_string),
        ..dispatch(id, id)
    };
    let holder = |repo: Option<&str>, branch: &str| {
        let held = storage.dispatch_on_branch(repo, branch).unwrap();
        held.map(|(id, _)| id)
    };
    let web = Some("acme/web");
    storage
        .record_dispatch(&on("d1", "acme/web", Some("feat/x")))
        .unwrap();
    let twice = storage.record_dispatch(&on("d2", "acme/web", Some("feat/x")));
    assert_eq!(
        twice.unwrap_err().message(),
        "branch feat/x is held by thread p1/d1 on another machine"
    );
    storage
        .record_dispatch(&on("d3", "acme/api", Some("feat/x")))
        .unwrap();
    assert_eq!(holder(web, "feat/x").as_deref(), Some("d1"));
    assert_eq!(holder(Some("acme/api"), "feat/x").as_deref(), Some("d3"));
    assert_eq!(holder(Some("acme/other"), "feat/x"), None);
    assert_eq!(holder(None, "feat/x").as_deref(), Some("d1"));
    assert!(!storage.branch_was_sent(web, "feat/x").unwrap());

    storage.fail_dispatch("d1", "gone").unwrap();
    assert_eq!(holder(web, "feat/x"), None);
    storage
        .record_dispatch(&on("d4", "acme/web", None))
        .unwrap();
    storage.follow_dispatch_branch("d4", "fleet/t1-d4").unwrap();
    assert_eq!(holder(web, "fleet/t1-d4"), None, "no thread yet");
    storage
        .dispatch_started("d4", "t1", ThreadState::Working, None)
        .unwrap();
    storage.follow_dispatch_branch("d4", "fleet/t1-d4").unwrap();
    assert_eq!(holder(web, "fleet/t1-d4").as_deref(), Some("d4"));
    storage.follow_dispatch_branch("d4", "feat/y").unwrap();
    assert_eq!(holder(web, "fleet/t1-d4"), None, "left for another one");
    assert_eq!(holder(web, "feat/y").as_deref(), Some("d4"));
    assert!(storage.close_dispatch("d4").unwrap());
    assert_eq!(holder(web, "feat/y"), None);
    assert!(storage.branch_was_sent(web, "feat/y").unwrap());
    assert!(storage.branch_was_sent(web, "fleet/t1-d4").unwrap());
    assert!(
        !storage
            .branch_was_sent(Some("acme/api"), "fleet/t1-d4")
            .unwrap()
    );

    raw(&path, "UPDATE dispatches SET repo = NULL WHERE id = 'd3'");
    assert_eq!(
        holder(web, "feat/x").as_deref(),
        Some("d3"),
        "sent before its repository was kept"
    );
}

// it: starts one thread for a dispatch, none once settled, and writes both rows or neither
#[test]
fn starts_one_thread_for_a_dispatch_none_once_settled_and_writes_both_rows_or_neither() {
    let dir = temp_dir();
    let storage = open(&dir.path().join("fleet.sqlite"));
    storage
        .record_dispatched_thread(&thread("t1", "a"), "d1")
        .unwrap();
    let error = storage
        .record_dispatched_thread(&thread("t2", "b"), "d1")
        .unwrap_err();
    assert!(error.message().contains("already settled"), "{error}");
    assert_eq!(storage.thread("t2").unwrap(), None);

    let error = storage
        .record_dispatched_thread(&thread("t2", "a"), "d2")
        .unwrap_err();
    assert!(error.message().contains("p1/a is already taken"), "{error}");
    assert_eq!(storage.thread("t2").unwrap(), None);

    assert!(
        storage
            .record_dispatched_thread(&thread("t1", "d"), "d4")
            .is_err()
    );
    let ids = ["d1", "d2", "d3", "d4"].map(String::from);
    for _ in 0..2 {
        let settled = storage.settle_dispatches(&ids).unwrap();
        assert_eq!(settled.keys().collect::<Vec<_>>(), ["d1"]);
        assert_eq!(settled["d1"].thread, "t1");
    }
    for id in ["d2", "d3", "d4"] {
        assert_eq!(storage.dispatch_receipt(id).unwrap(), None);
        let error = storage
            .record_dispatched_thread(&thread("t3", "c"), id)
            .unwrap_err();
        assert!(error.message().contains("already settled"), "{error}");
        assert_eq!(storage.thread("t3").unwrap(), None);
    }
}

// it: holds the slug for the thread of the receipt, not for another one on that slug
#[test]
fn holds_the_slug_for_the_thread_of_the_receipt_not_for_another_one_on_that_slug() {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = open(&path);
    let held = || {
        let receipt = storage.dispatch_receipt("d1").unwrap();
        receipt.unwrap().held()
    };
    storage
        .record_dispatched_thread(&thread("t1", "a"), "d1")
        .unwrap();
    assert!(held());
    raw(&path, "UPDATE threads SET state = 'failed' WHERE id = 't1'");
    assert!(held());
    raw(
        &path,
        "UPDATE threads SET state = 'resolved', resolution = 'owner', resolved_at = 'now', kept = 'dirty' WHERE id = 't1'",
    );
    assert!(held());
    raw(&path, "UPDATE threads SET kept = NULL WHERE id = 't1'");
    assert!(!held());
    storage.record_thread(&thread("t2", "a")).unwrap();
    assert!(!held());
    raw(&path, "DELETE FROM threads WHERE id = 't1'");
    assert!(!held());
    let error = storage
        .record_dispatched_thread(&thread("t3", "c"), "d1")
        .unwrap_err();
    assert!(error.message().contains("already settled"), "{error}");
}

// it: finds the one thread that a reference names, here or on another machine, or says why not
#[test]
fn finds_the_one_thread_that_a_reference_names_here_or_on_another_machine_or_says_why_not() {
    let dir = temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let storage = open(&path);
    let sent = |id: &str, project: &str, slug: &str| {
        let new = NewDispatch {
            project: project.to_string(),
            ..dispatch(id, slug)
        };
        storage.record_dispatch(&new).unwrap();
    };
    let started = |id: &str, thread: &str| {
        assert!(
            storage
                .dispatch_started(id, thread, ThreadState::Working, None)
                .unwrap()
        );
    };
    let here = |id: &str, project: &str, slug: &str| {
        let new = NewThread {
            project: project.to_string(),
            ..thread(id, slug)
        };
        storage.record_thread(&new).unwrap();
    };
    here("t1", "p1", "local");
    sent("d1", "p1", "far");
    started("d1", "r1");
    sent("d2", "p1", "both");
    started("d2", "r2");
    sent("d3", "p2", "both");
    started("d3", "r3");
    sent("d4", "p1", "split");
    started("d4", "r4");
    here("t2", "p2", "split");
    sent("d5", "p1", "late");
    sent("d6", "p1", "done");
    started("d6", "r6");
    assert!(storage.close_dispatch("d6").unwrap());
    here("t3", "p1", "r6");
    here("t4", "p1", "r1");
    sent("d7", "p1", "t1");
    started("d7", "r7");
    sent("d8", "p1", "twin-a");
    started("d8", "r8");
    let second = NewDispatch {
        machine: "mac".to_string(),
        ssh: "mac".to_string(),
        fleet: "f2".to_string(),
        ..dispatch("d9", "twin-b")
    };
    storage.record_dispatch(&second).unwrap();
    started("d9", "r8");
    sent("d11", "p2", "r1");
    started("d11", "r11");
    sent("d10", "p1", "back");
    storage
        .record_taken_over_thread(&thread("t5", "back"), "d10")
        .unwrap();
    raw(&path, "DELETE FROM threads WHERE id = 't5'");
    here("t6", "p1", "t5");

    for (reference, found) in [
        ("t1", "t1"),
        ("local", "t1"),
        ("p1/local", "t1"),
        ("p2/split", "t2"),
        ("p1/r6", "t3"),
        ("p1/r1", "t4"),
        ("t5", "t6"),
    ] {
        let thread = thread_of_ref(&storage, reference);
        assert_eq!(thread.unwrap().id, found, "{reference}");
    }
    for (reference, why) in [
        ("r1", "p1/far is on another machine"),
        ("far", "p1/far is on another machine"),
        ("p2/r1", "p2/r1 is on another machine"),
        ("p1/both", "p1/both is on another machine"),
        ("p2/both", "p2/both is on another machine"),
        ("p1/split", "p1/split is on another machine"),
        ("p1/t1", "p1/t1 is on another machine"),
        ("late", "p1/late is still starting on another machine"),
        ("r6", "p1/done is over on another machine"),
        ("done", "unknown thread done"),
        ("p2/far", "unknown thread p2/far"),
        (
            "both",
            "thread both is ambiguous: p1/both on another machine, p2/both on another machine",
        ),
        (
            "split",
            "thread split is ambiguous: p2/split (t2), p1/split on another machine",
        ),
        (
            "r8",
            "thread r8 is ambiguous: p1/twin-a on another machine, p1/twin-b on another machine",
        ),
    ] {
        let error = thread_of_ref(&storage, reference).unwrap_err();
        assert!(error.message().starts_with(why), "{reference}: {error}");
    }
}
