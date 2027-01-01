mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/scripted.rs"]
mod scripted;
#[path = "common/threads.rs"]
mod support;

use common::gh::{FakeGh, fake_gh};
use common::support::{Setup, run};
use common::{FleetFixture, files, project_file_default, temp_dir, write_fleet};
use fleet::board::model::Snapshot;
use fleet::board::render::render_board;
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::Done;
use fleet::daemon::threads::{GhCheck, GhPr, ready_head, thread_pr, waiting_of};
use fleet::storage::db::{
    NewQuestion, NewThread, NewWake, PaneFields, PrState, QuestionAnswer, QuestionFrom,
    QuestionOption, SessionOutcome, ThreadFields, ThreadPr, ThreadState, WakeRuleName,
};
use fleet::time::skew_clock;
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use scripted::{DONE, IDLE, Scripted, WORKING, scripted};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use support::{Env, git, project_with};

const BRANCH: &str = "fleet/t1-login";

fn pr(extra: &[(&str, Value)]) -> Value {
    let mut value = json!({
        "number": 7,
        "url": "https://example.test/pull/7",
        "state": "OPEN",
        "headRefName": BRANCH,
        "headRefOid": "0".repeat(40),
        "isCrossRepository": false,
        "reviewDecision": null,
        "statusCheckRollup": null,
    });
    for (key, entry) in extra {
        value[*key] = entry.clone();
    }
    value
}

fn gpr(change: impl FnOnce(&mut GhPr)) -> GhPr {
    let mut pr = GhPr {
        number: 7,
        url: "https://example.test/pull/7".into(),
        state: PrState::Open,
        head_ref_oid: "0".repeat(40),
        is_cross_repository: false,
        review_decision: None,
        is_draft: None,
        status_check_rollup: None,
        author: None,
        reviews: None,
    };
    change(&mut pr);
    pr
}

fn check(status: Option<&str>, state: Option<&str>, conclusion: Option<&str>) -> GhCheck {
    GhCheck {
        completed_at: None,
        status: status.map(str::to_string),
        state: state.map(str::to_string),
        conclusion: conclusion.map(str::to_string),
        name: None,
        context: None,
    }
}

fn rollup(checks: Vec<GhCheck>) -> impl FnOnce(&mut GhPr) {
    move |pr| pr.status_check_rollup = Some(checks)
}

struct T {
    env: Env,
    panes: Rc<Scripted>,
    gh: FakeGh,
    dir: String,
    head: String,
}

#[derive(Default)]
struct Options {
    no_gh: bool,
    sleep_after_ms: Option<u64>,
    pr_sweep_ms: Option<u64>,
    quiet_pr_ms: Option<u64>,
}

fn setup() -> T {
    setup_with(Options::default())
}

fn setup_with(options: Options) -> T {
    let dir = fs::canonicalize(support::keep_dir())
        .expect("realpath")
        .display()
        .to_string();
    assert!(
        Command::new(common::git_path())
            .args(["init", "--quiet", "-b", BRANCH, &dir])
            .status()
            .expect("git init")
            .success()
    );
    fs::write(format!("{dir}/one"), "one").expect("write");
    git(&dir, &["add", "one"]);
    git(&dir, &["commit", "--quiet", "-m", "one"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let gh = fake_gh();
    let (env, panes) = scripted(
        vec![project_with(|spec| spec.dir = "/w/p1".into())],
        true,
        |deps| {
            if !options.no_gh {
                deps.gh = Some(gh.binary.to_string_lossy().into_owned());
            }
            deps.sleep_after_ms = Some(options.sleep_after_ms.unwrap_or(0));
            deps.pr_sweep_ms = options.pr_sweep_ms;
            if options.quiet_pr_ms.is_some() {
                deps.quiet_pr_ms = options.quiet_pr_ms;
            }
        },
    );
    T {
        env,
        panes,
        gh,
        dir,
        head,
    }
}

impl T {
    fn thread(&self, id: &str, branch: Option<&str>, session: bool) {
        self.thread_as(id, branch, session, "codex");
    }

    fn thread_as(&self, id: &str, branch: Option<&str>, session: bool, harness: &str) {
        self.env
            .storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: "login".into(),
                repo: None,
                dir: self.dir.clone(),
                task: "do it".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record");
        self.env
            .storage
            .prepare_thread(id, branch.map(|branch| (branch, "origin/main")))
            .expect("prepare");
        if !session {
            self.set_state(id, ThreadState::Working, None);
            return;
        }
        let session = format!("s-{id}");
        self.env
            .storage
            .begin_session(
                &session,
                self.env.run_id,
                harness,
                Some(&PaneFields {
                    agent_name: id.into(),
                    cwd: self.dir.clone(),
                    thread: Some(id.into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        self.set_state(id, ThreadState::Working, Some(&session));
    }

    fn t1(&self) {
        self.thread("t1", Some(BRANCH), true);
    }

    fn set_state(&self, id: &str, state: ThreadState, session: Option<&str>) {
        self.env
            .storage
            .set_thread_state(
                id,
                state,
                &ThreadFields {
                    session_id: session.map(str::to_string),
                    error: None,
                },
            )
            .expect("state");
    }

    async fn sweep(&self) {
        self.env.threads.sweep().await.expect("sweep");
    }

    async fn pr_sweep(&self) {
        self.env.threads.pr_sweep().await.expect("pr sweep");
    }

    async fn cycle(&self) {
        self.sweep().await;
        self.pr_sweep().await;
    }

    fn state(&self) -> ThreadState {
        self.env.thread("t1").state
    }

    fn log(&self) -> Vec<String> {
        self.env.log()
    }

    /// Steers `t1` as its owner and lets Fleet type it.
    async fn steer(&self) {
        fleet::daemon::routing::steer(
            &self.env.storage,
            &fleet::peer::caller::Caller::Owner,
            Some(&json!({"id": "t1", "request": "Look again."})),
        )
        .expect("steer");
        let before = self.panes.prompt_count();
        self.env.threads.steered("t1");
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        assert_eq!(self.panes.prompt_count(), before + 1, "{:?}", self.log());
    }

    fn at_head(&self) {
        self.gh
            .set(&json!({ "prs": [pr(&[("headRefOid", json!(self.head))])] }));
    }

    fn pr_of(&self) -> Option<ThreadPr> {
        self.env.thread("t1").pr
    }

    fn ask(&self, answered: bool) -> fleet::storage::db::QuestionRecord {
        let (question, _) = self
            .env
            .storage
            .record_question(&NewQuestion {
                id: "q1".into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "t1".into(),
                digest: "d1".into(),
                session_id: Some("s-t1".into()),
                text: "Ship?".into(),
                options: vec![QuestionOption {
                    key: "a".into(),
                    label: "Yes".into(),
                }],
                created_at: fleet::time::iso_string(fleet::time::now_ms()),
            })
            .expect("question");
        if answered {
            self.answer();
            return self.env.storage.question("q1").expect("read").expect("q");
        }
        question
    }

    fn answer(&self) {
        self.env
            .storage
            .answer_question(
                "q1",
                &QuestionAnswer {
                    key: Some("a".into()),
                    text: None,
                    at: fleet::time::iso_string(fleet::time::now_ms()),
                },
            )
            .expect("answer");
    }
}

fn thread_pr_of(extra: &[Value]) -> Result<Option<GhPr>, String> {
    thread_pr(&Value::Array(extra.to_vec()).to_string())
}

// it: keeps the same-repository PR with the highest number
#[test]
fn keeps_the_same_repository_pr_with_the_highest_number() {
    let found = thread_pr_of(&[
        pr(&[("number", json!(3))]),
        pr(&[("number", json!(2))]),
        pr(&[("number", json!(9)), ("isCrossRepository", json!(true))]),
        pr(&[("number", json!(5)), ("state", json!("MERGED"))]),
    ])
    .expect("read")
    .expect("pr");
    assert_eq!((found.number, found.state), (5, PrState::Merged));
    assert_eq!(thread_pr("[]"), Ok(None));
    assert_eq!(
        thread_pr_of(&[pr(&[("isCrossRepository", json!(true))])]),
        Ok(None)
    );
}

// it: refuses an output that is not a PR list
#[test]
fn refuses_an_output_that_is_not_a_pr_list() {
    assert!(thread_pr("not json").is_err());
    let mut draft = pr(&[]);
    draft["state"] = json!("DRAFT");
    let error = thread_pr_of(&[draft]).expect_err("refused");
    assert!(error.starts_with("unexpected gh output: "), "{error}");
}

// it: names what an open PR waits for, running checks first
#[test]
fn names_what_an_open_pr_waits_for_running_checks_first() {
    let approved = |pr: &mut GhPr| pr.review_decision = Some("APPROVED".into());
    let waiting = |pr: GhPr| waiting_of(&pr);
    assert_eq!(
        waiting(gpr(|pr| {
            approved(pr);
            rollup(vec![check(Some("IN_PROGRESS"), None, None)])(pr);
        })),
        Some("checks running".into())
    );
    assert_eq!(
        waiting(gpr(rollup(vec![check(None, Some("PENDING"), None)]))),
        Some("checks running".into())
    );
    assert_eq!(
        waiting(gpr(rollup(vec![check(None, Some("EXPECTED"), None)]))),
        Some("checks running".into())
    );
    assert_eq!(
        waiting(gpr(|pr| {
            approved(pr);
            rollup(vec![
                check(Some("COMPLETED"), None, None),
                check(None, Some("SUCCESS"), None),
            ])(pr);
        })),
        Some("approved, waiting for a merge".into())
    );
    assert_eq!(
        waiting(gpr(
            |pr| pr.review_decision = Some("CHANGES_REQUESTED".into())
        )),
        Some("changes requested".into())
    );
    assert_eq!(
        waiting(gpr(|pr| pr.review_decision = Some("REVIEW_REQUIRED".into()))),
        Some("awaiting review".into())
    );
    assert_eq!(waiting(gpr(|_| {})), Some("awaiting review".into()));
    assert_eq!(waiting(gpr(|pr| pr.state = PrState::Merged)), None);
    let draft = |pr: &mut GhPr| {
        pr.is_draft = Some(true);
        pr.review_decision = Some("APPROVED".into());
    };
    assert_eq!(waiting(gpr(draft)), Some("draft".into()));
    assert_eq!(
        waiting(gpr(|pr| {
            draft(pr);
            rollup(vec![check(None, Some("PENDING"), None)])(pr);
        })),
        Some("checks running".into())
    );
    assert_eq!(
        waiting(gpr(|pr| {
            draft(pr);
            rollup(vec![check(None, Some("FAILURE"), None)])(pr);
        })),
        Some("checks failed".into())
    );
}

// it: takes the head of an open PR known not to be a draft, with its checks done and green and no review decision
#[test]
fn takes_the_head_of_an_open_pr_known_not_to_be_a_draft() {
    let head = "0".repeat(40);
    let not_draft = |pr: &mut GhPr| pr.is_draft = Some(false);
    assert_eq!(ready_head(Some(&gpr(not_draft)), None), Some(head.clone()));
    assert_eq!(
        ready_head(
            Some(&gpr(|pr| {
                not_draft(pr);
                rollup(vec![check(Some("COMPLETED"), None, None)])(pr);
            })),
            Some("old")
        ),
        Some(head)
    );
    assert_eq!(ready_head(Some(&gpr(|_| {})), None), None);
    assert_eq!(
        ready_head(Some(&gpr(|_| {})), Some("old")),
        Some("old".into())
    );
    type Change = Box<dyn Fn(&mut GhPr)>;
    let extras: Vec<Change> = vec![
        Box::new(|pr| pr.is_draft = Some(true)),
        Box::new(|pr| pr.status_check_rollup = Some(vec![check(None, Some("PENDING"), None)])),
        Box::new(|pr| pr.status_check_rollup = Some(vec![check(None, None, Some("FAILURE"))])),
        Box::new(|pr| pr.review_decision = Some("APPROVED".into())),
        Box::new(|pr| pr.review_decision = Some("CHANGES_REQUESTED".into())),
        Box::new(|pr| pr.state = PrState::Closed),
    ];
    for extra in &extras {
        let with_known = gpr(|pr| {
            pr.is_draft = Some(false);
            extra(pr);
        });
        assert_eq!(ready_head(Some(&with_known), Some("old")), None);
        let bare = gpr(|pr| extra(pr));
        assert_eq!(ready_head(Some(&bare), Some("old")), None);
    }
    assert_eq!(ready_head(None, Some("old")), None);
}

// it: reads the PR of a thread's branch in its folder, records it and logs each change
#[test]
fn reads_the_pr_of_a_threads_branch_in_its_folder_records_it_and_logs_each_change() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(60_000),
            ..Options::default()
        });
        t.t1();
        t.gh.set(
            &json!({ "prs": [pr(&[("statusCheckRollup", json!([{ "state": "PENDING" }]))])] }),
        );
        t.pr_sweep().await;
        assert_eq!(
            t.gh.calls(),
            vec![json!({
                "argv": [
                    "pr", "list", "--head", BRANCH, "--state", "all", "--json",
                    "number,url,state,headRefOid,isCrossRepository,reviewDecision,statusCheckRollup",
                    "--limit", "100",
                ],
                "cwd": t.dir,
                "env": { "prompt": "1", "notifier": "1" },
            })]
        );
        assert_eq!(
            t.pr_of(),
            Some(ThreadPr {
                number: 7,
                url: "https://example.test/pull/7".into(),
                state: PrState::Open,
                waiting: Some("checks running".into()),
            })
        );
        let updated_at = t.env.thread("t1").updated_at;
        t.pr_sweep().await;
        assert_eq!(t.env.thread("t1").updated_at, updated_at);
        t.gh.set(
            &json!({ "prs": [pr(&[("number", json!(8)), ("reviewDecision", json!("APPROVED"))])] }),
        );
        t.pr_sweep().await;
        let now = t.pr_of().expect("pr");
        assert_eq!(now.number, 8);
        assert_eq!(
            now.waiting.as_deref(),
            Some("approved, waiting for a merge")
        );
        t.gh.set(&json!({ "prs": [] }));
        t.pr_sweep().await;
        assert_eq!(t.pr_of(), None);
        assert_eq!(
            t.log(),
            vec!["thread t1: PR #7 OPEN", "thread t1: PR #8 OPEN"]
        );
        assert!(t.panes.ended().is_empty());
    });
}

// it: marks a PR ready only from a read that knows it is no draft, and clears it on running checks, a decision or a new draft
#[test]
fn marks_a_pr_ready_only_from_a_read_that_knows_it_is_no_draft() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(60_000),
            ..Options::default()
        });
        t.thread("t1", Some(BRANCH), false);
        let ready = |extra: Vec<(&'static str, Value)>| {
            let t = &t;
            async move {
                t.gh.set(&json!({ "prs": [pr(&extra)] }));
                t.pr_sweep().await;
                t.env.thread("t1").pr_ready
            }
        };
        assert!(t.gh.calls().is_empty());
        assert_eq!(ready(vec![("isDraft", json!(true))]).await, None);
        let first = t.gh.calls()[0]["argv"].clone();
        assert!(first.as_array().expect("argv").contains(&json!(
            "number,url,state,headRefOid,isCrossRepository,reviewDecision,statusCheckRollup,author,reviews,isDraft"
        )));
        assert_eq!(t.pr_of().expect("pr").waiting.as_deref(), Some("draft"));
        assert_eq!(ready(vec![]).await, None);
        assert_eq!(t.pr_of().expect("pr").waiting.as_deref(), Some("draft"));
        assert_eq!(
            ready(vec![("isDraft", json!(false))]).await,
            Some("0".repeat(40))
        );
        assert_eq!(
            t.pr_of().expect("pr").waiting.as_deref(),
            Some("awaiting review")
        );
        assert_eq!(
            ready(vec![
                ("isDraft", json!(false)),
                ("statusCheckRollup", json!([{ "state": "PENDING" }]))
            ])
            .await,
            None
        );
        assert_eq!(
            ready(vec![
                ("isDraft", json!(false)),
                ("headRefOid", json!("1".repeat(40)))
            ])
            .await,
            Some("1".repeat(40))
        );
        assert_eq!(
            ready(vec![
                ("isDraft", json!(false)),
                ("reviewDecision", json!("CHANGES_REQUESTED"))
            ])
            .await,
            None
        );
    });
}

// it: keeps the ready head and the draft label through the reads of an awake thread, which do not know the draft state, and drops the head for another PR
#[test]
fn keeps_the_ready_head_and_the_draft_label_through_the_reads_of_an_awake_thread() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(60_000),
            ..Options::default()
        });
        t.t1();
        let set_pr = |waiting: &str| {
            t.env
                .storage
                .set_thread_pr(
                    "t1",
                    Some(&ThreadPr {
                        number: 7,
                        url: "https://example.test/pull/7".into(),
                        state: PrState::Open,
                        waiting: Some(waiting.into()),
                    }),
                )
                .expect("pr");
        };
        let ready = |head: &str| {
            t.env
                .storage
                .set_thread_ready("t1", Some(head))
                .expect("ready");
        };
        let a = "a".repeat(40);
        set_pr("awaiting review");
        ready(&a);
        t.gh.set(&json!({ "prs": [pr(&[])] }));
        t.pr_sweep().await;
        let argv = t.gh.calls()[0]["argv"].clone();
        assert!(argv.as_array().expect("argv").contains(&json!(
            "number,url,state,headRefOid,isCrossRepository,reviewDecision,statusCheckRollup"
        )));
        assert_eq!(t.env.thread("t1").pr_ready, Some(a.clone()));
        set_pr("draft");
        t.pr_sweep().await;
        assert_eq!(t.pr_of().expect("pr").waiting.as_deref(), Some("draft"));
        ready(&a);
        t.gh.set(&json!({ "prs": [pr(&[("number", json!(8))])] }));
        t.pr_sweep().await;
        assert_eq!(t.env.thread("t1").pr_ready, None);
        assert_eq!(
            t.pr_of().expect("pr").waiting.as_deref(),
            Some("awaiting review")
        );
        ready(&a);
        t.gh.set(
            &json!({ "prs": [pr(&[("statusCheckRollup", json!([{ "state": "PENDING" }]))])] }),
        );
        t.pr_sweep().await;
        assert_eq!(t.env.thread("t1").pr_ready, None);
        assert_eq!(
            t.pr_of().expect("pr").waiting.as_deref(),
            Some("checks running")
        );
    });
}

// it: logs a PR it cannot read once per error and reads it again after
#[test]
fn logs_a_pr_it_cannot_read_once_per_error_and_reads_it_again_after() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(60_000),
            ..Options::default()
        });
        t.t1();
        t.gh.set(&json!({ "prs": [pr(&[])] }));
        t.pr_sweep().await;
        let kept = t.pr_of();
        t.env.log.borrow_mut().clear();
        t.gh.set(&json!({ "stderr": "gh: not logged in", "exit": 1 }));
        t.pr_sweep().await;
        t.pr_sweep().await;
        assert_eq!(t.pr_of(), kept);
        t.gh.set(&json!({ "stdout": "[{}]" }));
        t.pr_sweep().await;
        t.gh.set(&json!({ "prs": [] }));
        t.pr_sweep().await;
        t.gh.set(&json!({ "stderr": "gh: not logged in", "exit": 1 }));
        t.pr_sweep().await;
        let log = t.log();
        assert_eq!(log.len(), 3, "{log:?}");
        assert!(
            regex::Regex::new(r"(?s)^thread t1: cannot read its PR: .*not logged in")
                .expect("pattern")
                .is_match(&log[0])
        );
        assert!(log[1].starts_with("thread t1: cannot read its PR: unexpected gh output: "));
        assert_eq!(log[2], log[0]);
        assert!(t.env.fatal.borrow().is_empty());
    });
}

// it: reads a sleeping thread's PR once per quiet period, and at every sweep while its checks run or a wake waits
#[test]
fn reads_a_sleeping_threads_pr_once_per_quiet_period() {
    run(async {
        let t = setup_with(Options {
            quiet_pr_ms: Some(60_000),
            ..Options::default()
        });
        t.thread("t1", Some(BRANCH), false);
        t.set_state("t1", ThreadState::Sleeping, None);
        t.gh.set(&json!({ "prs": [pr(&[])] }));
        t.pr_sweep().await;
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 1);
        skew_clock(60_000);
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 2);
        let running = ThreadPr {
            waiting: Some("checks running".into()),
            ..t.pr_of().expect("pr")
        };
        t.env
            .storage
            .set_thread_pr("t1", Some(&running))
            .expect("pr");
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 3);
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 3);
        t.env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "t1:asked:a1".into(),
                    rule: WakeRuleName::Asked,
                    event: "ask a1".into(),
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )
            .expect("wake");
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 4);
    });
}

// it: reads a sleeping thread's PR again at the next sweep after a failed read
#[test]
fn reads_a_sleeping_threads_pr_again_at_the_next_sweep_after_a_failed_read() {
    run(async {
        let t = setup_with(Options {
            quiet_pr_ms: Some(60_000),
            ..Options::default()
        });
        t.thread("t1", Some(BRANCH), false);
        t.set_state("t1", ThreadState::Sleeping, None);
        t.gh.set(&json!({ "prs": [pr(&[])] }));
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 1);
        skew_clock(60_000);
        t.gh.set(&json!({ "stderr": "gh: not logged in", "exit": 1 }));
        t.pr_sweep().await;
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 3);
        t.gh.set(&json!({ "prs": [pr(&[])] }));
        t.pr_sweep().await;
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 4);
    });
}

// it: stops the PR reads for 15 minutes on the GitHub rate limit, mid-sweep, and says so once per pause
#[test]
fn stops_the_pr_reads_for_15_minutes_on_the_github_rate_limit() {
    run(async {
        let t = setup();
        t.t1();
        t.thread("t2", Some(BRANCH), true);
        t.gh.set(&json!({
            "stderr": "GraphQL: API rate limit already exceeded for user ID 1.",
            "exit": 1
        }));
        let paused = |t: &T| {
            t.log()
                .iter()
                .filter(|line| {
                    line.starts_with(
                        "gh: GitHub API rate limit reached; background reads pause until ",
                    )
                })
                .count()
        };
        t.pr_sweep().await;
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 1);
        assert_eq!(paused(&t), 1);
        skew_clock(15 * 60_000);
        t.gh.set(&json!({ "prs": [] }));
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 3);
        assert_eq!(paused(&t), 1);
    });
}

// it: reads only working, blocked and sleeping threads with a branch, outside a pause, a stop or a start
#[test]
fn reads_only_working_blocked_and_sleeping_threads_with_a_branch_outside_a_pause_a_stop_or_a_start()
{
    run(async {
        let t = setup();
        t.t1();
        t.thread("t2", None, true);
        t.thread("t3", Some(BRANCH), true);
        t.env
            .storage
            .set_thread_state(
                "t3",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("boom".into()),
                },
            )
            .expect("fail");
        t.thread("t4", Some(BRANCH), true);
        t.set_state("t4", ThreadState::Blocked, None);
        t.gh.set(&json!({ "prs": [] }));
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 2);
        t.env.storage.set_paused(true).expect("pause");
        t.pr_sweep().await;
        t.env.storage.set_paused(false).expect("resume");
        t.env.stopping.set(true);
        t.pr_sweep().await;
        assert_eq!(t.gh.calls().len(), 2);
    });
}

// it: reads nothing and never sleeps without gh, and says so once at begin
#[test]
fn reads_nothing_and_never_sleeps_without_gh_and_says_so_once_at_begin() {
    run(async {
        let t = setup_with(Options {
            no_gh: true,
            ..Options::default()
        });
        t.t1();
        t.cycle().await;
        t.cycle().await;
        t.env.threads.begin();
        t.env.threads.stop().await;
        assert!(t.gh.calls().is_empty());
        assert!(t.panes.ended().is_empty());
        assert_eq!(
            t.log(),
            vec!["threads: no [binaries] gh: thread PRs are not read and threads do not sleep"]
        );
    });
}

// it: reads PRs on its own timer from begin until stop
#[test]
fn reads_prs_on_its_own_timer_from_begin_until_stop() {
    run(async {
        let t = setup_with(Options {
            pr_sweep_ms: Some(20),
            ..Options::default()
        });
        t.t1();
        t.gh.set(&json!({ "prs": [] }));
        t.env.threads.begin();
        wait_for(|| t.gh.calls().len() > 1, 5000).await;
        t.env.threads.stop().await;
        let calls = t.gh.calls().len();
        assert!(calls > 1);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(t.gh.calls().len(), calls);
    });
}

// it: never runs two PR sweeps at once
#[test]
fn never_runs_two_pr_sweeps_at_once() {
    run(async {
        let t = setup_with(Options {
            pr_sweep_ms: Some(10),
            ..Options::default()
        });
        t.t1();
        t.thread("t2", Some(BRANCH), true);
        t.gh.set(&json!({ "prs": [], "delayMs": 300 }));
        t.env.threads.begin();
        wait_for(|| !t.gh.calls().is_empty(), 5000).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(t.gh.calls().len(), 1);
        t.env.threads.stop().await;
        assert_eq!(t.gh.calls().len(), 1);
    });
}

// it: reports a storage error of a PR sweep as fatal
#[test]
fn reports_a_storage_error_of_a_pr_sweep_as_fatal() {
    run(async {
        let t = setup();
        t.t1();
        t.gh.set(&json!({ "prs": [] }));
        t.env.storage.close().expect("close");
        t.env.threads.begin();
        t.env.threads.stop().await;
        let fatal = t.env.fatal.borrow().clone();
        assert_eq!(fatal.len(), 2, "{fatal:?}");
        for error in fatal {
            assert!(error.starts_with("storage: "), "{error}");
        }
    });
}

// it: sleeps an idle working thread whose open PR is at its branch head and closes its session
#[test]
fn sleeps_an_idle_working_thread_whose_open_pr_is_at_its_branch_head_and_closes_its_session() {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        t.cycle().await;
        assert_eq!(t.panes.ended(), vec!["s-t1"]);
        assert_eq!(t.state(), ThreadState::Sleeping);
        let pr = t.pr_of().expect("pr");
        assert_eq!((pr.number, pr.state), (7, PrState::Open));
        assert_eq!(pr.waiting.as_deref(), Some("awaiting review"));
        assert_eq!(
            t.log(),
            vec![
                "thread t1: PR #7 OPEN",
                "thread t1 sleeping: PR #7 awaiting review"
            ]
        );
        t.cycle().await;
        assert_eq!(t.panes.ended(), vec!["s-t1"]);
        assert_eq!(t.gh.calls().len(), 2);
    });
}

#[test]
fn ends_the_pane_of_a_claude_thread_that_falls_asleep() {
    run(async {
        let t = setup();
        t.thread_as("t1", Some(BRANCH), true, "claude");
        t.at_head();
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Sleeping);
        assert_eq!(t.panes.ended(), vec!["s-t1"]);
        assert_eq!(
            t.log(),
            vec![
                "thread t1: PR #7 OPEN",
                "thread t1 sleeping: PR #7 awaiting review"
            ]
        );
    });
}

// it: counts done as idle
#[test]
fn counts_done_as_idle() {
    run(async {
        let t = setup();
        t.t1();
        t.panes.set_status(DONE);
        t.at_head();
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Sleeping);
    });
}

// it: stays awake while its pane works or before its idle time
#[test]
fn stays_awake_while_its_pane_works_or_before_its_idle_time() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(60_000),
            ..Options::default()
        });
        t.t1();
        t.at_head();
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Working);
        let u = setup();
        u.t1();
        u.panes.set_status(WORKING);
        u.at_head();
        u.cycle().await;
        u.panes.fail_status("herdr down");
        u.cycle().await;
        assert_eq!(u.state(), ThreadState::Working);
        assert!(u.panes.ended().is_empty());
        u.panes.set_status(IDLE);
        u.cycle().await;
        assert_eq!(u.state(), ThreadState::Sleeping);
    });
}

// it: stays awake when its PR head is not its branch head, logged once per pair
#[test]
fn stays_awake_when_its_pr_head_is_not_its_branch_head_logged_once_per_pair() {
    run(async {
        let t = setup();
        t.t1();
        t.gh.set(&json!({ "prs": [pr(&[])] }));
        t.cycle().await;
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Working);
        assert_eq!(
            t.log(),
            vec![
                "thread t1: PR #7 OPEN".to_string(),
                format!(
                    "thread t1 stays awake: the PR head 00000000 is not the branch head {}",
                    &t.head[..8]
                ),
            ]
        );
        t.at_head();
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Sleeping);
    });
}

// A push can come after a read shared with other threads.
#[test]
fn reads_its_pr_alone_before_it_sleeps() {
    run(async {
        let t = setup();
        let origin = "https://github.com/acme/app.git";
        git(&t.dir, &["remote", "add", "origin", origin]);
        t.t1();
        t.thread("t2", Some("feat/2"), false);
        let url = |number: i64| format!("https://github.com/acme/app/pull/{number}");
        let found = |number: i64, branch: &str, head: &str| {
            pr(&[
                ("number", json!(number)),
                ("url", json!(url(number))),
                ("headRefName", json!(branch)),
                ("headRefOid", json!(head)),
                ("isDraft", json!(false)),
                ("author", json!({ "login": "owner" })),
                ("reviews", json!([])),
            ])
        };
        for (id, number) in [("t1", 7), ("t2", 2)] {
            let known = ThreadPr {
                number,
                url: url(number),
                state: PrState::Open,
                waiting: None,
            };
            t.env.storage.set_thread_pr(id, Some(&known)).expect("pr");
        }
        let prs = [found(7, BRANCH, &t.head), found(2, "feat/2", &t.head)];
        t.gh.set(&json!({ "prs": prs }));
        t.env.threads.pr_sweep().await.expect("sweep");
        t.gh.forget_calls();
        let pushed = found(7, BRANCH, &"a".repeat(40));
        t.gh.set(&json!({
            "prs": prs,
            "routes": [{
                "argv": ["pr", "list", "--head", BRANCH],
                "stdout": json!([pushed]).to_string(),
            }],
        }));
        t.cycle().await;
        let asked = |call: &Value| [0, 1, 2, 3].map(|index| call["argv"][index].clone());
        let calls: Vec<_> = t.gh.calls().iter().map(asked).collect();
        let list = |branch| ["pr", "list", "--head", branch];
        assert_eq!(calls, [list(BRANCH), list("feat/2")]);
        assert_eq!(t.state(), ThreadState::Working);
    });
}

// it: stays awake when its branch head cannot be read, logged once per error
#[test]
fn stays_awake_when_its_branch_head_cannot_be_read_logged_once_per_error() {
    run(async {
        let t = setup();
        let gone = "fleet/t1-gone";
        t.thread("t1", Some(gone), true);
        let found = pr(&[("headRefName", json!(gone)), ("headRefOid", json!(t.head))]);
        t.gh.set(&json!({ "prs": [found] }));
        t.cycle().await;
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Working);
        let log = t.log();
        assert_eq!(log.len(), 2, "{log:?}");
        assert!(log[1].starts_with("thread t1: cannot read its branch head: "));
    });
}

// it: stays awake with an open question or an undelivered answer
#[test]
fn stays_awake_with_an_open_question_or_an_undelivered_answer() {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        t.ask(false);
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Working);
        t.answer();
        *t.panes.prompt_fn.borrow_mut() = Some(Rc::new(|| {
            Box::pin(async { Err(CallError::other("pane gone")) })
        }));
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Working);
        assert!(t.panes.ended().is_empty());
    });
}

// it: stays awake when its session closes before the sleep, or its pane works again
#[test]
fn stays_awake_when_its_session_closes_before_the_sleep_or_its_pane_works_again() {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        t.sweep().await;
        t.env.end_session("s-t1", SessionOutcome::Error);
        t.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Working);
        let u = setup();
        u.t1();
        u.at_head();
        u.sweep().await;
        u.panes.set_status(WORKING);
        u.pr_sweep().await;
        assert_eq!(u.state(), ThreadState::Working);
        assert!(t.panes.ended().is_empty() && u.panes.ended().is_empty());
    });
}

// it: keeps a thread working when its session cannot close, or when it left working meanwhile
#[test]
fn ends_the_session_of_a_sleeping_thread_at_a_later_sweep_when_it_cannot_close_or_keeps_a_thread_that_left_working()
 {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        *t.panes.end_error.borrow_mut() = Some(CallError::other("herdr down"));
        t.cycle().await;
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Sleeping);
        assert_eq!(
            t.log(),
            vec![
                "thread t1: PR #7 OPEN",
                "thread t1 sleeping: PR #7 awaiting review",
                "thread t1: cannot close its session: herdr down; the sweep tries again"
            ]
        );
        *t.panes.end_error.borrow_mut() = None;
        t.cycle().await;
        assert_eq!(t.panes.ended(), vec!["s-t1", "s-t1", "s-t1"]);
        let u = setup();
        u.t1();
        u.at_head();
        {
            let storage = Rc::clone(&u.env.storage);
            *u.panes.state_fn.borrow_mut() = Some(Rc::new(move || {
                storage
                    .set_thread_state("t1", ThreadState::Blocked, &ThreadFields::default())
                    .expect("block");
                Box::pin(async { Ok(IDLE) })
            }));
        }
        u.cycle().await;
        assert_eq!(u.state(), ThreadState::Blocked);
        assert!(!u.log().iter().any(|line| line.contains("sleeping")));
        assert!(u.panes.ended().is_empty());
    });
}

// it: restarts the idle clock after a pause or a state change
#[test]
fn restarts_the_idle_clock_after_a_pause_or_a_state_change() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(40),
            ..Options::default()
        });
        t.t1();
        t.at_head();
        t.sweep().await;
        skew_clock(60);
        t.env.storage.set_paused(true).expect("pause");
        t.sweep().await;
        t.env.storage.set_paused(false).expect("resume");
        t.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Working);
        t.sweep().await;
        t.set_state("t1", ThreadState::Blocked, None);
        t.sweep().await;
        t.set_state("t1", ThreadState::Working, Some("s-t1"));
        skew_clock(60);
        t.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Working);
        t.sweep().await;
        skew_clock(60);
        t.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Sleeping);
    });
}

// it: restarts the idle clock when it types an answer
#[test]
fn restarts_the_idle_clock_when_it_types_an_answer() {
    run(async {
        let t = setup_with(Options {
            sleep_after_ms: Some(40),
            ..Options::default()
        });
        t.t1();
        t.at_head();
        t.sweep().await;
        skew_clock(60);
        let answered = t.ask(true);
        t.env.threads.answered("t1", &answered).expect("answered");
        wait_for(|| t.env.storage.delivered("q1").expect("delivered"), 5000).await;
        tokio::task::yield_now().await;
        t.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Working);
        t.sweep().await;
        skew_clock(60);
        t.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Sleeping);
    });
}

// it: never sleeps a thread when the fleet pauses or the daemon stops during its PR step
#[test]
fn never_sleeps_a_thread_when_the_fleet_pauses_or_the_daemon_stops_during_its_pr_step() {
    run(async {
        for stop in ["pause", "stopping"] {
            let t = setup();
            t.t1();
            t.at_head();
            t.sweep().await;
            {
                let storage = Rc::clone(&t.env.storage);
                let stopping = Rc::clone(&t.env.stopping);
                *t.panes.state_fn.borrow_mut() = Some(Rc::new(move || {
                    if stop == "pause" {
                        storage.set_paused(true).expect("pause");
                    } else {
                        stopping.set(true);
                    }
                    Box::pin(async { Ok(IDLE) })
                }));
            }
            t.pr_sweep().await;
            assert_eq!(t.state(), ThreadState::Working, "{stop}");
            assert!(t.panes.ended().is_empty(), "{stop}");
        }
    });
}

// it: never sleeps a working thread without a session, nor while stopping
#[test]
fn never_sleeps_a_working_thread_without_a_session_nor_while_stopping() {
    run(async {
        let t = setup();
        t.thread("t1", Some(BRANCH), false);
        t.at_head();
        t.cycle().await;
        let u = setup();
        u.t1();
        u.at_head();
        u.env.stopping.set(true);
        u.sweep().await;
        u.env.stopping.set(false);
        u.pr_sweep().await;
        assert_eq!(t.state(), ThreadState::Working);
        assert_eq!(u.state(), ThreadState::Working);
        assert!(t.panes.ended().is_empty() && u.panes.ended().is_empty());
    });
}

// it: logs a pane that fails before the sleep once, and rethrows storage errors of its pane
#[test]
fn logs_a_pane_that_fails_before_the_sleep_once_and_rethrows_storage_errors_of_its_pane() {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        t.sweep().await;
        t.panes.fail_status("herdr down");
        t.pr_sweep().await;
        t.pr_sweep().await;
        assert_eq!(
            t.log(),
            vec![
                "thread t1: PR #7 OPEN",
                "thread t1: cannot read its pane: herdr down"
            ]
        );
        *t.panes.state_fn.borrow_mut() = Some(Rc::new(|| {
            Box::pin(async { Err(fixtures::storage_error()) })
        }));
        assert!(matches!(
            t.env.threads.sweep().await,
            Err(CallError::Storage(_))
        ));
        *t.panes.state_fn.borrow_mut() = Some(Rc::new(|| Box::pin(async { Ok(IDLE) })));
        t.sweep().await;
        *t.panes.end_error.borrow_mut() = Some(fixtures::storage_error());
        assert!(matches!(
            t.env.threads.pr_sweep().await,
            Err(CallError::Storage(_))
        ));
        assert_eq!(t.state(), ThreadState::Sleeping);
    });
}

// it: skips a thread whose answer is being typed
#[test]
fn skips_a_thread_whose_answer_is_being_typed() {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        let release = Done::new();
        let typed = Rc::new(Cell::new(0));
        {
            let (release, typed) = (release.clone(), Rc::clone(&typed));
            *t.panes.prompt_fn.borrow_mut() = Some(Rc::new(move || {
                typed.set(typed.get() + 1);
                let release = release.clone();
                Box::pin(async move {
                    release.wait().await;
                    Ok(fleet::daemon::panes::PanePromptResult::Settled {
                        status: fleet::runtime::AgentStatus::Idle,
                    })
                })
            }));
        }
        let answered = t.ask(true);
        t.env.threads.answered("t1", &answered).expect("answered");
        wait_for(|| typed.get() == 1, 5000).await;
        t.sweep().await;
        t.pr_sweep().await;
        assert!(t.gh.calls().is_empty());
        release.finish();
        t.env.threads.stop().await;
    });
}

// it: sleeps a started thread once idle with its open PR at its branch head, keeps its pane and shows its PR on the board
#[test]
fn sleeps_a_started_thread_once_idle_with_its_open_pr_at_its_branch_head_closes_its_pane_and_shows_its_pr_on_the_board()
 {
    run(async {
        let repos = support::repos();
        let head = git(&repos.seed, &["rev-parse", "HEAD"]);
        let gh = fake_gh();
        let project_dir = support::keep_dir();
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = fixtures::bound_herdr(&fake.binary, &fake.dir);
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\ngit = \"{git}\"\ngh = \"{}\"\nclaude = \"{}\"\n",
                node_path().display(),
                herdr.display(),
                gh.binary.display(),
                harness.display(),
                git = common::git_path()
            )),
            agents: None,
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {project_dir}\nrepos: [{}]\nthreadHarness:\n  kind: claude",
                    repos.clone
                )),
            )]),
        });
        let setup = Setup::with_fleet(fleet);
        let lines: Rc<RefCell<Vec<String>>> = Rc::default();
        let mut options = setup.options();
        {
            let lines = Rc::clone(&lines);
            options.log = Some(Rc::new(move |line: &str| {
                lines.borrow_mut().push(line.to_string());
            }));
        }
        options.thread_sweep_ms = Some(50);
        options.thread_pr_sweep_ms = Some(100);
        options.thread_sleep_after_ms = Some(0);
        let daemon = start_daemon(options).await.expect("start");
        let socket = setup.socket();
        let owner = |body: Value| {
            let socket = socket.clone();
            async move {
                tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, 30_000))
                    .await
                    .expect("join")
                    .expect("request")
            }
        };
        let started = owner(json!({
            "method": "thread-start",
            "params": { "project": "p1", "slug": "login", "task": "Fix the login." }
        }))
        .await;
        let id = started["result"]["thread"]
            .as_str()
            .expect("id")
            .to_string();
        gh.set(&json!({ "prs": [pr(&[
            ("headRefName", json!(format!("fleet/{id}-login"))),
            ("headRefOid", json!(head)),
            ("statusCheckRollup", json!([{ "state": "PENDING" }])),
        ])] }));
        let sleeping = format!("thread {id} sleeping: PR #7 checks running");
        wait_for(|| lines.borrow().contains(&sleeping), 20_000).await;
        let board = owner(json!({ "method": "board" })).await["result"].clone();
        let item = &board["threads"]["items"][0];
        assert_eq!(item["id"], json!(id));
        assert_eq!(item["state"], "sleeping");
        assert!(item["session"].is_string(), "{item}");
        assert_eq!(
            item["pr"],
            json!({ "number": 7, "state": "OPEN", "waiting": "checks running", "url": "https://example.test/pull/7" }),
        );
        let context = owner(json!({ "method": "context", "params": { "project": "p1" } })).await;
        let threads = context["result"]["threads"].as_array().expect("threads");
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0]["id"], json!(id));
        assert_eq!(threads[0]["state"], "sleeping");
        assert_eq!(
            threads[0]["pr"],
            json!({
                "number": 7,
                "url": "https://example.test/pull/7",
                "state": "OPEN",
                "waiting": "checks running",
            })
        );
        let snapshot = Snapshot::from_value(board).expect("snapshot shape");
        let rendered = render_board(&snapshot, 200, None).expect("render");
        let want = "  ○ login  #7 · Checks running".to_string();
        assert!(rendered.contains(&want), "{rendered:#?}");
        let closes = |call: &Vec<String>| call.join(" ").starts_with("workspace close");
        wait_for(|| fake.calls().iter().any(closes), 20_000).await;
        let cwd = fs::canonicalize(format!("{project_dir}/threads/{id}")).expect("realpath");
        assert_eq!(gh.calls()[0]["cwd"], json!(cwd.display().to_string()));
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn the_owner_puts_a_resting_thread_without_a_pr_to_sleep_and_its_pane_closes() {
    run(async {
        let t = setup();
        t.thread("t1", None, true);
        let slept = t
            .env
            .threads
            .sleep_owner(Some(&json!({ "id": "t1" })))
            .await
            .expect("sleep");
        assert_eq!(slept, json!({ "id": "t1", "state": "sleeping" }));
        assert_eq!(t.state(), ThreadState::Sleeping);
        assert_eq!(t.panes.ended(), vec!["s-t1"]);
        assert_eq!(
            t.log(),
            vec!["thread t1 sleeping: the owner put it to sleep"]
        );
        let again = t
            .env
            .threads
            .sleep_owner(Some(&json!({ "id": "t1" })))
            .await
            .expect("sleep again");
        assert_eq!(again, json!({ "id": "t1", "state": "sleeping" }));
        assert_eq!(t.panes.ended(), vec!["s-t1"]);
    });
}

#[test]
fn the_owner_cannot_put_a_working_asking_or_woken_thread_to_sleep() {
    run(async {
        let refused = |t: &T| {
            let threads = Rc::clone(&t.env.threads);
            async move {
                threads
                    .sleep_owner(Some(&json!({ "id": "t1" })))
                    .await
                    .expect_err("refused")
                    .message()
                    .to_string()
            }
        };
        let t = setup();
        t.t1();
        t.panes.set_status(WORKING);
        assert_eq!(
            refused(&t).await,
            "thread t1 stays awake: its agent is working"
        );
        t.panes.set_status(IDLE);
        t.ask(false);
        assert_eq!(
            refused(&t).await,
            "thread t1 stays awake: a question waits on it"
        );
        let u = setup();
        u.t1();
        u.env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "t1:asked:a1".into(),
                    rule: WakeRuleName::Asked,
                    event: "look".into(),
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )
            .expect("wake");
        assert_eq!(
            refused(&u).await,
            "thread t1 stays awake: a wake is pending"
        );
        let v = setup();
        v.thread("t1", None, false);
        assert_eq!(refused(&v).await, "thread t1 has no open pane");
        v.set_state("t1", ThreadState::Blocked, None);
        assert_eq!(
            refused(&v).await,
            "thread t1 is blocked: only a working thread sleeps"
        );
        for t in [&t, &u, &v] {
            assert!(t.panes.ended().is_empty());
            assert_ne!(t.state(), ThreadState::Sleeping);
        }
    });
}

#[test]
fn an_idle_agent_does_not_fall_asleep_just_after_a_steer() {
    run(async {
        let t = setup();
        t.t1();
        t.at_head();
        t.steer().await;
        t.cycle().await;
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Working);
        skew_clock(30_000);
        t.cycle().await;
        assert_eq!(t.state(), ThreadState::Sleeping, "{:?}", t.log());
    });
}

#[test]
fn the_owner_cannot_put_an_agent_to_sleep_just_after_a_steer() {
    run(async {
        let t = setup();
        t.t1();
        t.steer().await;
        let sleep = || {
            let threads = Rc::clone(&t.env.threads);
            async move { threads.sleep_owner(Some(&json!({ "id": "t1" }))).await }
        };
        assert_eq!(
            sleep().await.expect_err("refused").message(),
            "thread t1 stays awake: its agent was just given an ask"
        );
        assert!(t.panes.ended().is_empty());
        t.panes.set_status(WORKING);
        assert_eq!(
            sleep().await.expect_err("refused").message(),
            "thread t1 stays awake: its agent is working"
        );
        t.panes.set_status(IDLE);
        skew_clock(30_000);
        sleep().await.expect("sleep 30 s later");
        assert_eq!(t.panes.ended(), vec!["s-t1"]);
    });
}

#[test]
fn the_final_ci_read_retains_known_completion_and_distinguishes_first_observation() {
    run(async {
        let t = setup();
        t.t1();
        t.env
            .storage
            .observe_ci(
                "t1",
                "one/app#7",
                &"0".repeat(40),
                fleet::storage::db::CiChecks::Running,
                "2026-01-01T00:00:00Z",
            )
            .unwrap();
        let finished = "2026-01-01T04:05:06Z";
        let checks = json!([
            {"name":"Tests","conclusion":"SUCCESS","completedAt":finished},
            {"context":"Legacy","state":"SUCCESS"},
            {"name":"Skipped","conclusion":"SKIPPED"},
            {"name":"Clock","conclusion":"SUCCESS","completedAt":"2099-01-01T00:00:00Z"},
            {"name":"Invalid","conclusion":"SUCCESS","completedAt":"invalid"}
        ]);
        t.gh.set(&json!({"prs":[pr(&[("url",json!("https://github.com/one/app/pull/7")),("state",json!("MERGED")),("statusCheckRollup",checks)])]}));
        t.pr_sweep().await;
        let c = rusqlite::Connection::open(format!("{}/fleet.sqlite", t.env.dir)).unwrap();
        let values = c
            .prepare("SELECT label,completed FROM work_results WHERE thread='t1' ORDER BY label")
            .unwrap()
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            values,
            vec![
                ("Legacy".into(), None),
                ("Tests".into(), fleet::time::parse_ms(finished))
            ]
        );
    })
}

#[test]
fn sleep_cache_purge_runs_no_repo_command() {
    run(async {
        use fleet::daemon::jobs::{JobsOptions, create_jobs};
        use fleet::peer::native::process_info;
        use std::path::Path;

        let markers = Path::new(&support::keep_dir()).join("markers");
        fs::create_dir_all(&markers).unwrap();
        let repo = support::repos();
        fs::write(format!("{}/.git/info/exclude", repo.clone), "target/\n").unwrap();
        let gh = fake_gh();
        let env = support::setup_with(
            vec![project_with(|spec| {
                spec.repos = vec![repo.clone.clone()];
                spec.worktree.sleep_caches = vec!["target".into()];
            })],
            |deps| {
                deps.gh = Some(gh.binary.to_string_lossy().into_owned());
                deps.sleep_after_ms = Some(0);
            },
        );
        let data = temp_dir();
        let jobs = create_jobs(JobsOptions {
            storage: Rc::clone(&env.storage),
            data_dir: data.path().to_path_buf(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
            wake: Rc::new(|_| {}),
            process_info: Rc::new(process_info),
            max_ms: None,
        });
        env.threads.set_jobs(jobs);

        let dir = format!("{}/wt", support::keep_dir());
        git(
            &repo.clone,
            &["worktree", "add", "--quiet", "-b", BRANCH, &dir, "main"],
        );
        fs::write(format!("{dir}/.gitattributes"), "one filter=c1\n").unwrap();
        git(&dir, &["add", ".gitattributes"]);
        git(&dir, &["commit", "--quiet", "-m", "attr"]);
        let head = git(&dir, &["rev-parse", "HEAD"]);
        git(
            &repo.clone,
            &[
                "config",
                "filter.c1.clean",
                &format!("sh -c 'touch {} && cat'", markers.join("clean").display()),
            ],
        );
        assert!(
            Command::new("touch")
                .args(["-t", "203001010000", &format!("{dir}/one")])
                .status()
                .unwrap()
                .success()
        );
        fs::create_dir_all(format!("{dir}/target")).unwrap();
        fs::write(format!("{dir}/target/build"), "cache").unwrap();

        env.storage
            .record_thread(&NewThread {
                id: "t1".into(),
                project: "p1".into(),
                slug: "login".into(),
                repo: Some(repo.clone.clone()),
                dir: dir.clone(),
                task: "do it".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .unwrap();
        env.storage
            .prepare_thread("t1", Some((BRANCH, "origin/main")))
            .unwrap();
        env.storage
            .begin_session(
                "s-t1",
                env.run_id,
                "codex",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .unwrap();
        env.storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-t1".into()),
                    error: None,
                },
            )
            .unwrap();
        gh.set(&json!({"prs":[pr(&[("headRefOid", json!(head))])]}));
        env.threads.sweep().await.unwrap();
        env.threads.pr_sweep().await.unwrap();
        assert_eq!(env.thread("t1").state, ThreadState::Sleeping);
        assert!(!Path::new(&dir).join("target").exists());
        assert!(
            !markers.join("clean").exists(),
            "repo command ran during sleep cache purge"
        );
    });
}

#[test]
fn sleep_cache_purge_handles_sparse_checkout_without_false_dirty() {
    run(async {
        use fleet::daemon::jobs::{JobsOptions, create_jobs};
        use fleet::peer::native::process_info;
        use std::path::Path;

        let repo = support::repos();
        fs::create_dir_all(format!("{}/a", repo.seed)).unwrap();
        fs::create_dir_all(format!("{}/b", repo.seed)).unwrap();
        fs::write(format!("{}/a/in.txt", repo.seed), "in\n").unwrap();
        fs::write(format!("{}/b/out.txt", repo.seed), "out\n").unwrap();
        git(&repo.seed, &["add", "."]);
        git(&repo.seed, &["commit", "--quiet", "-m", "dirs"]);
        git(&repo.seed, &["push", "--quiet", "origin", "HEAD:main"]);
        git(&repo.clone, &["pull", "--quiet", "--ff-only"]);
        fs::write(format!("{}/.git/info/exclude", repo.clone), "target/\n").unwrap();

        let gh = fake_gh();
        let env = support::setup_with(
            vec![project_with(|spec| {
                spec.repos = vec![repo.clone.clone()];
                spec.worktree.sleep_caches = vec!["target".into()];
            })],
            |deps| {
                deps.gh = Some(gh.binary.to_string_lossy().into_owned());
                deps.sleep_after_ms = Some(0);
            },
        );
        let data = temp_dir();
        let jobs = create_jobs(JobsOptions {
            storage: Rc::clone(&env.storage),
            data_dir: data.path().to_path_buf(),
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
            wake: Rc::new(|_| {}),
            process_info: Rc::new(process_info),
            max_ms: None,
        });
        env.threads.set_jobs(jobs);

        let dir = format!("{}/wt", support::keep_dir());
        git(
            &repo.clone,
            &["worktree", "add", "--quiet", "-b", BRANCH, &dir, "main"],
        );
        git(
            &dir,
            &["sparse-checkout", "set", "--cone", "--sparse-index", "a"],
        );
        let head = git(&dir, &["rev-parse", "HEAD"]);
        fs::create_dir_all(format!("{dir}/target")).unwrap();
        fs::write(format!("{dir}/target/build"), "cache").unwrap();

        env.storage
            .record_thread(&NewThread {
                id: "t1".into(),
                project: "p1".into(),
                slug: "login".into(),
                repo: Some(repo.clone.clone()),
                dir: dir.clone(),
                task: "do it".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .unwrap();
        env.storage
            .prepare_thread("t1", Some((BRANCH, "origin/main")))
            .unwrap();
        env.storage
            .begin_session(
                "s-t1",
                env.run_id,
                "codex",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .unwrap();
        env.storage
            .set_thread_state(
                "t1",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-t1".into()),
                    error: None,
                },
            )
            .unwrap();
        gh.set(&json!({"prs":[pr(&[("headRefOid", json!(head))])]}));
        env.threads.sweep().await.unwrap();
        env.threads.pr_sweep().await.unwrap();
        assert_eq!(env.thread("t1").state, ThreadState::Sleeping);
        assert!(
            !Path::new(&dir).join("target").exists(),
            "sparse checkout sleep cache should be purged"
        );
    });
}
