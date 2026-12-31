//! P17: threads that sleep and wake at the same moment, from the start of
//! Fleet until each agent has read its wake. It runs only by name:
//! `p17 [threads] [condition] [rounds]`.
//!
//! Conditions: `calm`, `hung` (one agent never comes up) or `hung=<agents>`,
//! `slow` (every `hc` request takes 500 ms more), `loaded` (two busy threads per
//! core), `cpu=<ms>` (each boot also works that long), `pause` and `restart`
//! (2 s after the start, in the middle of the wakes).

use crate::common::support::{Setup, run};
use crate::common::write_fleet;
use crate::doubles::{self, GitHub};
use crate::starts::{config, options, request};
use crate::threads::repos;
use crate::{Bench, elapsed_ms, text};
use fleet::daemon::daemon::start_daemon;
use fleet::storage::db::{NewThread, NewWake, Storage, ThreadFields, ThreadState, WakeRuleName};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const NAME: &str = "p17";
const LAG: &str = "hc.lag";
const LAG_MS: u64 = 500;
const NEVER: &str = "-never";
const WORKS: &str = "-works-";
const EVENT: &str = "Go on, this is your wake.";
const MIDDLE: Duration = Duration::from_secs(2);
/// A hung start ends after 90 s, and the sweep tries it again.
const LIMIT: Duration = Duration::from_secs(500);

/// Runs this timing when it is the one asked for.
pub fn asked() -> bool {
    let words: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    if words.first().is_none_or(|word| word != NAME) {
        return false;
    }
    let Some(root) = crate::inside() else {
        std::process::exit(crate::isolated(&words));
    };
    crate::hc::exit_with_parent();
    measure(&Bench { root }, &words[1..]);
    true
}

fn root() -> PathBuf {
    PathBuf::from(std::env::var_os(crate::INSIDE).expect("a bench root"))
}

/// What an agent does before it boots, by the name of its folder.
pub fn before_boot() {
    let place = std::env::current_dir().expect("the agent's folder");
    let place = text(&place);
    if place.ends_with(NEVER) {
        std::thread::sleep(LIMIT * 2);
    }
    if let Some((_, ms)) = place.rsplit_once(WORKS) {
        work(ms.parse().expect("a time"));
    }
}

/// Spends `ms` of processor time.
fn work(ms: u64) {
    let used = || {
        // SAFETY: timespec is plain data and clock_gettime only fills it.
        unsafe {
            let mut time: libc::timespec = std::mem::zeroed();
            libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time);
            time.tv_sec as u64 * 1_000 + time.tv_nsec as u64 / 1_000_000
        }
    };
    while used() < ms {
        std::hint::black_box((0..10_000_u64).sum::<u64>());
    }
}

/// What every request of `hc` takes on top, in the slow condition.
pub fn lag() {
    static LAGS: OnceLock<bool> = OnceLock::new();
    if *LAGS.get_or_init(|| root().join(LAG).exists()) {
        std::thread::sleep(Duration::from_millis(LAG_MS));
    }
}

struct Case {
    threads: usize,
    condition: String,
}

impl Case {
    fn hung(&self) -> usize {
        match self.condition.strip_prefix("hung") {
            Some("") => 1,
            Some(count) => count[1..].parse().expect("a number of agents"),
            None => 0,
        }
    }

    fn folder(&self, index: usize) -> String {
        if index < self.hung() {
            return format!("{index}{NEVER}");
        }
        match self.condition.strip_prefix("cpu=") {
            Some(ms) => format!("{index}{WORKS}{ms}"),
            None => index.to_string(),
        }
    }
}

fn measure(bench: &Bench, words: &[String]) {
    let word = |at: usize, usual: &str| words.get(at).map_or(usual, String::as_str).to_string();
    let case = Case {
        threads: word(0, "10").parse().expect("a number of threads"),
        condition: word(1, "calm"),
    };
    assert!(
        case.hung() < case.threads,
        "p17 measures the agents that come up: ask for more than {} threads",
        case.hung()
    );
    let rounds: usize = word(2, "5").parse().expect("a number of rounds");
    assert!(rounds > 0, "p17 needs at least one round");
    if case.condition == "slow" {
        std::fs::write(bench.root.join(LAG), "").expect("slow hc down");
    }
    let busy = AtomicBool::new(case.condition == "loaded");
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..cores * 2 {
            scope.spawn(|| {
                while busy.load(Ordering::Relaxed) {
                    std::hint::black_box((0..10_000_u64).sum::<u64>());
                }
            });
        }
        let (mut all, mut last, mut stops) = (Vec::new(), Vec::new(), Vec::new());
        for round in 0..rounds {
            let (read, stop) = once(bench, &case, round);
            last.push(read.iter().copied().fold(0., f64::max));
            all.extend(read);
            stops.push(stop);
        }
        busy.store(false, Ordering::Relaxed);
        let label = format!("P17 {} threads, {}", case.threads, case.condition);
        println!("| Measure | n | p50 | p95 | raw |\n| --- | --- | --- | --- | --- |");
        row(&format!("{label}: a thread reads its wake"), &all, false);
        row(&format!("{label}: the last one does"), &last, true);
        row(&format!("{label}: Fleet stops"), &stops, true);
    });
}

fn row(measure: &str, samples: &[f64], raw: bool) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = |percent: usize| sorted[(sorted.len() * percent).div_ceil(100) - 1];
    let raw: Vec<String> = samples
        .iter()
        .filter(|_| raw)
        .map(|sample| format!("{sample:.0}"))
        .collect();
    println!(
        "| {measure} | {} | {:.0} ms | {:.0} ms | {} |",
        sorted.len(),
        rank(50),
        rank(95),
        raw.join(" ")
    );
}

fn seed(setup: &Setup, places: &[PathBuf]) {
    let storage = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("open the database");
    for (index, place) in places.iter().enumerate() {
        let id = format!("tw{index:03}");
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
            event: EVENT.into(),
            cause: None,
            question_id: None,
            session_id: None,
        };
        assert!(storage.sleep_interrupted(&id, &wake).expect("sleep"));
    }
}

/// The wakes read so far, without what the agents got on their command lines.
fn wakes(bench: &Bench) -> Vec<doubles::Heard> {
    let mut heard = doubles::heard(&bench.root);
    heard.retain(|heard| heard.text.contains(EVENT));
    heard
}

/// When the agent of each place read its wake.
async fn all_read(bench: &Bench, places: &[PathBuf], started: Instant) -> Vec<f64> {
    let mut read: Vec<Option<f64>> = vec![None; places.len()];
    while read.iter().any(Option::is_none) {
        assert!(started.elapsed() < LIMIT, "not every agent read: {read:?}");
        for heard in wakes(bench) {
            if let Some(at) = places.iter().position(|place| *place == heard.place) {
                read[at].get_or_insert(elapsed_ms(started));
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    read.into_iter().flatten().collect()
}

fn once(bench: &Bench, case: &Case, round: usize) -> (Vec<f64>, f64) {
    let mut server = Some(bench.serve_terminals());
    let _ = std::fs::remove_file(bench.root.join("heard"));
    GitHub::new(&bench.bin()).save();
    let repos = repos();
    let setup = Setup::with_fleet(write_fleet(config(bench, Path::new(&repos.clone))));
    let folder = bench.root.join(format!("round{round}"));
    std::fs::create_dir(&folder).expect("make the folder of a round");
    let places: Vec<PathBuf> = (0..case.threads)
        .map(|index| {
            let place = folder.join(case.folder(index));
            std::fs::create_dir(&place).expect("make a thread folder");
            place.canonicalize().expect("a thread folder")
        })
        .collect();
    seed(&setup, &places);
    let measured = run(async {
        let started = Instant::now();
        let mut daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        let mut stop = None;
        match case.condition.as_str() {
            "pause" => {
                tokio::time::sleep(MIDDLE).await;
                request(&daemon.socket_path, json!({"method": "pause"})).await;
                tokio::time::sleep(MIDDLE).await;
                request(&daemon.socket_path, json!({"method": "resume"})).await;
            }
            "restart" => {
                tokio::time::sleep(MIDDLE).await;
                let from = Instant::now();
                daemon.stop().await.expect("stop Fleet");
                stop = Some(elapsed_ms(from));
                daemon = start_daemon(options(bench, &setup))
                    .await
                    .expect("start Fleet again");
            }
            _ => {}
        }
        let read = all_read(bench, &places[case.hung()..], started).await;
        if case.hung() > 0 {
            server.take();
        }
        let from = Instant::now();
        daemon.stop().await.expect("stop Fleet");
        (read, stop.unwrap_or_else(|| elapsed_ms(from)))
    });
    let storage = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("open the database");
    let mut again = 0;
    for index in case.hung()..case.threads {
        let sessions = storage
            .thread_sessions(&format!("tw{index:03}"))
            .expect("read the sessions");
        again += sessions.len().saturating_sub(1);
        let open = sessions
            .iter()
            .filter(|session| session.ended_at.is_none())
            .count();
        assert!(open < 2, "a thread has {open} open sessions");
    }
    if again > 0 {
        println!("{again} starts were done again");
    }
    let heard = wakes(bench);
    let twice = places
        .iter()
        .filter(|place| heard.iter().filter(|one| one.place == **place).count() > 1)
        .count();
    if twice > 0 {
        println!("{twice} agents read their wake twice");
    }
    measured
}
