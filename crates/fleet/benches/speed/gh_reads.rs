//! P1: GitHub commands per simulated hour, over the threads of a real week.

use crate::common::support::run;
use crate::doubles::{Fault, GitHub, install};
use crate::threads::{Env, project, setup_with};
use crate::{Bench, TRIALS, report, text};
use fleet::daemon::threads::PR_SWEEP_MS;
use fleet::storage::db::{PrState, SessionOutcome, ThreadPr, ThreadState};
use fleet::time::skew_clock;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const HOUR_MS: u64 = 3_600_000;
const IDLE: usize = 25;
const CHECKS_RUNNING: usize = 4;
/// Sleeping threads whose PR Fleet knows by its address, not by its branch.
const TARGETED: usize = 18;
/// Reviews GitHub receives in one hour, each on another idle PR.
const REVIEWS: usize = 5;
const MINUTE_MS: u64 = 60_000;

/// The longest Fleet may take to see a change again, in sweeps: a PR with
/// running checks is read every minute, an idle one every five.
const RUNNING_SWEEPS: usize = 2;
const IDLE_SWEEPS: usize = 10;

/// Trials share nothing, the simulated clock included, so they run side by side.
const LANES: usize = 8;

#[derive(Default)]
struct Counts {
    online: Vec<f64>,
    offline: Vec<f64>,
    reviews: Vec<f64>,
    checks: Vec<f64>,
}

pub fn measure(bench: &Bench) {
    let next = AtomicUsize::new(0);
    let lane = || {
        let mut counts = Counts::default();
        loop {
            let trial = next.fetch_add(1, Ordering::Relaxed);
            if trial >= TRIALS {
                return counts;
            }
            let bin = bench.root.join(format!("gh-{trial}"));
            std::fs::create_dir(&bin).expect("make a bin");
            install(&bin);
            run(one_trial(&bin, &mut counts));
        }
    };
    let mut all = Counts::default();
    std::thread::scope(|scope| {
        let lanes: Vec<_> = (0..LANES).map(|_| scope.spawn(lane)).collect();
        for lane in lanes {
            let counts = lane.join().expect("finish the lane");
            all.online.extend(counts.online);
            all.offline.extend(counts.offline);
            all.reviews.extend(counts.reviews);
            all.checks.extend(counts.checks);
        }
    });
    report("P1 gh commands per hour, online", "calls", all.online);
    report("P1 gh commands per hour, offline", "calls", all.offline);
    report("P1 time until a review decision is seen", "s", all.reviews);
    report("P1 time until a check result is seen", "s", all.checks);
}

async fn one_trial(bin: &Path, counts: &mut Counts) {
    let mut fleet = Fleet::new(bin);
    fleet.hour(&mut Counts::default()).await;
    fleet.github.save();
    let calls = fleet.hour(counts).await;
    counts.online.push(calls as f64);
    fleet.github.fault = Some(Fault::Offline);
    fleet.github.save();
    for _ in 0..HOUR_MS / PR_SWEEP_MS {
        fleet.sweep().await;
    }
    counts.offline.push(fleet.github.calls() as f64);
    fleet.github.fault = None;
    fleet.github.prs[IDLE]["statusCheckRollup"] = check(false);
    fleet.github.save();
    fleet
        .sees(
            "the end of the checks after the outage",
            RUNNING_SWEEPS,
            |fleet| fleet.checks_of(IDLE) == "passed",
        )
        .await;
    fleet.every_pr_changes().await;
    fleet.github.assert_understood();
    // Followed by its branch, which `gh pr list` leaves out once merged by default.
    fleet.github.prs[TARGETED]["state"] = json!("MERGED");
    fleet.github.save();
    fleet
        .sees("a merge", IDLE_SWEEPS, |fleet| {
            let pr = fleet.env.thread(&format!("t{TARGETED}")).pr;
            pr.is_some_and(|pr| pr.state == PrState::Merged)
        })
        .await;
}

struct Fleet {
    env: Env,
    raw: rusqlite::Connection,
    github: GitHub,
    commits: usize,
}

fn check(running: bool) -> Value {
    let (status, conclusion, completed) = if running {
        ("IN_PROGRESS", "", None)
    } else {
        ("COMPLETED", "SUCCESS", Some("2026-12-20T10:00:00Z"))
    };
    json!([{
        "__typename": "CheckRun",
        "name": "test",
        "status": status,
        "conclusion": conclusion,
        "completedAt": completed,
    }])
}

/// A review decision, and what Fleet then says of the PR.
fn review(approve: bool) -> (&'static str, &'static str) {
    if approve {
        ("APPROVED", "approved, waiting for a merge")
    } else {
        ("CHANGES_REQUESTED", "changes requested")
    }
}

/// What GitHub records at one moment of the hour, and what Fleet then says of the PR.
#[derive(Debug)]
struct Change {
    at: u64,
    index: usize,
    field: &'static str,
    value: Value,
    told: &'static str,
}

pub fn pull(index: usize) -> Value {
    json!({
        "number": index + 1,
        "url": url(index),
        "state": "OPEN",
        "headRefOid": commit(index),
        "headRefName": branch(index),
        "isCrossRepository": false,
        "isDraft": false,
        "reviewDecision": "REVIEW_REQUIRED",
        "statusCheckRollup": check(index >= IDLE),
        "author": {"login": "owner"},
        "reviews": [],
    })
}

fn commit(index: usize) -> String {
    format!("{index:040x}")
}

fn url(index: usize) -> String {
    format!("https://github.com/acme/app/pull/{}", index + 1)
}

fn branch(index: usize) -> String {
    format!("feat/{index}")
}

impl Fleet {
    fn new(bin: &Path) -> Self {
        let mut github = GitHub::new(bin);
        github.prs = (0..=IDLE + CHECKS_RUNNING).map(pull).collect();
        github.save();
        let gh = text(&bin.join("gh"));
        let env = setup_with(vec![project()], |deps| {
            deps.gh = Some(gh);
            deps.quiet_pr_ms = None;
        });
        // `gh` finds the PRs of a branch only from a checkout with a remote.
        let origin = "https://github.com/acme/app.git";
        for args in [&["init", "-q"][..], &["remote", "add", "origin", origin]] {
            let status = Command::new("git")
                .arg("-C")
                .arg(&env.dir)
                .args(args)
                .status();
            assert!(status.expect("run git").success(), "{args:?}");
        }
        let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir))
            .expect("open the database");
        for index in 0..=IDLE + CHECKS_RUNNING {
            let id = format!("t{index}");
            env.record(&id, "p1");
            env.session(&format!("s{index}"), &id, &format!("agent-{index}"));
            env.storage
                .prepare_thread(&id, Some((&branch(index), "main")))
                .expect("name the branch");
            env.storage
                .set_thread_pr(
                    &id,
                    Some(&ThreadPr {
                        number: index as i64 + 1,
                        url: url(index),
                        state: PrState::Open,
                        waiting: None,
                    }),
                )
                .expect("record the PR");
            let asleep = index < IDLE + CHECKS_RUNNING;
            if asleep {
                env.end_session(&format!("s{index}"), SessionOutcome::Ended);
            }
            let state = if asleep {
                ThreadState::Sleeping
            } else {
                ThreadState::Working
            };
            env.storage
                .set_thread_state(&id, state, &Default::default())
                .expect("set the state");
            raw.execute(
                "UPDATE threads SET dir = ?, repo = ? WHERE id = ?",
                [env.dir.as_str(), env.dir.as_str(), id.as_str()],
            )
            .expect("place the thread");
            if index < TARGETED {
                raw.execute(
                    "INSERT INTO thread_pr_targets(thread, url) VALUES (?, ?)",
                    [id.as_str(), url(index).as_str()],
                )
                .expect("target the PR");
            }
        }
        Self {
            env,
            raw,
            github,
            commits: IDLE + CHECKS_RUNNING,
        }
    }

    async fn sweep(&self) {
        self.env.threads.pr_sweep().await.expect("sweep the PRs");
        skew_clock(PR_SWEEP_MS as i64);
    }

    async fn sees(&self, what: &str, sweeps: usize, seen: impl Fn(&Self) -> bool) {
        for _ in 0..sweeps {
            self.sweep().await;
            if seen(self) {
                return;
            }
        }
        panic!("{what} was not stored after {sweeps} sweeps");
    }

    /// The timed hours change ten PRs. No other may be left out of the reads.
    async fn every_pr_changes(&mut self) {
        let mut told = Vec::new();
        for pr in &mut self.github.prs {
            let approve = pr["reviewDecision"] != "APPROVED";
            let (decision, tells) = review(approve);
            pr["statusCheckRollup"] = check(false);
            pr["reviewDecision"] = json!(decision);
            told.push(tells);
        }
        self.github.save();
        self.sees("a change of every PR", IDLE_SWEEPS, |fleet| {
            told.iter().enumerate().all(|(index, tells)| {
                let pr = fleet.env.thread(&format!("t{index}")).pr;
                pr.and_then(|pr| pr.waiting).as_deref() == Some(*tells)
            })
        })
        .await;
    }

    /// The check result Fleet stored for the PR's current commit, which its CI
    /// recovery and its messages to the agents start from.
    fn checks_of(&self, index: usize) -> String {
        let read = self.raw.query_row(
            "SELECT checks FROM ci_reads WHERE thread = ?1 AND head = ?2",
            [
                format!("t{index}").as_str(),
                self.github.prs[index]["headRefOid"]
                    .as_str()
                    .expect("a commit"),
            ],
            |row| row.get(0),
        );
        read.unwrap_or_default()
    }

    /// The changes of an hour, each between two sweeps. The minute inside the
    /// slot moves with the change, across the read cycle.
    fn changes(&self) -> Vec<Change> {
        let at = |minute: usize| minute as u64 * MINUTE_MS + MINUTE_MS / 2;
        let reviewed = |event: usize| {
            let index = event * 5 + event;
            let approve = self.github.prs[index]["reviewDecision"] != "APPROVED";
            let (decision, told) = review(approve);
            Change {
                at: at(event * 60 / REVIEWS + event),
                index,
                field: "reviewDecision",
                value: json!(decision),
                told,
            }
        };
        // Every PR with running checks, the working thread's included, sees them
        // end, then start again on its next push.
        let checks = (0..=CHECKS_RUNNING).flat_map(|event| {
            [(0, false, "awaiting review"), (6, true, "checks running")].map(
                |(later, running, told)| Change {
                    at: at(3 + event * 10 + later),
                    index: IDLE + event,
                    field: "statusCheckRollup",
                    value: check(running),
                    told,
                },
            )
        });
        let mut changes: Vec<_> = (0..REVIEWS).map(reviewed).chain(checks).collect();
        changes.sort_by_key(|change| change.at);
        changes
    }

    /// One hour at the daemon's own pace; `counts` gets the seconds each change
    /// waited before Fleet stored it. Returns the commands of the hour; the last
    /// changes may need a few sweeps more.
    async fn hour(&mut self, counts: &mut Counts) -> usize {
        let mut coming = self.changes().into_iter().peekable();
        let mut waiting: Vec<Change> = Vec::new();
        let mut calls = 0;
        for now in (0..2 * HOUR_MS).step_by(PR_SWEEP_MS as usize) {
            if now >= HOUR_MS && waiting.is_empty() {
                break;
            }
            while let Some(change) = coming.next_if(|change| change.at <= now) {
                let pr = &mut self.github.prs[change.index];
                pr[change.field] = change.value.clone();
                if change.told == "checks running" {
                    self.commits += 1;
                    pr["headRefOid"] = json!(commit(self.commits));
                }
                self.github.update();
                waiting.push(change);
            }
            self.sweep().await;
            if now < HOUR_MS {
                calls = self.github.calls();
            }
            waiting.retain(|change| {
                let seen = self.env.thread(&format!("t{}", change.index)).pr;
                let seen = seen.and_then(|pr| pr.waiting).as_deref() == Some(change.told);
                let checks = match change.told {
                    "awaiting review" => "passed",
                    "checks running" => "running",
                    _ => "",
                };
                if seen && !checks.is_empty() {
                    let stored = self.checks_of(change.index);
                    assert_eq!(stored, checks, "the result behind {change:?}");
                }
                if seen {
                    let delay = (now - change.at) as f64 / 1_000.0;
                    match (change.field, change.told) {
                        ("reviewDecision", _) => counts.reviews.push(delay),
                        (_, "awaiting review") => counts.checks.push(delay),
                        _ => {}
                    }
                }
                !seen
            });
        }
        assert!(coming.next().is_none(), "a change never came");
        assert!(waiting.is_empty(), "lost changes: {waiting:?}");
        calls
    }
}
