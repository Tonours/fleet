//! P9: `thread-steer` to a thread at rest, from the request to the agent that has read it.

use crate::common::support::{Setup, run};
use crate::common::write_fleet;
use crate::doubles::{self, GitHub};
use crate::starts::{config, options, request};
use crate::threads::repos;
use crate::{Bench, TRIALS, elapsed_ms, report, text};
use fleet::daemon::daemon::start_daemon;
use fleet::storage::db::{NewThread, NewWake, Storage, ThreadFields, ThreadState, WakeRuleName};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const THREADS: usize = 3;
/// The time between two passes of the daemon over its threads.
pub const PASS_MS: f64 = 10_000.;
/// Steps that spread the trials evenly over a pass, in no regular order.
pub const GOLDEN: f64 = 0.618_033_988_75;
const LIMIT: Duration = Duration::from_secs(60);

/// Threads that slept when Fleet stopped, so its first pass starts their agents.
pub fn seed(setup: &Setup, places: &[PathBuf]) {
    let storage = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("open the database");
    for (index, place) in places.iter().enumerate() {
        let id = thread(index);
        storage
            .record_thread(&NewThread {
                id: id.clone(),
                project: "p1".into(),
                slug: format!("topic-{index}"),
                repo: None,
                dir: text(place),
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
            .expect("record a thread");
        storage
            .set_thread_state(&id, ThreadState::Working, &ThreadFields::default())
            .expect("a working thread");
        let wake = NewWake {
            head: None,
            key: format!("{id}:resumed:seed"),
            rule: WakeRuleName::Resumed,
            event: "Go on.".into(),
            cause: None,
            question_id: None,
            session_id: None,
        };
        assert!(storage.sleep_interrupted(&id, &wake).expect("sleep"));
    }
}

pub fn thread(index: usize) -> String {
    format!("tw{index:03}")
}

/// How many times the agent in `place` has read a message that holds `words`.
pub fn copies(bench: &Bench, place: &Path, words: &str) -> usize {
    doubles::heard(&bench.root)
        .iter()
        .filter(|heard| heard.place == place && heard.text.contains(words))
        .count()
}

pub async fn read(bench: &Bench, place: &Path, words: &str) {
    let started = Instant::now();
    while copies(bench, place, words) == 0 {
        assert!(started.elapsed() < LIMIT, "no agent read {words}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Steers one thread, and gives the time to the answer and to the agent.
pub async fn steer(
    bench: &Bench,
    socket: &Path,
    place: &Path,
    index: usize,
    words: &str,
) -> (f64, f64) {
    let started = Instant::now();
    let steer = json!({"id": thread(index), "request": words});
    let sent = request(socket, json!({"method": "thread-steer", "params": steer})).await;
    let answered = elapsed_ms(started);
    assert_eq!(sent["queued"], true, "{sent}");
    read(bench, place, words).await;
    (answered, elapsed_ms(started))
}

pub fn places(bench: &Bench, count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|index| {
            let place = bench.root.join(format!("steered-{index}"));
            std::fs::create_dir(&place).expect("make a thread folder");
            place.canonicalize().expect("a thread folder")
        })
        .collect()
}

pub fn measure(bench: &Bench) {
    let _server = bench.serve_terminals();
    GitHub::new(&bench.bin()).save();
    let repos = repos();
    let setup = Setup::with_fleet(write_fleet(config(bench, Path::new(&repos.clone))));
    let places = places(bench, THREADS);
    seed(&setup, &places);
    run(async {
        let daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        for place in &places {
            read(bench, place, "Go on.").await;
        }
        let steered = places.iter().enumerate().map(|(index, place)| {
            let socket = &daemon.socket_path;
            async move {
                let mut times = Vec::new();
                for trial in (index..TRIALS).step_by(THREADS) {
                    let wait = PASS_MS * (trial as f64 * GOLDEN).fract();
                    tokio::time::sleep(Duration::from_secs_f64(wait / 1e3)).await;
                    let words = format!("Steer {trial}.");
                    times.push(steer(bench, socket, place, index, &words).await);
                }
                times
            }
        });
        let times = futures_util::future::join_all(steered).await.concat();
        for (index, place) in places.iter().enumerate() {
            for trial in (index..TRIALS).step_by(THREADS) {
                assert_eq!(copies(bench, place, &format!("Steer {trial}.")), 1);
            }
        }
        daemon.stop().await.expect("stop Fleet");
        let (answered, read) = times.into_iter().unzip();
        report("P9 steer to a thread at rest, answer", "ms", answered);
        report(
            "P9 steer to a thread at rest, read by its agent",
            "ms",
            read,
        );
    });
}
