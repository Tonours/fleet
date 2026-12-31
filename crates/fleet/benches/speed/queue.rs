//! Queued starts, from the first request until the last agent has read its
//! task: `cargo bench --bench speed -- p12`, set by the `QUEUE_*` variables.

use crate::common::support::{Setup, run};
use crate::common::write_fleet;
use crate::doubles::{self, GitHub};
use crate::starts::{config, options, request};
use crate::threads::repos;
use crate::{Bench, elapsed_ms};
use fleet::daemon::daemon::start_daemon;
use fleet::storage::db::Storage;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

const CAP: i64 = 8;
const BUSY: &str = "SELECT count(*) FROM queued_starts q JOIN threads t ON t.id = q.thread
    WHERE q.state = 'started' AND t.state IN ('starting', 'working', 'blocked')";

fn number(name: &str, default: usize) -> usize {
    std::env::var(name).map_or(default, |value| value.parse().expect(name))
}

fn count(raw: &Connection, query: &str) -> i64 {
    raw.query_row(query, [], |row| row.get(0)).expect("count")
}

pub fn measure(bench: &Bench) {
    let case = std::env::var("QUEUE_CASE").unwrap_or_else(|_| "together".into());
    let (size, trials) = match case.as_str() {
        "hung" => (4, 1),
        "full" => (100, 1),
        "freed" => (9, 1),
        _ => (4, 5),
    };
    let size = number("QUEUE_SIZE", size);
    let trials = number("QUEUE_TRIALS", trials);
    let phase = |trial: usize| {
        let wait = (number("QUEUE_PHASE", 0) + trial * 3_700) % 10_000;
        Duration::from_millis(wait as u64)
    };
    let _server = bench.serve_terminals();
    let mut github = GitHub::new(&bench.bin());
    github.delay_ms = number("QUEUE_GH_MS", 1_300) as u64;
    github.fault = (case == "refused").then_some(doubles::Fault::Offline);
    github.save();
    let repos = repos();
    let setup = Setup::with_fleet(write_fleet(config(bench, Path::new(&repos.clone))));
    let file = setup.data_dir().join("fleet.sqlite");
    fs::create_dir_all(setup.data_dir()).expect("make the data directory");
    Storage::open(file.to_string_lossy().into_owned())
        .and_then(|storage| storage.close())
        .expect("make the database");
    let raw = Connection::open(&file).expect("open the database");
    raw.busy_timeout(Duration::from_secs(5))
        .expect("wait for writers");
    let most = Cell::new(0);
    let look = || most.set(most.get().max(count(&raw, BUSY)));
    run(async {
        let mut daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        let socket = daemon.socket_path.clone();
        let call = async |method: &str, params: Value| {
            request(&socket, json!({"method": method, "params": params})).await
        };
        let start = async |slug: &str| {
            let mut params = json!({
                "project": "p1", "slug": slug, "task": format!("Do {slug}."), "queue": "wide",
            });
            if std::env::var_os("QUEUE_BRANCH").is_some() || case == "refused" {
                params["branch"] = json!(format!("feat/{slug}-topic"));
            }
            call("thread-start", params).await;
        };
        let resolve_all = async || {
            let ids: Vec<String> = raw
                .prepare("SELECT id FROM threads WHERE state NOT IN ('resolved', 'starting')")
                .and_then(|mut query| query.query_map([], |row| row.get(0))?.collect())
                .expect("the live threads");
            for id in ids {
                call("thread-resolve", json!({"id": id, "noReport": true})).await;
            }
        };
        call("queue-max", json!({"queue": "wide", "max": CAP})).await;
        let mut times = Vec::new();
        for trial in 0..trials {
            tokio::time::sleep(phase(trial)).await;
            if number("QUEUE_MOVED", 1) == 1 {
                repos.commit(&format!("change-{trial}"));
            }
            if case == "hung" {
                fs::write(bench.bin().join(doubles::HANG), "").expect("hang one agent");
            }
            let slugs: Vec<_> = (0..size).map(|n| format!("t{trial}-{n}")).collect();
            let before = doubles::heard(&bench.root).len();
            let read = || {
                let heard = doubles::heard(&bench.root);
                let mut reads: HashMap<String, usize> = HashMap::new();
                for message in heard.iter().skip(before) {
                    if let Some(slug) = slugs
                        .iter()
                        .find(|slug| message.text.contains(&format!("Do {slug}.")))
                    {
                        *reads.entry(slug.clone()).or_default() += 1;
                    }
                }
                reads
            };
            let until = async |what: &str, done: &dyn Fn() -> bool| {
                let begun = Instant::now();
                while !done() {
                    look();
                    assert!(begun.elapsed() < Duration::from_secs(400), "never: {what}");
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            let started = Instant::now();
            for slug in &slugs {
                start(slug).await;
            }
            match case.as_str() {
                "together" => until("all read", &|| read().len() == size).await,
                "hung" => until("the others read", &|| read().len() == size - 1).await,
                "full" => until("the first 8 read", &|| read().len() == CAP as usize).await,
                "refused" => {
                    let failed = "SELECT count(*) FROM threads WHERE state = 'failed'";
                    until("all failed", &|| count(&raw, failed) == size as i64).await;
                }
                "freed" => {
                    until("the first read", &|| read().len() == CAP as usize).await;
                    tokio::time::sleep(phase(trial)).await;
                    let freed = Instant::now();
                    let id: String = raw
                        .query_row(
                            "SELECT id FROM threads WHERE slug = ?1",
                            [&slugs[0]],
                            |row| row.get(0),
                        )
                        .expect("the first thread");
                    call("thread-resolve", json!({"id": id, "noReport": true})).await;
                    until("the next read", &|| read().len() == CAP as usize + 1).await;
                    times.push(elapsed_ms(freed));
                }
                "pause" | "stop" => {
                    until("one is recorded", &|| count(&raw, BUSY) > 0).await;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let recorded = "SELECT count(*) FROM threads";
                    let asked = Instant::now();
                    if case == "pause" {
                        call("pause", json!({})).await;
                    } else {
                        daemon.stop().await.expect("stop Fleet");
                    }
                    let (took, kept) = (elapsed_ms(asked), count(&raw, recorded));
                    tokio::time::sleep(Duration::from_secs(11)).await;
                    assert_eq!(count(&raw, recorded), kept, "a start after the {case}");
                    let again = Instant::now();
                    if case == "pause" {
                        call("resume", json!({})).await;
                    } else {
                        daemon = start_daemon(options(bench, &setup))
                            .await
                            .expect("start Fleet again");
                    }
                    until("all read", &|| read().len() == size).await;
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    println!(
                        "{}",
                        json!({"case": case, "answered in ms": took, "recorded by then": kept,
                            "all read ms after it goes on": elapsed_ms(again) - 3_000.0,
                            "agents started": read().values().sum::<usize>(),
                            "threads": count(&raw, recorded)})
                    );
                }
                other => panic!("no case {other}"),
            }
            if case != "freed" {
                times.push(elapsed_ms(started));
            }
            assert!(read().values().all(|times| *times == 1), "{:?}", read());
            assert!(most.get() <= CAP, "{} slots of {CAP}", most.get());
            if trial + 1 < trials {
                resolve_all().await;
            }
        }
        times.sort_by(f64::total_cmp);
        let rank = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1].round();
        println!(
            "{}",
            json!({"case": case, "size": size, "n": times.len(), "p50 ms": rank(50), "p95 ms": rank(95),
                "most slots": most.get(), "samples": times.iter().map(|ms| ms.round()).collect::<Vec<_>>(),
                "load": fs::read_to_string("/proc/loadavg").unwrap_or_default().trim()})
        );
        if case != "hung" {
            daemon.stop().await.expect("stop Fleet");
        }
    });
}
