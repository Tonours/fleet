mod common;
#[path = "common/threads.rs"]
mod support;

use common::gh::{FakeGh, fake_gh};
use common::support::run;
use fleet::storage::db::{NewWake, PrState, ThreadPr, ThreadState, WakeRuleName};
use serde_json::{Value, json};
use std::process::Command;
use support::{Env, project, setup_with};

const OFFLINE: &str = "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com";

struct T {
    env: Env,
    gh: FakeGh,
}

fn url(number: usize) -> String {
    format!("https://github.com/acme/app/pull/{number}")
}

fn pull(number: usize, conclusion: &str) -> Value {
    json!({
        "number": number,
        "url": url(number),
        "state": "OPEN",
        "headRefOid": format!("{number:040x}"),
        "headRefName": format!("feat/{number}"),
        "isCrossRepository": false,
        "isDraft": false,
        "reviewDecision": "",
        "statusCheckRollup": [{"name": "test", "status": "COMPLETED", "conclusion": conclusion}],
        "author": {"login": "owner"},
        "reviews": [],
    })
}

fn on_branch(number: usize, conclusion: &str) -> Value {
    json!({
        "argv": ["pr", "list", "--head", format!("feat/{number}")],
        "stdout": json!([pull(number, conclusion)]).to_string(),
    })
}

fn git(dir: &str, args: &[&str]) {
    let status = Command::new("git").arg("-C").arg(dir).args(args).status();
    assert!(status.expect("git").success(), "{args:?}");
}

/// Three sleeping threads `t1` to `t3`, each on the open PR of its number.
/// Fleet knows the PR of `t3` by its address, the others by their branch.
/// Each was already read alone, with a PR that awaits a review.
async fn setup() -> T {
    let t = setup_quiet(0);
    t.github(&[1, 2, 3].map(|number| pull(number, "SUCCESS")));
    t.sweep().await;
    t.gh.forget_calls();
    t
}

fn setup_quiet(quiet_pr_ms: u64) -> T {
    let gh = fake_gh();
    let env = setup_with(vec![project()], |deps| {
        deps.gh = Some(gh.binary.to_string_lossy().into_owned());
        deps.quiet_pr_ms = Some(quiet_pr_ms);
    });
    for number in 1..=3 {
        let id = format!("t{number}");
        env.record(&id, "p1");
        env.storage
            .prepare_thread(&id, Some((&format!("feat/{number}"), "main")))
            .expect("branch");
        env.storage
            .set_thread_pr(
                &id,
                Some(&ThreadPr {
                    number: number as i64,
                    url: url(number),
                    state: PrState::Open,
                    waiting: None,
                }),
            )
            .expect("pr");
        env.storage
            .set_thread_state(&id, ThreadState::Sleeping, &Default::default())
            .expect("sleep");
    }
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("open");
    raw.execute("UPDATE threads SET dir = ?", [&env.dir])
        .expect("dir");
    raw.execute(
        "INSERT INTO thread_pr_targets(thread, url) VALUES ('t3', ?)",
        [url(3)],
    )
    .expect("target");
    git(&env.dir, &["init", "-q"]);
    let origin = "https://github.com/acme/app.git";
    git(&env.dir, &["remote", "add", "origin", origin]);
    T { env, gh }
}

impl T {
    /// A new daemon on the same database.
    fn restart(&mut self) {
        let gh = self.gh.binary.to_string_lossy().into_owned();
        self.env.threads = (self.env.restart)(&|deps| {
            deps.gh = Some(gh.clone());
            deps.quiet_pr_ms = Some(0);
        });
    }

    async fn sweep(&self) {
        self.env.threads.pr_sweep().await.expect("sweep");
    }

    fn state(&self, id: &str, state: ThreadState) {
        self.env
            .storage
            .set_thread_state(id, state, &Default::default())
            .expect("state");
    }

    fn github(&self, prs: &[Value]) {
        self.gh.set(&json!({ "prs": prs }));
    }

    fn waiting(&self, id: &str) -> Option<String> {
        self.env.thread(id).pr.and_then(|pr| pr.waiting)
    }

    fn kinds(&self) -> Vec<String> {
        let words = |call: &Value| {
            let argv = call["argv"].as_array().expect("argv");
            format!("{} {}", argv[0], argv[1]).replace('"', "")
        };
        self.gh.calls().iter().map(words).collect()
    }
}

#[test]
fn one_call_tells_that_no_pr_changed() {
    run(async {
        let t = setup().await;
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        // `gh` would otherwise ask the host it is set to use by default.
        let asked = &t.gh.calls()[0]["argv"];
        assert_eq!([&asked[2], &asked[3]], ["--hostname", "github.com"]);
    });
}

#[test]
fn only_the_prs_that_changed_are_read_alone() {
    run(async {
        let t = setup().await;
        let mut running = pull(3, "");
        running["statusCheckRollup"][0]["status"] = json!("IN_PROGRESS");
        t.github(&[pull(1, "SUCCESS"), pull(2, "FAILURE"), running]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list", "pr view"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("awaiting review"));
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
        assert_eq!(t.waiting("t3").as_deref(), Some("checks running"));
    });
}

#[test]
fn a_check_that_ends_well_while_another_runs_is_no_change() {
    run(async {
        let t = setup().await;
        let mut running = pull(1, "");
        running["statusCheckRollup"][0]["status"] = json!("QUEUED");
        running["statusCheckRollup"][0]["completedAt"] = json!("0001-01-01T00:00:00Z");
        t.github(&[running.clone(), pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        t.gh.forget_calls();
        let ended = pull(1, "SUCCESS")["statusCheckRollup"][0].clone();
        let checks = running["statusCheckRollup"].as_array_mut().expect("checks");
        checks.push(ended);
        t.github(&[running, pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("checks running"));
    });
}

/// The check that failed was started again before the turn of the thread.
#[test]
fn an_answer_shared_with_others_wakes_nothing_by_itself() {
    run(async {
        let t = setup().await;
        t.gh.set(&json!({
            "prs": [pull(1, "FAILURE"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "routes": [on_branch(1, "SUCCESS")],
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("awaiting review"));
        assert!(t.env.log().iter().all(|line| !line.contains("woken")));
    });
}

#[test]
fn a_thread_is_read_alone_first() {
    run(async {
        let t = setup_quiet(0);
        t.github(&[1, 2, 3].map(|number| pull(number, "SUCCESS")));
        t.sweep().await;
        assert_eq!(t.kinds(), ["pr list", "pr list", "pr view"]);
    });
}

/// Every thread was read by a daemon that then stopped.
async fn setup_restarted() -> T {
    let mut t = setup().await;
    t.restart();
    t
}

#[test]
fn the_first_sweep_after_a_start_asks_for_every_pr_at_once() {
    run(async {
        let t = setup_restarted().await;
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "api graphql"]);
    });
}

/// The stored read is all the new daemon knows of these PRs.
#[test]
fn what_changed_while_fleet_was_down_is_read_alone() {
    run(async {
        for (field, value) in [
            ("headRefOid", json!(format!("{:040x}", 99))),
            ("reviewDecision", json!("APPROVED")),
            ("state", json!("CLOSED")),
            ("isDraft", json!(true)),
            (
                "statusCheckRollup",
                json!([{"name": "test", "status": "IN_PROGRESS", "conclusion": ""}]),
            ),
        ] {
            let t = setup_restarted().await;
            let mut changed = pull(2, "SUCCESS");
            changed[field] = value;
            t.github(&[pull(1, "SUCCESS"), changed, pull(3, "SUCCESS")]);
            t.sweep().await;
            assert_eq!(t.kinds(), ["api graphql", "pr list"], "{field}");
            assert_eq!(t.gh.calls()[1]["argv"][3], "feat/2", "{field}");
        }
    });
}

#[test]
fn a_pr_merged_while_fleet_was_down_ends_its_thread() {
    run(async {
        let t = setup_restarted().await;
        let mut merged = pull(2, "SUCCESS");
        merged["state"] = json!("MERGED");
        t.github(&[pull(1, "SUCCESS"), merged, pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.env.thread("t2").state, ThreadState::Resolved);
        for id in ["t1", "t3"] {
            assert_eq!(t.env.thread(id).state, ThreadState::Sleeping);
        }
    });
}

#[test]
fn a_check_that_failed_while_fleet_was_down_wakes_its_thread() {
    run(async {
        let t = setup_restarted().await;
        t.github(&[pull(1, "SUCCESS"), pull(2, "FAILURE"), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
        let woken = |id: &str| {
            let told = format!("{id} woken");
            t.env.log().iter().any(|line| line.contains(&told))
        };
        assert!(woken("t2") && !woken("t1") && !woken("t3"));
    });
}

#[test]
fn a_review_that_came_while_fleet_was_down_wakes_its_thread() {
    run(async {
        let t = setup_restarted().await;
        t.github(&[pull(1, "SUCCESS"), reviewed(2), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list", "api graphql"]);
        assert!(t.env.log().iter().any(|line| line.contains("t2 woken")));
    });
}

/// The shared answer lacks what the wake needs, and `t1` goes before the others.
#[test]
fn a_wake_left_by_the_last_daemon_is_read_alone_first() {
    run(async {
        let t = setup_restarted().await;
        let wake = fleet::storage::db::NewWake {
            head: None,
            key: "t1:left".into(),
            rule: fleet::storage::db::WakeRuleName::Resumed,
            event: "left".into(),
            cause: None,
            question_id: None,
            session_id: None,
        };
        t.env.storage.record_wakes("t1", &[wake]).expect("a wake");
        t.sweep().await;
        assert_eq!(t.kinds(), ["pr list", "api graphql"]);
    });
}

/// A check that fails under the same wait as one stopped by hand opens an incident.
#[test]
fn a_failure_behind_the_same_wait_is_read_alone_after_a_start() {
    run(async {
        let mut t = setup().await;
        let cancelled = [1, 2, 3].map(|number| pull(number, "CANCELLED"));
        t.github(&cancelled);
        t.sweep().await;
        t.sweep().await;
        t.env.session("s2", "t2", "worker");
        let working = fleet::storage::db::ThreadFields {
            session_id: Some("s2".into()),
            error: None,
        };
        t.env
            .storage
            .set_thread_state("t2", ThreadState::Working, &working)
            .expect("working");
        t.restart();
        t.gh.forget_calls();
        t.github(&[
            pull(1, "CANCELLED"),
            pull(2, "FAILURE"),
            pull(3, "CANCELLED"),
        ]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
    });
}

/// Without the state of the draft, which an awake thread does not ask for, its
/// last wait still holds.
#[test]
fn a_draft_of_an_awake_thread_is_shared_after_a_start() {
    run(async {
        let mut t = setup().await;
        let draft = [1, 2, 3].map(|number| {
            let mut draft = pull(number, "SUCCESS");
            draft["isDraft"] = json!(true);
            draft["statusCheckRollup"] = json!([]);
            draft
        });
        t.github(&draft);
        t.sweep().await;
        assert_eq!(t.waiting("t2").as_deref(), Some("draft"));
        t.env.session("s2", "t2", "worker");
        let working = fleet::storage::db::ThreadFields {
            session_id: Some("s2".into()),
            error: None,
        };
        t.env
            .storage
            .set_thread_state("t2", ThreadState::Working, &working)
            .expect("working");
        t.restart();
        t.gh.forget_calls();
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        assert_eq!(t.waiting("t2").as_deref(), Some("draft"));
    });
}

#[test]
fn a_bad_pr_leaves_the_others_shared_after_a_start() {
    run(async {
        let t = setup_restarted().await;
        t.github(&[pull(1, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
    });
}

/// The connection drops while GitHub answers: this is no outage, so each PR is
/// read alone, once.
#[test]
fn a_call_cut_after_a_start_is_replaced_by_the_reads_it_stood_for() {
    run(async {
        for said in [
            "Post \"https://api.github.com/graphql\": unexpected EOF",
            "Post \"https://api.github.com/graphql\": read tcp: connection reset by peer",
        ] {
            let t = setup_restarted().await;
            let prs = [pull(1, "FAILURE"), pull(2, "SUCCESS"), pull(3, "SUCCESS")];
            t.gh.set(&json!({ "prs": prs, "graphql": { "stderr": said } }));
            t.sweep().await;
            assert_eq!(t.kinds(), ["api graphql", "pr list", "pr list", "pr view"]);
            assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
        }
    });
}

#[test]
fn an_offline_start_costs_one_call_and_the_next_sweep_catches_up() {
    run(async {
        let t = setup_restarted().await;
        t.gh.set(&json!({ "prs": [], "graphql": { "stderr": OFFLINE } }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        t.github(&[pull(1, "FAILURE"), pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds()[1..], ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
    });
}

#[test]
fn a_rate_limited_start_asks_once() {
    run(async {
        let t = setup_restarted().await;
        t.gh.set(&json!({ "prs": [], "graphql": { "stderr": "API rate limit exceeded" } }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("awaiting review"));
    });
}

#[test]
fn a_pr_github_does_not_find_is_the_only_one_read_alone() {
    run(async {
        let t = setup().await;
        t.github(&[pull(1, "SUCCESS"), pull(2, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr view"]);
    });
}

#[test]
fn a_check_without_a_result_is_read_alone() {
    run(async {
        let t = setup().await;
        let mut unsettled = pull(1, "");
        unsettled["statusCheckRollup"][0]["conclusion"] = Value::Null;
        t.gh.set(&json!({
            "prs": [unsettled, pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "routes": [on_branch(1, "FAILURE")],
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
    });
}

/// `gh` chooses the repository of a followed branch from the checkout.
#[test]
fn a_checkout_on_another_repository_is_read_alone() {
    run(async {
        for (remotes, expected) in [
            (
                vec![("origin", "git@github.com:Acme/App.git")],
                vec!["api graphql"],
            ),
            // `gh` finds no PR from a checkout without a remote.
            (vec![], vec!["pr list", "pr list"]),
            (
                vec![("origin", "https://github.com/acme/moved.git")],
                vec!["pr list", "pr list"],
            ),
            (
                vec![
                    ("origin", "https://github.com/acme/app.git"),
                    ("upstream", "https://github.com/other/app.git"),
                ],
                vec!["pr list", "pr list"],
            ),
            // Without `ssh`, `gh` drops this address: it then finds no repository,
            // or reads the other remote.
            (
                vec![("origin", "ssh://git@ssh.github.com:443/acme/app.git")],
                vec!["pr list", "pr list"],
            ),
            (
                vec![
                    ("origin", "ssh://git@ssh.github.com:443/acme/app.git"),
                    ("fork", "https://github.com/other/app.git"),
                ],
                vec!["pr list", "pr list"],
            ),
            // Whatever the names, there is one repository to read.
            (
                vec![
                    ("upstream", "https://github.com/acme/app.git"),
                    ("ssh", "git@github.com:Acme/App.git"),
                ],
                vec!["api graphql"],
            ),
            // The logins of `gh` decide between two hosts.
            (
                vec![
                    ("origin", "https://github.com/acme/app.git"),
                    ("mirror", "https://github.example.com/acme/app.git"),
                ],
                vec!["pr list", "pr list"],
            ),
        ] {
            let t = setup().await;
            git(&t.env.dir, &["remote", "remove", "origin"]);
            for (name, url) in &remotes {
                git(&t.env.dir, &["remote", "add", name, url]);
            }
            t.gh.set(&json!({
                "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
                "routes": [on_branch(1, "SUCCESS"), on_branch(2, "SUCCESS")],
            }));
            t.sweep().await;
            // `t3` is known by its address: its checkout does not matter.
            let kinds: Vec<_> = t
                .kinds()
                .into_iter()
                .filter(|kind| kind != "pr view")
                .collect();
            assert_eq!(kinds, expected, "{remotes:?}");
        }
    });
}

/// Each worktree can have its own `origin`, and Git rewrites addresses.
#[test]
fn the_repository_of_a_worktree_is_the_one_gh_would_read() {
    run(async {
        let rewrites = |base: &str| format!("url.{base}.insteadOf");
        let filter = |remote: &str| format!("remote.{remote}.partialCloneFilter");
        for (settings, expected) in [
            (vec![], vec!["api graphql"]),
            (
                vec![(rewrites("git@github.com:"), "https://github.com/")],
                vec!["api graphql"],
            ),
            (
                vec![(
                    rewrites("https://github.com/fork/"),
                    "https://github.com/acme/",
                )],
                vec!["pr list", "pr list"],
            ),
            (
                vec![
                    (
                        rewrites("https://github.com/fork/"),
                        "https://github.com/acme/",
                    ),
                    (
                        rewrites("https://github.com/acme/"),
                        "https://github.com/acme/",
                    ),
                ],
                vec!["pr list", "pr list"],
            ),
            (
                vec![("remote.origin.gh-resolved".to_string(), "base")],
                vec!["pr list", "pr list"],
            ),
            // Git prints the filter of a partial clone after the address.
            (vec![(filter("origin"), "blob:none")], vec!["api graphql"]),
            (
                vec![
                    (
                        "remote.upstream.url".to_string(),
                        "https://github.com/acme/main.git",
                    ),
                    (filter("upstream"), "blob:none"),
                ],
                vec!["pr list", "pr list"],
            ),
            (
                vec![(
                    "remote.upstream.pushurl".to_string(),
                    "https://github.com/acme/main.git",
                )],
                vec!["pr list", "pr list"],
            ),
            (
                vec![(
                    "remote.origin.url".to_string(),
                    "https://github.com/acme/moved.git",
                )],
                // Two addresses for one remote: only `gh` can tell.
                vec!["pr list", "pr list"],
            ),
        ] {
            let t = setup().await;
            let repo = format!("{}/repo", t.env.dir);
            let worktree = format!("{}/worktree", t.env.dir);
            std::fs::create_dir(&repo).expect("repo");
            let origin = "https://github.com/acme/app.git";
            git(&repo, &["init", "-q"]);
            git(&repo, &["remote", "add", "origin", origin]);
            git(&repo, &["config", "extensions.worktreeConfig", "true"]);
            let author = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let commit = ["commit", "-q", "--allow-empty", "-m", "first"];
            git(&repo, &[&author[..], &commit[..]].concat());
            git(&repo, &["worktree", "add", "-q", &worktree]);
            for (key, value) in &settings {
                git(&worktree, &["config", "--worktree", key, value]);
            }
            rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir))
                .expect("open")
                .execute("UPDATE threads SET repo = ?, dir = ?", [&repo, &worktree])
                .expect("place");
            t.gh.set(&json!({
                "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
                "routes": [on_branch(1, "SUCCESS"), on_branch(2, "SUCCESS")],
            }));
            t.sweep().await;
            let kinds: Vec<_> = t
                .kinds()
                .into_iter()
                .filter(|kind| kind != "pr view")
                .collect();
            assert_eq!(kinds, expected, "{settings:?}");
        }
    });
}

#[test]
fn an_offline_sweep_costs_one_call_and_the_next_one_catches_up() {
    run(async {
        let t = setup().await;
        t.gh.set(&json!({ "prs": [], "graphql": { "stderr": OFFLINE } }));
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "api graphql"]);
        let told: Vec<_> = t
            .env
            .log()
            .into_iter()
            .filter(|line| line.contains("cannot read its PR"))
            .collect();
        assert_eq!(
            told,
            ["t1", "t2", "t3"].map(|id| format!("thread {id}: cannot read its PR: {OFFLINE}"))
        );
        t.github(&[pull(1, "FAILURE"), pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.kinds()[2..], ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
    });
}

fn ci_reads(t: &T) -> Vec<(String, String, bool)> {
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).expect("open");
    let mut reads = raw
        .prepare("SELECT thread,read_at,unobserved FROM ci_reads ORDER BY thread")
        .expect("reads");
    reads
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("rows")
        .collect::<rusqlite::Result<_>>()
        .expect("read fences")
}

#[test]
fn a_write_error_rolls_back_the_group_before_reporting_it() {
    run(async {
        for offline in [false, true] {
            let t = setup().await;
            if offline {
                t.gh.set(&json!({ "graphql": { "stderr": OFFLINE } }));
            }
            let raw =
                rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).expect("open");
            raw.execute(
                "INSERT INTO thread_pr_targets(thread,url) SELECT id,pr_url FROM threads WHERE id IN ('t1','t2')",
                [],
            )
            .expect("target every PR");
            let before = ci_reads(&t);
            let log = t.env.log();
            raw.execute_batch(
                "CREATE TRIGGER reject_read BEFORE UPDATE ON ci_reads
                 WHEN NEW.thread = 't2'
                 BEGIN SELECT RAISE(ABORT, 'reject t2'); END;",
            )
            .expect("reject one write");
            let error = t.env.threads.pr_sweep().await.expect_err("storage error");
            assert!(error.message().contains("reject t2"));
            assert_eq!(t.kinds(), ["api graphql"]);
            assert_eq!(ci_reads(&t), before);
            assert_eq!(t.env.log(), log);
            raw.execute_batch("DROP TRIGGER reject_read")
                .expect("repair writes");
            t.sweep().await;
            for ((id, at, unobserved), (old_id, old_at, _)) in ci_reads(&t).into_iter().zip(before)
            {
                assert_eq!(id, old_id);
                assert!(at > old_at);
                assert_eq!(unobserved, offline);
            }
        }
    });
}

#[test]
fn a_partial_query_and_a_failed_fallback_keep_the_other_reads() {
    run(async {
        let t = setup().await;
        let before = ci_reads(&t);
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), pull(3, "SUCCESS")],
            "routes": [{ "argv": ["pr", "list"], "stderr": OFFLINE, "exit": 1 }],
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        for ((id, at, unobserved), (_, old_at, _)) in ci_reads(&t).into_iter().zip(before) {
            assert!(at > old_at);
            assert_eq!(unobserved, id == "t2");
        }
    });
}

#[test]
fn a_thread_ended_during_a_shared_outage_keeps_its_previous_read() {
    run(async {
        let t = setup().await;
        let before = ci_reads(&t);
        t.gh.set(&json!({
            "graphql": { "stderr": OFFLINE, "delayMs": 400 },
            "routes": [on_branch(2, "SUCCESS")],
        }));
        t.sweep_while(async { t.state("t2", ThreadState::Resolved) })
            .await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        for (current, previous) in ci_reads(&t).into_iter().zip(before) {
            if current.0 == "t2" {
                assert_eq!(current, previous);
            } else {
                assert!(current.1 > previous.1);
                assert!(current.2);
            }
        }
    });
}

#[test]
fn the_group_is_read_again_if_checkout_validation_outlasts_the_answer() {
    run(async {
        let t = setup().await;
        let checkout = format!("{}/slow-checkout", t.env.dir);
        std::fs::create_dir(&checkout).expect("checkout");
        git(&checkout, &["init", "-q"]);
        git(
            &checkout,
            &["remote", "add", "origin", "https://github.com/acme/app.git"],
        );
        rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir))
            .expect("open")
            .execute("UPDATE threads SET dir = ? WHERE id = 't2'", [&checkout])
            .expect("set checkout");
        let pipe = format!("{checkout}/slow-config");
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .expect("mkfifo")
                .success()
        );
        let mut merged = pull(1, "SUCCESS");
        merged["state"] = json!("MERGED");
        let mut fresh_answer = on_branch(1, "SUCCESS");
        fresh_answer["stdout"] = json!(json!([merged]).to_string());
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "graphql": { "delayMs": 400 },
            "routes": [fresh_answer],
        }));
        t.sweep_while(async {
            git(
                &checkout,
                &["config", "--local", "--add", "include.path", &pipe],
            );
            let mut release = tokio::process::Command::new("sh");
            release.kill_on_drop(true).args([
                "-ec",
                r#"exec 3>"$1"; sleep 3; rm "$1"; : >"$1"; exec 3>&-"#,
                "release-config",
                &pipe,
            ]);
            let status = tokio::time::timeout(std::time::Duration::from_secs(8), release.status())
                .await
                .expect("post-answer Git opened the config")
                .expect("release config");
            assert!(status.success());
        })
        .await;
        assert_eq!(t.kinds(), ["api graphql", "pr list", "pr list", "pr view"]);
        assert_eq!(t.env.thread("t1").state, ThreadState::Resolved);
    });
}

#[test]
fn an_old_shared_answer_is_read_again_without_overwriting_newer_ci() {
    run(async {
        use fleet::storage::db::CiChecks;

        let t = setup().await;
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "graphql": { "delayMs": 400 },
        }));
        let newer = "9999-01-01T00:00:00.000Z";
        t.sweep_while(async {
            t.env
                .storage
                .observe_ci("t3", "acme/app#3", "new", CiChecks::Running, newer)
                .expect("record the newer read");
        })
        .await;
        assert_eq!(t.kinds(), ["api graphql", "pr view"]);
        assert_eq!(
            ci_reads(&t).pop().expect("t3"),
            ("t3".into(), newer.into(), false)
        );
        let seen = t
            .env
            .storage
            .last_ci_read("t3")
            .expect("read CI")
            .expect("CI");
        assert_eq!(seen.head, "new");
    });
}

#[test]
fn an_individual_read_can_resolve_a_pr_after_the_clock_moves_back() {
    run(async {
        use fleet::storage::db::CiChecks;
        use fleet::time::{iso_string, now_ms};

        let t = setup_quiet(0);
        for id in ["t2", "t3"] {
            t.state(id, ThreadState::Resolved);
        }
        let future = iso_string(now_ms() + 3_600_000);
        t.env
            .storage
            .observe_ci("t1", "acme/app#1", "new", CiChecks::Running, &future)
            .expect("record a CI read before the clock moves back");

        t.gh.set(&json!({ "stderr": OFFLINE, "exit": 1 }));
        t.sweep().await;
        assert_eq!(ci_reads(&t), [("t1".into(), future.clone(), false)]);

        let mut merged = pull(1, "SUCCESS");
        merged["state"] = json!("MERGED");
        t.github(&[merged]);
        t.sweep().await;
        assert_eq!(t.env.thread("t1").state, ThreadState::Resolved);
        assert_eq!(
            t.env.thread("t1").pr.expect("merged PR").state,
            PrState::Merged
        );
        assert_eq!(ci_reads(&t), [("t1".into(), future, false)]);
    });
}

#[test]
fn an_individual_failed_read_leaves_a_resolved_thread_alone() {
    run(async {
        let t = setup().await;
        for id in ["t2", "t3"] {
            t.state(id, ThreadState::Resolved);
        }
        let before = ci_reads(&t);
        let log = t.env.log();
        t.gh.set(&json!({
            "routes": [{ "argv": ["pr", "list"], "stderr": OFFLINE, "exit": 1, "delayMs": 400 }],
        }));
        t.sweep_while(async { t.state("t1", ThreadState::Resolved) })
            .await;
        assert_eq!(t.kinds(), ["pr list"]);
        assert_eq!(ci_reads(&t), before);
        assert_eq!(t.env.log(), log);
    });
}

#[test]
fn an_individual_failed_read_fences_ci_when_the_thread_changes() {
    run(async {
        let t = setup().await;
        for id in ["t2", "t3"] {
            t.state(id, ThreadState::Resolved);
        }
        let before = ci_reads(&t);
        t.gh.set(&json!({
            "routes": [{ "argv": ["pr", "list"], "stderr": OFFLINE, "exit": 1, "delayMs": 400 }],
        }));
        t.sweep_while(async { t.state("t1", ThreadState::Working) })
            .await;
        assert_eq!(t.kinds(), ["pr list"]);
        let after = ci_reads(&t);
        assert_eq!(after[0].0, "t1");
        assert!(after[0].1 > before[0].1);
        assert!(after[0].2);
        assert_eq!(after[1..], before[1..]);
    });
}

#[test]
fn ci_recovery_continues_the_incident_after_a_shared_outage() {
    run(async {
        let t = setup().await;
        t.github(&[pull(1, "FAILURE"), pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        t.gh.forget_calls();
        t.gh.set(&json!({ "graphql": { "stderr": OFFLINE } }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        assert!(ci_reads(&t).iter().all(|(_, _, unobserved)| *unobserved));
        t.github(&[pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        let incident = t.env.storage.ci_incidents("t1").expect("CI");
        assert_eq!(incident.len(), 1);
        assert!(
            incident[0]
                .timeline("9999")
                .contains("CI passed on the original commit")
        );
        assert!(ci_reads(&t).iter().all(|(_, _, unobserved)| !unobserved));
    });
}

#[test]
fn an_answer_dropped_because_the_thread_changed_is_asked_again() {
    run(async {
        let t = setup_quiet(3_600_000);
        for id in ["t2", "t3"] {
            t.state(id, ThreadState::Resolved);
        }
        let mut answer = on_branch(1, "SUCCESS");
        answer["delayMs"] = json!(400);
        t.gh.set(&json!({ "routes": [answer] }));
        let change = async {
            while t.gh.calls().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            t.state("t1", ThreadState::Working);
        };
        tokio::join!(t.sweep(), change);
        assert_eq!(t.waiting("t1"), None);
        t.state("t1", ThreadState::Sleeping);
        t.sweep().await;
        assert_eq!(t.waiting("t1").as_deref(), Some("awaiting review"));
        t.sweep().await;
        assert_eq!(t.kinds(), ["pr list", "pr list"]);
    });
}

/// GitHub can be back by the turn of the next thread.
#[test]
fn an_offline_read_of_one_thread_says_nothing_of_the_others() {
    run(async {
        let t = setup().await;
        // Only `t3` has a PR Fleet knows, so the three are read one by one.
        for id in ["t1", "t2"] {
            t.env.storage.set_thread_pr(id, None).expect("no pr");
        }
        let found = pull(3, "FAILURE").to_string();
        t.gh.set(&json!({ "routes": [
            { "argv": ["pr", "list"], "stderr": OFFLINE, "exit": 1 },
            { "argv": ["pr", "view"], "stdout": found },
        ] }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["pr list", "pr list", "pr view"]);
        assert_eq!(t.waiting("t3").as_deref(), Some("checks failed"));
    });
}

/// `gh pr view` always prints these, even for an author GitHub no longer has.
#[test]
fn a_pr_without_an_expected_field_is_read_alone() {
    run(async {
        for field in ["author", "isDraft"] {
            let t = setup().await;
            let mut partial = pull(2, "SUCCESS");
            partial[field] = Value::Null;
            t.gh.set(&json!({
                "prs": [pull(1, "SUCCESS"), partial, pull(3, "SUCCESS")],
                "routes": [on_branch(2, "FAILURE")],
            }));
            t.sweep().await;
            assert_eq!(t.kinds(), ["api graphql", "pr list"], "{field}");
            assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
        }
    });
}

fn reviewed(number: usize) -> Value {
    let mut pull = pull(number, "SUCCESS");
    pull["reviews"] = json!([{
        "id": format!("r{number}"),
        "author": { "login": "bob" },
        "state": "COMMENTED",
        "submittedAt": "2099-01-01T00:00:00Z",
        "body": "Please rename it.",
    }]);
    pull
}

#[test]
fn a_refused_reviewer_check_does_not_stop_the_other_reads() {
    run(async {
        let t = setup().await;
        t.gh.set(&json!({
            "prs": [reviewed(1), pull(2, "SUCCESS"), pull(3, "FAILURE")],
            "trust": { "stderr": OFFLINE },
        }));
        t.sweep().await;
        let kinds = ["api graphql", "pr list", "api graphql", "pr view"];
        assert_eq!(t.kinds(), kinds);
        assert_eq!(t.waiting("t3").as_deref(), Some("checks failed"));
    });
}

/// Threads are read in the same order as one by one, so the calls GitHub still
/// allows go to the same ones.
#[test]
fn an_older_thread_is_read_before_the_others_are_read_together() {
    run(async {
        let t = setup().await;
        t.env.storage.set_thread_pr("t1", None).expect("no pr");
        let mut merged = pull(1, "SUCCESS");
        merged["state"] = json!("MERGED");
        let mut found = on_branch(1, "SUCCESS");
        found["stdout"] = json!(json!([merged]).to_string());
        t.gh.set(&json!({
            "routes": [found],
            "graphql": { "stderr": "API rate limit exceeded" },
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["pr list", "api graphql"]);
        let seen = t.env.thread("t1").pr.map(|pr| pr.state);
        assert_eq!(seen, Some(PrState::Merged));
    });
}

/// `t3` could be read with `t1`, but its review must not use the last calls
/// GitHub allows before `t2` is read.
#[test]
fn a_thread_to_read_alone_ends_the_group() {
    run(async {
        let t = setup().await;
        t.env.storage.set_thread_pr("t2", None).expect("no pr");
        let mut merged = pull(2, "SUCCESS");
        merged["state"] = json!("MERGED");
        let mut found = on_branch(2, "SUCCESS");
        found["stdout"] = json!(json!([merged]).to_string());
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), reviewed(3)],
            "routes": [on_branch(1, "SUCCESS"), found],
            "trust": { "stderr": "API rate limit exceeded" },
        }));
        t.sweep().await;
        let seen = t.env.thread("t2").pr.map(|pr| pr.state);
        assert_eq!(seen, Some(PrState::Merged), "{:?}", t.kinds());
    });
}

impl T {
    /// How many PRs each shared call asked for.
    fn asked_together(&self) -> Vec<usize> {
        let calls = self.gh.calls();
        let calls = calls.iter().filter(|call| call["argv"][1] == "graphql");
        calls
            .map(|call| call.to_string().matches("pullRequest(number:").count())
            .collect()
    }

    /// How many threads each shared call asked for.
    fn asked_for(&self) -> Vec<usize> {
        let calls = self.gh.calls();
        let calls = calls.iter().filter(|call| call["argv"][1] == "graphql");
        calls
            .map(|call| call.to_string().matches(": repository(owner:").count())
            .collect()
    }

    /// Runs a sweep, and `change` while its first call is still going.
    async fn sweep_while(&self, change: impl std::future::Future<Output = ()>) {
        let change = async {
            while self.gh.calls().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            change.await;
        };
        tokio::join!(self.sweep(), change);
    }
}

/// Without its worktree, `gh` follows the branch in the thread's repository,
/// which can be another one.
#[test]
fn a_worktree_removed_during_the_call_is_read_from_its_repository() {
    run(async {
        let t = setup().await;
        let worktree = format!("{}/worktree", t.env.dir);
        std::fs::create_dir(&worktree).expect("worktree");
        rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir))
            .expect("open")
            .execute(
                "UPDATE threads SET repo = dir, dir = ? WHERE id = 't1'",
                [&worktree],
            )
            .expect("dir");
        let mut merged = pull(1, "SUCCESS");
        merged["state"] = json!("MERGED");
        t.gh.set(&json!({
            "prs": [merged, pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "graphql": { "delayMs": 400 },
            "routes": [on_branch(1, "FAILURE")],
        }));
        t.sweep_while(async { std::fs::remove_dir(&worktree).expect("removed") })
            .await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
    });
}

#[test]
fn a_thread_can_be_paused_while_it_is_read_with_others() {
    run(async {
        let t = setup().await;
        t.env.session("s2", "t2", "worker");
        t.env
            .storage
            .set_thread_state(
                "t2",
                ThreadState::Working,
                &fleet::storage::db::ThreadFields {
                    session_id: Some("s2".into()),
                    error: None,
                },
            )
            .expect("working");
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "graphql": { "delayMs": 400 },
        }));
        let read = |t: &T| -> Vec<String> {
            let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir));
            let raw = raw.expect("open");
            let mut rows = raw
                .prepare("SELECT read_at FROM ci_reads ORDER BY thread")
                .expect("reads");
            let rows = rows.query_map([], |row| row.get(0)).expect("rows");
            rows.map(|row| row.expect("read")).collect()
        };
        let before = read(&t);
        assert_eq!(before.len(), 3);
        t.sweep_while(async {
            t.env.storage.set_paused(true).expect("pause");
            t.env
                .threads
                .interrupted(async { vec!["s2".into()] })
                .wait()
                .await;
        })
        .await;
        assert_eq!(read(&t), before);
        assert_eq!(t.env.thread("t2").state, ThreadState::Sleeping);
        let wakes = t.env.storage.pending_wakes("t2").expect("wakes");
        assert_eq!(wakes.len(), 1);
    });
}

#[test]
fn an_answer_too_large_to_read_makes_the_next_groups_smaller() {
    run(async {
        let t = setup().await;
        let reads = [
            on_branch(1, "SUCCESS"),
            on_branch(2, "SUCCESS"),
            json!({ "argv": ["pr", "view"], "stdout": pull(3, "SUCCESS").to_string() }),
        ];
        let mut routes = reads.to_vec();
        routes.push(json!({ "argv": ["api", "graphql"], "stdout": "x".repeat(2 << 20) }));
        t.gh.set(&json!({ "routes": routes }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list", "pr list", "pr view"]);
        t.sweep().await;
        assert_eq!(t.asked_together(), [3]);
    });
}

#[test]
fn a_group_github_is_too_slow_for_makes_the_next_ones_smaller_for_a_while() {
    run(async {
        let t = setup().await;
        let prs = [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")];
        t.gh.set(&json!({ "prs": prs, "graphql": { "stderr": "gh: HTTP 504" } }));
        t.sweep().await;
        t.github(&prs);
        for _ in 0..10 {
            t.sweep().await;
        }
        // One PR at a time is no group, and the next failure is ten sweeps away.
        assert_eq!(t.asked_together(), [3]);
        t.sweep().await;
        assert_eq!(t.asked_together(), [3, 2]);
    });
}

/// GitHub can refuse a whole query and still print JSON.
#[test]
fn a_group_github_refuses_as_a_whole_makes_the_next_ones_smaller() {
    run(async {
        let t = setup().await;
        let refused = json!({ "data": null, "errors": [{ "message": "Something went wrong" }] });
        t.gh.set(&json!({ "routes": [
            on_branch(1, "SUCCESS"),
            on_branch(2, "SUCCESS"),
            { "argv": ["pr", "view"], "stdout": pull(3, "SUCCESS").to_string() },
            { "argv": ["api", "graphql"], "stdout": refused.to_string(), "exit": 1 },
        ] }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list", "pr list", "pr view"]);
        t.sweep().await;
        assert_eq!(t.asked_together(), [3]);
    });
}

/// A resolution removes the worktree, and a closed PR can be reopened before
/// the turn of its thread comes.
#[test]
fn a_pr_seen_closed_with_others_is_read_alone_before_its_thread_ends() {
    run(async {
        let t = setup().await;
        let mut closed = pull(2, "SUCCESS");
        closed["state"] = json!("CLOSED");
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), closed, pull(3, "SUCCESS")],
            "routes": [on_branch(2, "FAILURE")],
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_ne!(t.env.thread("t2").state, ThreadState::Resolved);
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));

        let mut merged = on_branch(2, "SUCCESS");
        closed["state"] = json!("MERGED");
        merged["stdout"] = json!(json!([closed]).to_string());
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), closed, pull(3, "SUCCESS")],
            "routes": [merged],
        }));
        t.sweep().await;
        assert_eq!(t.env.thread("t2").state, ThreadState::Resolved);
    });
}

/// The first thread takes a while. The answers of the others do not wait for it,
/// so they are not asked again, and what comes later is seen by the next sweep.
#[test]
fn a_slow_read_does_not_make_the_others_be_asked_again() {
    run(async {
        let t = setup().await;
        let mut slow = on_branch(1, "FAILURE");
        slow["delayMs"] = json!(2_500);
        let github = |second: Value| {
            t.gh.set(&json!({
                "prs": [pull(1, "FAILURE"), second, pull(3, "SUCCESS")],
                "routes": [slow.clone()],
            }));
        };
        github(pull(2, "SUCCESS"));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        github(pull(2, "FAILURE"));
        t.sweep().await;
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
    });
}

#[test]
fn threads_that_just_woke_are_read_together_again() {
    run(async {
        let t = setup().await;
        t.github(&[1, 2, 3].map(reviewed));
        t.sweep().await;
        t.sweep().await;
        t.gh.forget_calls();
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
    });
}

/// The draft had no check, so it was not failing or waiting for one.
#[test]
fn the_first_check_of_a_draft_that_passes_wakes_its_thread() {
    run(async {
        let t = setup().await;
        let draft = |checks: Value| {
            let mut draft = pull(2, "SUCCESS");
            draft["isDraft"] = json!(true);
            draft["statusCheckRollup"] = checks;
            t.github(&[pull(1, "SUCCESS"), draft, pull(3, "SUCCESS")]);
        };
        let woken = || t.env.log().iter().any(|line| line.contains("t2 woken"));
        draft(json!([]));
        t.sweep().await;
        assert!(!woken());
        draft(pull(2, "SUCCESS")["statusCheckRollup"].clone());
        t.sweep().await;
        assert!(woken(), "{:?}", t.env.log());
    });
}

/// `t2` becomes due while `t1` and `t3` are read together.
#[test]
fn a_thread_is_read_with_others_once_in_a_sweep() {
    run(async {
        let t = setup_quiet(1_000);
        let prs = [1, 2, 3].map(|number| pull(number, "SUCCESS"));
        t.github(&prs);
        t.state("t1", ThreadState::Blocked);
        t.state("t3", ThreadState::Blocked);
        t.sweep().await;
        t.gh.forget_calls();
        t.gh.set(&json!({ "prs": prs, "graphql": { "delayMs": 1_100 } }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
    });
}

/// `t2` lost its session, and GitHub did not say whether the reviewer counts.
#[test]
fn a_review_waits_for_the_rights_of_its_author_on_a_blocked_thread_too() {
    run(async {
        let t = setup().await;
        t.state("t2", ThreadState::Blocked);
        let prs = [pull(1, "SUCCESS"), reviewed(2), pull(3, "SUCCESS")];
        t.gh.set(&json!({ "prs": prs, "trust": { "stderr": "HTTP 502", "exit": 1 } }));
        t.sweep().await;
        let woken = |t: &T| t.env.log().iter().any(|line| line.contains("t2 woken"));
        assert!(!woken(&t));
        t.github(&prs);
        t.sweep().await;
        assert!(woken(&t), "{:?}", t.env.log());
    });
}

/// The answer describes a repository the checkout has just left.
#[test]
fn a_checkout_moved_to_another_repository_during_the_call_is_read_alone() {
    run(async {
        let t = setup().await;
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "graphql": { "delayMs": 400 },
            "routes": [on_branch(1, "SUCCESS"), on_branch(2, "FAILURE")],
        }));
        let moved = "https://github.com/acme/other.git";
        t.sweep_while(async { git(&t.env.dir, &["remote", "set-url", "origin", moved]) })
            .await;
        assert_eq!(t.kinds(), ["api graphql", "pr list", "pr list"]);
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
    });
}

/// The review of `t2` must not use the last calls GitHub allows before `t1`,
/// that the shared answer does not settle, is read alone.
#[test]
fn a_pr_to_read_again_alone_goes_before_the_answers_after_it() {
    run(async {
        let t = setup().await;
        let mut newer = pull(9, "SUCCESS");
        newer["headRefName"] = json!("feat/1");
        newer["state"] = json!("MERGED");
        let mut found = on_branch(1, "SUCCESS");
        found["stdout"] = json!(json!([pull(1, "SUCCESS"), newer]).to_string());
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), newer, reviewed(2), pull(3, "SUCCESS")],
            "routes": [found],
            "trust": { "stderr": "API rate limit exceeded" },
        }));
        t.sweep().await;
        let kinds = ["api graphql", "pr list", "pr list", "api graphql"];
        assert_eq!(t.kinds(), kinds);
        assert_eq!(t.env.thread("t1").pr.map(|pr| pr.number), Some(9));
    });
}

#[test]
fn github_out_of_reach_does_not_stop_the_reads_of_another_host() {
    run(async {
        let t = setup().await;
        let elsewhere = format!("{}/elsewhere", t.env.dir);
        git(&t.env.dir, &["init", "-q", &elsewhere]);
        let url = "https://github.example.com/acme/app.git";
        git(&elsewhere, &["remote", "add", "origin", url]);
        rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir))
            .expect("open")
            .execute("UPDATE threads SET dir = ? WHERE id = 't2'", [&elsewhere])
            .expect("dir");
        t.gh.set(&json!({
            "prs": [],
            "graphql": { "stderr": OFFLINE },
            "routes": [on_branch(2, "FAILURE")],
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
    });
}

/// A sleeping thread that was read too recently when the sweep began.
#[test]
fn a_thread_due_by_the_time_of_its_turn_is_read() {
    run(async {
        let t = setup_quiet(1_000);
        let mut first = reviewed(1);
        first["statusCheckRollup"][0] = json!({ "name": "test", "status": "IN_PROGRESS" });
        t.github(&[first.clone(), pull(2, "SUCCESS"), pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.waiting("t2").as_deref(), Some("awaiting review"));
        first["reviews"][0]["id"] = json!("later");
        let mut alone = on_branch(1, "SUCCESS");
        alone["stdout"] = json!(json!([first]).to_string());
        alone["delayMs"] = json!(1_100);
        t.gh.set(&json!({
            "prs": [first, pull(2, "FAILURE"), pull(3, "SUCCESS")],
            "routes": [alone],
        }));
        t.sweep().await;
        let seen = t.waiting("t2");
        assert_eq!(seen.as_deref(), Some("checks failed"), "{:?}", t.kinds());
    });
}

#[test]
fn a_newer_pr_on_the_branch_is_followed_the_same_sweep() {
    run(async {
        let t = setup().await;
        let mut newer = pull(9, "FAILURE");
        newer["headRefName"] = json!("feat/1");
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), newer, pull(2, "SUCCESS"), pull(3, "SUCCESS")],
            "routes": [{
                "argv": ["pr", "list", "--head", "feat/1"],
                "stdout": json!([pull(1, "SUCCESS"), newer]).to_string(),
            }],
        }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.env.thread("t1").pr.map(|pr| pr.number), Some(9));
        assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
    });
}

#[test]
fn a_pr_that_left_the_branch_it_was_assigned_on_is_refused() {
    run(async {
        let t = setup().await;
        let mut moved = pull(3, "SUCCESS");
        moved["headRefName"] = json!("other");
        t.gh.set(&json!({
            "prs": [pull(1, "SUCCESS"), pull(2, "SUCCESS"), moved],
            "routes": [{ "argv": ["pr", "view"], "stdout": moved.to_string() }],
        }));
        t.sweep().await;
        // Read alone before it is refused, in case it just moved back.
        assert_eq!(t.kinds(), ["api graphql", "pr view"]);
        let refused = "thread t3: cannot read its PR: assigned PR identity or branch changed";
        assert!(t.env.log().iter().any(|line| line == refused));
    });
}

#[test]
fn a_review_read_with_others_wakes_its_thread_once() {
    run(async {
        let t = setup().await;
        t.github(&[pull(1, "SUCCESS"), reviewed(2), pull(3, "SUCCESS")]);
        t.sweep().await;
        t.sweep().await;
        let woken: Vec<_> = t
            .env
            .log()
            .into_iter()
            .filter(|line| line.contains("woken"))
            .collect();
        assert_eq!(woken, ["thread t2 woken: review-commented"]);
        // The shared call, then the PR alone and the reviewer's rights. The
        // second pass has the wake to follow, so it reads the PR alone again.
        let first = ["api graphql", "pr list", "api graphql"];
        assert_eq!(
            t.kinds(),
            [&first[..], &["api graphql", "pr list"]].concat()
        );
    });
}

/// Three working threads without a PR, each in its checkout on its branch.
async fn setup_without_pr() -> T {
    let t = setup_quiet(0);
    let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).expect("open");
    raw.execute("DELETE FROM thread_pr_targets", [])
        .expect("targets");
    for number in 1..=3 {
        let id = format!("t{number}");
        let dir = t.checkout(number);
        std::fs::create_dir(&dir).expect("checkout");
        git(&dir, &["init", "-q", "-b", &format!("feat/{number}")]);
        let origin = "https://github.com/acme/app.git";
        git(&dir, &["remote", "add", "origin", origin]);
        raw.execute(
            "UPDATE threads SET dir = ?1, repo = ?1 WHERE id = ?2",
            [&dir, &id],
        )
        .expect("dir");
        t.env.storage.set_thread_pr(&id, None).expect("no pr");
        t.state(&id, ThreadState::Working);
    }
    t.github(&[]);
    t
}

impl T {
    fn checkout(&self, number: usize) -> String {
        format!("{}/w{number}", self.env.dir)
    }

    fn pr(&self, id: &str) -> Option<i64> {
        self.env.thread(id).pr.map(|pr| pr.number)
    }

    /// The branches read alone, in order.
    fn alone(&self) -> Vec<String> {
        let calls = self.gh.calls();
        let alone = calls.iter().filter(|call| call["argv"][1] == "list");
        alone
            .map(|call| call["argv"][3].as_str().expect("a branch").to_string())
            .collect()
    }
}

#[test]
fn one_call_tells_that_no_branch_has_a_pr_yet() {
    run(async {
        let t = setup_without_pr().await;
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "api graphql"]);
        assert!(["t1", "t2", "t3"].iter().all(|id| t.pr(id).is_none()));
    });
}

#[test]
fn a_pr_that_appears_is_followed_the_same_sweep() {
    run(async {
        let t = setup_without_pr().await;
        t.sweep().await;
        t.gh.forget_calls();
        t.github(&[pull(2, "FAILURE")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.alone(), ["feat/2"]);
        assert_eq!(t.pr("t2"), Some(2));
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
    });
}

/// It would be counted out if only open PRs were asked for.
#[test]
fn a_branch_merged_before_it_was_seen_is_read_alone() {
    run(async {
        let t = setup_without_pr().await;
        let mut merged = pull(2, "SUCCESS");
        merged["state"] = json!("MERGED");
        t.github(&[merged]);
        t.sweep().await;
        assert_eq!(t.alone(), ["feat/2"]);
        assert_eq!(t.pr("t2"), Some(2));
    });
}

#[test]
fn a_pr_of_a_fork_is_left_to_the_read_alone() {
    run(async {
        let t = setup_without_pr().await;
        let mut fork = pull(2, "SUCCESS");
        fork["isCrossRepository"] = json!(true);
        t.github(&[fork]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.pr("t2"), None);
    });
}

#[test]
fn a_checkout_on_another_branch_is_read_alone() {
    run(async {
        let t = setup_without_pr().await;
        git(
            &t.checkout(2),
            &["symbolic-ref", "HEAD", "refs/heads/feat/9"],
        );
        t.github(&[pull(9, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.asked_for(), [2]);
        assert_eq!(t.pr("t2"), Some(9));
        assert_eq!(t.env.thread("t2").branch.as_deref(), Some("feat/9"));
    });
}

#[test]
fn a_branch_renamed_during_the_call_is_followed_the_same_sweep() {
    run(async {
        let t = setup_without_pr().await;
        t.gh.set(&json!({ "prs": [pull(9, "SUCCESS")], "graphql": { "delayMs": 400 } }));
        let renamed = ["symbolic-ref", "HEAD", "refs/heads/feat/9"];
        t.sweep_while(async { git(&t.checkout(2), &renamed) }).await;
        assert_eq!(t.asked_for(), [3]);
        assert_eq!(t.pr("t2"), Some(9));
    });
}

/// The repository the checkout has just left still has no PR of the branch.
#[test]
fn a_branch_moved_to_another_repository_during_the_call_is_read_alone() {
    run(async {
        let t = setup_without_pr().await;
        t.gh.set(&json!({
            "prs": [],
            "graphql": { "delayMs": 400 },
            "routes": [on_branch(2, "FAILURE")],
        }));
        let moved = "https://github.com/acme/other.git";
        let checkout = t.checkout(2);
        t.sweep_while(async { git(&checkout, &["remote", "set-url", "origin", moved]) })
            .await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.asked_for(), [3]);
        assert_eq!(t.alone(), ["feat/2"]);
        assert_eq!(t.pr("t2"), Some(2));
        assert_eq!(t.waiting("t2").as_deref(), Some("checks failed"));
    });
}

/// `gh` alone knows which of two repositories it would ask.
#[test]
fn a_branch_with_two_repositories_is_read_alone() {
    run(async {
        let t = setup_without_pr().await;
        let other = "https://github.com/other/app.git";
        git(&t.checkout(2), &["remote", "add", "upstream", other]);
        t.github(&[pull(2, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.asked_for(), [2]);
        assert_eq!(t.alone(), ["feat/2"]);
        assert_eq!(t.pr("t2"), Some(2));
    });
}

#[test]
fn a_repository_github_refuses_is_the_only_one_read_alone() {
    run(async {
        let t = setup_without_pr().await;
        let moved = "https://github.com/acme/secret.git";
        git(&t.checkout(2), &["remote", "set-url", "origin", moved]);
        t.gh.set(&json!({ "prs": [], "gone": "secret" }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.alone(), ["feat/2"]);
    });
}

#[test]
fn branches_are_read_alone_when_their_group_fails() {
    run(async {
        let t = setup_without_pr().await;
        t.gh.set(&json!({ "prs": [pull(3, "SUCCESS")], "graphql": { "stderr": "gh: HTTP 504" } }));
        t.sweep().await;
        assert_eq!(t.kinds()[0], "api graphql");
        assert_eq!(t.alone(), ["feat/1", "feat/2", "feat/3"]);
        assert_eq!(t.pr("t3"), Some(3));
    });
}

#[test]
fn a_rate_limit_met_for_branches_stops_every_read() {
    run(async {
        let t = setup_without_pr().await;
        t.gh.set(&json!({ "prs": [pull(3, "SUCCESS")], "graphql": { "stderr": "API rate limit exceeded" } }));
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
    });
}

#[test]
fn branches_asked_offline_cost_one_call_and_are_asked_again() {
    run(async {
        let t = setup_without_pr().await;
        t.gh.set(&json!({ "prs": [], "graphql": { "stderr": OFFLINE } }));
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
        t.github(&[pull(1, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.pr("t1"), Some(1));
    });
}

#[test]
fn a_known_pr_and_a_branch_without_one_share_a_call() {
    run(async {
        let t = setup_without_pr().await;
        t.github(&[pull(1, "SUCCESS")]);
        t.sweep().await;
        t.gh.forget_calls();
        t.github(&[pull(1, "FAILURE")]);
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql", "pr list"]);
        assert_eq!(t.asked_for(), [3]);
        assert_eq!(t.waiting("t1").as_deref(), Some("checks failed"));
    });
}

#[test]
fn a_merged_pr_does_not_end_a_thread_whose_wake_waits_for_a_slot() {
    run(async {
        let t = setup().await;
        let gate = t.env.take_slots();
        let wake = NewWake {
            head: None,
            key: "t2:resumed".into(),
            rule: WakeRuleName::Resumed,
            event: "go on".into(),
            cause: None,
            question_id: None,
            session_id: None,
        };
        t.env.storage.record_wakes("t2", &[wake]).expect("record");
        t.env.threads.sweep().await.expect("sweep");
        let mut merged = pull(2, "SUCCESS");
        merged["state"] = json!("MERGED");
        t.github(&[pull(1, "SUCCESS"), merged, pull(3, "SUCCESS")]);
        t.sweep().await;
        assert_eq!(t.env.thread("t2").state, ThreadState::Sleeping);
        t.env.free_slots(gate).await;
        t.env.threads.sweep().await.expect("sweep");
        assert_eq!(t.env.thread("t2").state, ThreadState::Working);
        t.sweep().await;
        assert_eq!(t.env.thread("t2").state, ThreadState::Resolved);
    });
}

#[test]
fn a_server_that_is_out_holds_the_reads_for_the_time_it_gave() {
    run(async {
        let t = setup_restarted().await;
        let out = "HTTP/2.0 503 Service Unavailable\r\nRetry-After: 120\r\n\r\n{}";
        let limit =
            json!({"argv": ["api", "graphql"], "stdout": out, "stderr": "gh: HTTP 503", "exit": 1});
        t.gh.set(&json!({ "prs": [], "routes": [limit] }));
        t.sweep().await;
        t.sweep().await;
        assert_eq!(t.kinds(), ["api graphql"]);
    });
}
