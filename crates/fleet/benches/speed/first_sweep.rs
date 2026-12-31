//! P13: the first read of the PRs after the daemon starts again, and P14: the
//! read of threads without a PR, which every sweep makes.
//!
//! `SPEED_P13="<threads> <gh ms> <repositories> <calm|still|cut|offline|limited> <lanes>"`
//! measures one other case, of P14 too.

use crate::common::support::run;
use crate::doubles::{Fault, GitHub, install};
use crate::gh_reads::pull;
use crate::threads::{Env, project, setup_with};
use crate::{Bench, TRIALS, elapsed_ms, report, text};
use fleet::storage::db::{PrState, ThreadPr, ThreadState};
use serde_json::json;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const CASE: &str = "SPEED_P13";
const USUAL: &str = "30 1300 1 calm 6";
/// What GitHub took for each more PR in one call: 1.0 s for one, 4.0 s for 40.
const PER_PR_MS: u64 = 75;
const APPROVED: &str = "approved, waiting for a merge";

struct Case {
    with_pr: bool,
    threads: usize,
    delay_ms: u64,
    repositories: usize,
    condition: String,
    lanes: usize,
}

impl Case {
    fn chosen(with_pr: bool) -> Self {
        let words = std::env::var(CASE).unwrap_or_else(|_| USUAL.into());
        let words: Vec<&str> = words.split_whitespace().collect();
        let number = |at: usize| words[at].parse().expect("a number in the case");
        Self {
            with_pr,
            threads: number(0),
            delay_ms: number(1) as u64,
            repositories: number(2),
            condition: words[3].into(),
            lanes: number(4),
        }
    }

    fn fault(&self) -> Option<Fault> {
        match self.condition.as_str() {
            "calm" | "still" => None,
            "cut" => Some(Fault::Cut),
            "offline" => Some(Fault::Offline),
            "limited" => Some(Fault::Limited),
            other => panic!("no condition {other}"),
        }
    }

    fn changed(&self) -> usize {
        if self.condition == "still" {
            return 0;
        }
        self.threads.div_ceil(10)
    }
}

#[derive(Default)]
struct Counts {
    sweeps: Vec<f64>,
    calls: Vec<f64>,
    changes: Vec<f64>,
}

pub fn measure(bench: &Bench, with_pr: bool) {
    let case = Case::chosen(with_pr);
    let next = AtomicUsize::new(0);
    let lane = || {
        let mut counts = Counts::default();
        loop {
            let trial = next.fetch_add(1, Ordering::Relaxed);
            if trial >= TRIALS {
                return counts;
            }
            let bin = bench.root.join(format!("restart-{with_pr}-{trial}"));
            std::fs::create_dir(&bin).expect("make a bin");
            install(&bin);
            std::thread::scope(|scope| {
                let trial = scope.spawn(|| run(one_trial(&bin, &case, &mut counts)));
                trial.join().expect("finish the trial");
            });
        }
    };
    let mut all = Counts::default();
    std::thread::scope(|scope| {
        let lanes: Vec<_> = (0..case.lanes).map(|_| scope.spawn(lane)).collect();
        for lane in lanes {
            let counts = lane.join().expect("finish the lane");
            all.sweeps.extend(counts.sweeps);
            all.calls.extend(counts.calls);
            all.changes.extend(counts.changes);
        }
    });
    let label = format!(
        "{} {} threads, {} repositories, gh {} ms, {}",
        if with_pr { "P13" } else { "P14" },
        case.threads,
        case.repositories,
        case.delay_ms,
        case.condition
    );
    report(&format!("{label}: sweep"), "ms", all.sweeps);
    report(&format!("{label}: gh commands"), "calls", all.calls);
    if !all.changes.is_empty() {
        report(&format!("{label}: change stored"), "ms", all.changes);
    }
}

/// One PR in ten is approved, or opened, between the last read of a daemon and
/// the first read of the next one, except in a `still` case.
async fn one_trial(bin: &Path, case: &Case, counts: &mut Counts) {
    let mut github = GitHub::new(bin);
    github.prs = (0..case.threads)
        .map(|index| {
            let mut pr = pull(index);
            pr["url"] = json!(url(case, index));
            pr["statusCheckRollup"][0]["status"] = json!("COMPLETED");
            pr["statusCheckRollup"][0]["conclusion"] = json!("SUCCESS");
            pr
        })
        .collect();
    let opened = std::mem::take(&mut github.prs);
    if case.with_pr {
        github.prs = opened.clone();
    }
    github.save();
    let gh = text(&bin.join("gh"));
    let env = setup_with(vec![project()], |deps| deps.gh = Some(gh.clone()));
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("open");
    for index in 0..case.threads {
        place(&env, &raw, case, index);
    }
    env.threads.pr_sweep().await.expect("the last read");

    for mut pr in opened.into_iter().rev().step_by(10).take(case.changed()) {
        pr["reviewDecision"] = json!("APPROVED");
        github.prs.retain(|known| known["number"] != pr["number"]);
        github.prs.push(pr);
    }
    github.delay_ms = case.delay_ms;
    github.per_pr_ms = PER_PR_MS;
    github.fault = case.fault();
    github.save();
    let threads = (env.restart)(&|deps| deps.gh = Some(gh.clone()));
    let approved = || -> usize {
        let count = "SELECT count(*) FROM threads WHERE pr_waiting = ?1";
        let read = raw.query_row(count, [APPROVED], |row| row.get::<_, i64>(0));
        read.expect("count") as usize
    };
    let started = Instant::now();
    let reaches_github = matches!(case.condition.as_str(), "calm" | "cut");
    let changes = async {
        let mut seen = Vec::new();
        while reaches_github && seen.len() < case.changed() {
            while seen.len() < approved() {
                seen.push(elapsed_ms(started));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        seen
    };
    let sweep = async {
        threads.pr_sweep().await.expect("the first sweep");
        let took = elapsed_ms(started);
        assert!(
            !reaches_github || approved() == case.changed(),
            "lost changes"
        );
        took
    };
    let (sweep, changes) = tokio::join!(sweep, changes);
    github.assert_understood();
    counts.sweeps.push(sweep);
    counts.calls.push(github.calls() as f64);
    counts.changes.extend(changes);
}

fn url(case: &Case, index: usize) -> String {
    format!("{}/pull/{}", repository(case, index), index + 1)
}

fn repository(case: &Case, index: usize) -> String {
    format!("https://github.com/acme/app{}", index % case.repositories)
}

/// A sleeping thread in its own checkout, on an open PR of its branch.
fn place(env: &Env, raw: &rusqlite::Connection, case: &Case, index: usize) {
    let (id, branch) = (format!("t{index}"), format!("feat/{index}"));
    let dir = format!("{}/w{index}", env.dir);
    std::fs::create_dir(&dir).expect("make a checkout");
    let origin = format!("{}.git", repository(case, index));
    for args in [
        &["init", "-q", "-b", &branch][..],
        &["remote", "add", "origin", &origin],
    ] {
        let status = Command::new("git").arg("-C").arg(&dir).args(args).status();
        assert!(status.expect("run git").success(), "{args:?}");
    }
    env.record(&id, "p1");
    env.storage
        .prepare_thread(&id, Some((&branch, "main")))
        .expect("name the branch");
    let pr = ThreadPr {
        number: index as i64 + 1,
        url: url(case, index),
        state: PrState::Open,
        waiting: None,
    };
    let pr = case.with_pr.then_some(pr);
    env.storage.set_thread_pr(&id, pr.as_ref()).expect("the PR");
    env.storage
        .set_thread_state(&id, ThreadState::Sleeping, &Default::default())
        .expect("sleep");
    raw.execute(
        "UPDATE threads SET dir = ?1, repo = ?1 WHERE id = ?2",
        [&dir, &id],
    )
    .expect("place the thread");
}
