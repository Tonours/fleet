//! Port of `test/caller.test.ts`.

use fleet::peer::caller::{Caller, MAX_ANCESTRY_DEPTH, classify_caller};
use fleet::peer::native::ProcessInfo;
use std::collections::HashMap;

type Table = HashMap<i32, (i32, f64)>;

fn table(rows: &[(i32, i32, f64)]) -> Table {
    rows.iter()
        .map(|(pid, ppid, at)| (*pid, (*ppid, *at)))
        .collect()
}

fn lookup(table: &Table) -> impl Fn(i32) -> Option<ProcessInfo> + '_ {
    move |pid| {
        table.get(&pid).map(|(ppid, started)| ProcessInfo {
            ppid: *ppid,
            pgid: pid,
            sid: pid,
            started_at_ms: *started,
        })
    }
}

fn session_at(pid: i32, started: f64) -> impl Fn(i32, f64) -> Option<String> {
    move |candidate, at| (candidate == pid && at == started).then(|| "s-1".to_string())
}

fn no_session(_: i32, _: f64) -> Option<String> {
    None
}

fn chain() -> Table {
    table(&[
        (1, 0, 0.0),
        (100, 1, 10.0),
        (200, 100, 20.0),
        (300, 200, 30.0),
        (400, 300, 40.0),
    ])
}

fn session() -> Caller {
    Caller::Session {
        session_id: "s-1".to_string(),
    }
}

// it: finds the session at the caller or an ancestor
#[test]
fn finds_the_session_at_the_caller_or_an_ancestor() {
    let chain = chain();
    assert_eq!(
        classify_caller(
            300,
            &session_at(300, 30.0),
            &|_, _| None,
            &lookup(&chain),
            f64::INFINITY
        ),
        session()
    );
    assert_eq!(
        classify_caller(
            400,
            &session_at(200, 20.0),
            &|_, _| None,
            &lookup(&chain),
            f64::INFINITY
        ),
        session()
    );
}

// it: classifies a chain reaching pid 1 without a match as the owner
#[test]
fn classifies_a_chain_reaching_pid_1_as_the_owner() {
    let chain = chain();
    assert_eq!(
        classify_caller(
            400,
            &no_session,
            &|_, _| None,
            &lookup(&chain),
            f64::INFINITY
        ),
        Caller::Owner
    );
    let single = table(&[(5, 0, 1.0)]);
    assert_eq!(
        classify_caller(
            5,
            &no_session,
            &|_, _| None,
            &lookup(&single),
            f64::INFINITY
        ),
        Caller::Owner
    );
}

// it: does not take a reused pid for a session
#[test]
fn does_not_take_a_reused_pid_for_a_session() {
    let chain = chain();
    assert_eq!(
        classify_caller(
            400,
            &session_at(200, 19.0),
            &|_, _| None,
            &lookup(&chain),
            f64::INFINITY
        ),
        Caller::Owner
    );
}

fn reason_of(caller: Caller) -> String {
    match caller {
        Caller::Unknown { reason } => reason,
        other => panic!("expected unknown, got {other:?}"),
    }
}

// it: answers unknown with a reason for every unverifiable chain
#[test]
fn answers_unknown_with_a_reason_for_every_unverifiable_chain() {
    let mut late = chain();
    late.insert(200, (100, 35.0));
    let mut missing = chain();
    missing.remove(&100);
    let mut cycle = chain();
    cycle.insert(100, (300, 5.0));
    let cases: Vec<(i32, Table, &str)> = vec![
        (1, chain(), "invalid caller pid 1"),
        (0, chain(), "invalid caller pid 0"),
        (-3, chain(), "invalid caller pid"),
        (999, chain(), "caller 999 cannot be read"),
        (400, late, "ancestor 200 started after its child 300"),
        (400, missing, "ancestor 100 cannot be read"),
        (300, cycle, "pid 300 appears twice"),
    ];
    for (pid, table, reason) in cases {
        let found = reason_of(classify_caller(
            pid,
            &no_session,
            &|_, _| None,
            &lookup(&table),
            f64::INFINITY,
        ));
        assert!(found.contains(reason), "{found} lacks {reason}");
    }
}

// it: answers unknown when the caller started after the connection was accepted
#[test]
fn answers_unknown_when_the_caller_started_after_the_connection() {
    let mut late = chain();
    late.insert(400, (300, 41.001));
    assert_eq!(
        classify_caller(400, &no_session, &|_, _| None, &lookup(&late), 40.0),
        Caller::Unknown {
            reason: "caller pid 400 was reused after it connected".to_string()
        }
    );
    let chain = chain();
    assert_eq!(
        classify_caller(400, &no_session, &|_, _| None, &lookup(&chain), 39.0),
        Caller::Owner
    );
    assert_eq!(
        classify_caller(400, &no_session, &|_, _| None, &lookup(&chain), 40.0),
        Caller::Owner
    );
}

// it: stops past the depth limit
#[test]
fn stops_past_the_depth_limit() {
    let levels = MAX_ANCESTRY_DEPTH + 5;
    let mut deep: Table = table(&[(1, 0, 0.0)]);
    for level in 0..levels {
        let parent = if level == levels - 1 {
            1
        } else {
            11 + level as i32
        };
        deep.insert(10 + level as i32, (parent, (levels - level) as f64));
    }
    assert_eq!(
        classify_caller(10, &no_session, &|_, _| None, &lookup(&deep), f64::INFINITY),
        Caller::Unknown {
            reason: format!("ancestry of 10 is deeper than {MAX_ANCESTRY_DEPTH}")
        }
    );
    let mut shallow: Table = table(&[(1, 0, 0.0)]);
    for level in 0..200 {
        let parent = if level == 199 { 1 } else { 11 + level };
        shallow.insert(10 + level, (parent, f64::from(200 - level)));
    }
    assert_eq!(
        classify_caller(
            10,
            &no_session,
            &|_, _| None,
            &lookup(&shallow),
            f64::INFINITY
        ),
        Caller::Owner
    );
}

// it: answers unknown for a process whose ancestry reaches a fleet job, before the session test
#[test]
fn answers_unknown_for_a_process_under_a_job_even_below_a_session() {
    let chain = chain();
    let job_at_300 = |pid: i32, info: &ProcessInfo| {
        (pid == 300 && info.started_at_ms == 30.0).then(|| "jabc".to_string())
    };
    assert_eq!(
        classify_caller(
            400,
            &session_at(200, 20.0),
            &job_at_300,
            &lookup(&chain),
            f64::INFINITY
        ),
        Caller::Unknown {
            reason: "caller is fleet job jabc".to_string()
        }
    );
    let other_start = |pid: i32, info: &ProcessInfo| {
        (pid == 300 && info.started_at_ms == 31.0).then(|| "jabc".to_string())
    };
    assert_eq!(
        classify_caller(
            400,
            &session_at(200, 20.0),
            &other_start,
            &lookup(&chain),
            f64::INFINITY
        ),
        session()
    );
}
