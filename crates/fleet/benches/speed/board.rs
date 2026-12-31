//! P4: the snapshot the dashboard and the desktop app read every few seconds.

use crate::common::support::{Setup, run};
use crate::common::write_fleet;
use crate::doubles::GitHub;
use crate::starts::{config, options, request};
use crate::threads::repos;
use crate::{Bench, elapsed_ms, report};
use fleet::daemon::daemon::start_daemon;
use fleet::storage::db::Storage;
use fleet::time::now_ms;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

const READS: usize = 200;
const LIVE_SESSIONS: usize = 2;
/// The owner's database changed in 34 of 99 windows of 5 s, the poll period.
const READS_PER_WRITE: usize = 3;
const READS_ALONE: usize = 30;
/// Past the second an observation of the terminals serves: a lone app reads every 5 s and pays a new one.
const ALONE_MS: u64 = 1_100;
/// The unfinished threads of the seed, and the live ones.
const SHOWN_THREADS: usize = 30 + LIVE_SESSIONS;
/// The seed gives a result to its first 128 threads, all but one of those shown.
const VERIFIED_THREADS: usize = 29;
/// The entries of a journal page when the reader names no limit.
const JOURNAL_PAGE: i64 = 50;

/// A sleeping thread of the seed. Each write renames it and adds a journal
/// entry, and the next read must show both.
const CHANGED: &str = "t110";

fn assert_current(snapshot: &Value, change: &str) {
    let threads = snapshot["threads"]["items"].as_array().expect("threads");
    let changed = threads.iter().find(|thread| thread["id"] == CHANGED);
    let slug = changed.map(|thread| &thread["slug"]);
    assert_eq!(slug, Some(&json!(change)), "a stale thread");
}

/// The journal page is the newest entries the database holds, up to the last
/// one shown, and the entry of the last write is among them.
fn assert_journal(events: &[Value], raw: &rusqlite::Connection, change: &str, written: i64) {
    let shown: Vec<(i64, String)> = events
        .iter()
        .map(|event| {
            let text = event["text"].as_str().expect("a text").to_string();
            (event["seq"].as_i64().expect("a seq"), text)
        })
        .collect();
    assert!(
        shown.iter().any(|(_, text)| text == change),
        "a stale journal"
    );
    let newest = shown.last().map(|(seq, _)| *seq);
    assert!(
        newest >= Some(written),
        "a journal without its last entries"
    );
    let mut stored: Vec<(i64, String)> = raw
        .prepare_cached("SELECT seq, text FROM journal WHERE seq <= ?1 ORDER BY seq DESC LIMIT ?2")
        .expect("read the journal")
        .query_map((newest, JOURNAL_PAGE), |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("read the journal")
        .collect::<Result<_, _>>()
        .expect("read the journal");
    stored.reverse();
    assert_eq!(shown, stored, "another journal");
}

/// Every thread and every journal entry points to the mission that holds it.
fn assert_linked(desktop: &Value) {
    let links = &desktop["feed"]["links"];
    let mut linked = 0;
    for mission in desktop["missions"].as_array().expect("missions") {
        assert!(mission["id"].as_str().is_some_and(|id| !id.is_empty()));
        for member in mission["members"].as_array().expect("members") {
            let thread = member["id"].as_str().expect("an id");
            assert_eq!(links[thread]["id"], mission["id"], "the link of {thread}");
            linked += 1;
        }
    }
    assert_eq!(linked, SHOWN_THREADS, "threads without a mission");
    for event in desktop["feed"]["events"].as_array().expect("a journal") {
        let thread = event["thread"].as_str().expect("a thread");
        assert!(event["mission"].is_string(), "an entry without a mission");
        assert_eq!(event["mission"], links[thread]["id"], "{event}");
    }
}

/// Every member and every mission shows its thread's last verified result.
fn assert_results(desktop: &Value, raw: &rusqlite::Connection) {
    let mut last = raw
        .prepare_cached(
            "SELECT reference FROM work_results WHERE thread = ?1
             ORDER BY coalesce(completed, observed) DESC, rowid DESC LIMIT 1",
        )
        .expect("read the results");
    let mut last = |thread: &Value| -> Value {
        let thread = thread.as_str().expect("an id");
        let reference: Option<String> = last
            .query_row([thread], |row| row.get(0))
            .optional()
            .expect("read the results");
        json!(reference)
    };
    let mut shown = 0;
    for mission in desktop["missions"].as_array().expect("missions") {
        assert_eq!(mission["success"]["reference"], last(&mission["root"]));
        for member in mission["members"].as_array().expect("members") {
            assert_eq!(member["success"]["reference"], last(&member["id"]));
            shown += usize::from(member["success"].is_object());
        }
    }
    assert_eq!(shown, VERIFIED_THREADS, "threads without a result");
}

fn newest_entry(raw: &rusqlite::Connection) -> i64 {
    raw.query_row("SELECT max(seq) FROM journal", [], |row| row.get(0))
        .expect("read the journal")
}

/// What a snapshot holds without its values: every field and the size of every
/// list. `assert_journal` and `assert_linked` cover the journal page.
fn outline(snapshot: &Value) -> Vec<String> {
    fn walk(value: &Value, path: &str, parts: &mut Vec<String>) {
        if path == ".desktop.feed.events" || path == ".desktop.feed.links" {
            return;
        }
        match value {
            Value::Object(fields) => {
                for (name, field) in fields {
                    walk(field, &format!("{path}.{name}"), parts);
                }
            }
            Value::Array(items) => {
                parts.push(format!("{path}[{}]", items.len()));
                for item in items {
                    walk(item, &format!("{path}[]"), parts);
                }
            }
            Value::Null => {}
            _ => parts.push(path.to_string()),
        }
    }
    let mut parts = Vec::new();
    walk(snapshot, "", &mut parts);
    parts
}

/// Every part that the reference code answered is still there, as many times,
/// so that a build which stopped reading one fails. A new part is free.
fn assert_complete(snapshot: &Value, method: &str) {
    let mut parts = BTreeMap::new();
    for part in outline(snapshot) {
        *parts.entry(part).or_insert(0) += 1;
    }
    let missing: Vec<_> = include_str!("parts.txt")
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("{method} ")))
        .filter(|line| {
            let (count, part) = line.split_once(' ').expect("a count and a part");
            parts.get(part).copied().unwrap_or(0) < count.parse::<usize>().expect("a count")
        })
        .collect();
    assert!(missing.is_empty(), "{method} lost {missing:?}");
}

/// The lists the seed and the live sessions fill, so that a snapshot reduced
/// from its first read on fails too.
fn assert_whole(snapshot: &Value, method: &str) {
    let lists: &[(&str, usize)] = if method == "board" {
        &[
            ("/threads/items", SHOWN_THREADS),
            ("/panes", LIVE_SESSIONS),
            ("/oneShots/items", 1),
            ("/sources", 1),
        ]
    } else {
        &[
            ("/threads/items", SHOWN_THREADS),
            ("/desktop/missions", SHOWN_THREADS),
            ("/desktop/feed/links", SHOWN_THREADS),
            ("/sources", 1),
        ]
    };
    for (path, size) in lists {
        let list = snapshot.pointer(path);
        let found = list.and_then(|list| match list {
            Value::Array(items) => Some(items.len()),
            Value::Object(items) => Some(items.len()),
            _ => None,
        });
        assert_eq!(found, Some(*size), "{method}{path}");
    }
}

/// A stopped Fleet with a database of the owner's size, and a connection to it.
pub fn seeded(bench: &Bench, repo: &Path) -> (Setup, rusqlite::Connection) {
    let setup = Setup::with_fleet(write_fleet(config(bench, repo)));
    std::fs::create_dir_all(setup.data_dir()).expect("make the data directory");
    let file = setup.data_dir().join("fleet.sqlite");
    let storage = Storage::open(file.to_string_lossy().into_owned()).expect("create the database");
    let (past, _) = storage.begin_run(1).expect("record a past run");
    drop(past);
    storage.close().expect("close the database");
    let raw = rusqlite::Connection::open(&file).expect("open the database");
    raw.busy_timeout(Duration::from_secs(5))
        .expect("wait for writers");
    raw.execute_batch(include_str!("seed.sql"))
        .expect("fill the database");
    (setup, raw)
}

pub fn measure(bench: &Bench) {
    let _server = bench.serve_terminals();
    GitHub::new(&bench.bin()).save();
    let repos = repos();
    let (setup, raw) = seeded(bench, Path::new(&repos.clone));
    run(async {
        let daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        for index in 0..LIVE_SESSIONS {
            request(
                &daemon.socket_path,
                json!({"method": "thread-start", "params": {
                    "project": "p1", "slug": format!("live-{index}"), "task": "Fix the login.",
                }}),
            )
            .await;
        }
        let mut cursor = Value::Null;
        for (method, name, reads, pause) in [
            ("board", "P4 board", READS, 20),
            ("desktop-snapshot", "P4 desktop snapshot", READS, 20),
            ("board", "P4 board, alone", READS_ALONE, ALONE_MS),
            (
                "desktop-snapshot",
                "P4 desktop snapshot, alone",
                READS_ALONE,
                ALONE_MS,
            ),
        ] {
            let mut times = Vec::new();
            let mut first = Value::Null;
            let mut change = String::new();
            for read in 0..reads {
                if read % READS_PER_WRITE == 0 {
                    change = format!("{method}-{pause}-{read}");
                    raw.execute_batch(&format!(
                        "BEGIN;
                         UPDATE threads SET slug = '{change}' WHERE id = '{CHANGED}';
                         INSERT INTO journal(at, kind, thread, subject, text)
                           VALUES (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'question', '{CHANGED}', 'Export', '{change}');
                         COMMIT;"
                    ))
                    .expect("write between reads");
                }
                tokio::time::sleep(Duration::from_millis(pause)).await;
                let written = newest_entry(&raw);
                let body = if method == "board" {
                    json!({"method": method})
                } else {
                    json!({"method": method, "params": {"cursor": cursor, "threads": []}})
                };
                let started = Instant::now();
                let snapshot = request(&daemon.socket_path, body).await;
                times.push(elapsed_ms(started));
                assert_current(&snapshot, &change);
                if method == "desktop-snapshot" {
                    let seq = snapshot["desktop"]["feed"]["cursor"]["seq"].as_i64();
                    let possible = written..=newest_entry(&raw);
                    assert!(
                        seq.is_some_and(|seq| possible.contains(&seq)),
                        "a cursor at {seq:?}, not in {possible:?}"
                    );
                    assert_linked(&snapshot["desktop"]);
                    let events = snapshot["desktop"]["feed"]["events"].as_array();
                    assert_journal(events.expect("a journal"), &raw, &change, written);
                    assert_results(&snapshot["desktop"], &raw);
                }
                if read == 0 {
                    first = snapshot.clone();
                    assert_complete(&snapshot, method);
                    assert_whole(&snapshot, method);
                }
                assert_eq!(outline(&snapshot), outline(&first), "{method} lost a part");
                cursor = snapshot["desktop"]["feed"]["cursor"].clone();
            }
            report(name, "ms", times);
        }
        raw.execute(
            "INSERT INTO work_results(thread, source, reference, revision, label, completed, observed)
             VALUES (?1, 'ci', 'run-new', 'new', 'tests passed', ?2, ?2)",
            (CHANGED, now_ms()),
        )
        .expect("add a result");
        // The cursor of the timed reads: a new result must reach an app already open.
        let body =
            json!({"method": "desktop-snapshot", "params": {"cursor": cursor, "threads": []}});
        let snapshot = request(&daemon.socket_path, body).await;
        assert_results(&snapshot["desktop"], &raw);
        daemon.stop().await.expect("stop Fleet");
    });
}
