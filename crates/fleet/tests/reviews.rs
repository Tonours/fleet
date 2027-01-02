//! Port of `test/reviews.test.ts`. The fake `gh` is the shared fixture (`once`
//! routes included); the origin is a real bare repository under
//! `github.com/o/r.git`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::gh::{FakeGh, fake_gh};
use common::support::{Turns, run};
use common::temp_dir;
use fleet::config::schema::{AgentSpec, HarnessKind, HarnessProfile};
use fleet::daemon::daemon::{DaemonOneShotResult, OneShotRequest};
use fleet::daemon::reviews::{ReviewDeps, Reviews, create_reviews, review_id, verdict_of};
use fleet::daemon::socket::{CallError, CallResult, LocalFuture};
use fleet::harness::run::{OneShotOutcome, OneShotResult};
use fleet::storage::db::{
    NewReview, ReviewPatch, ReviewRecord, ReviewState, ReviewVerdict, Storage,
};
use fleet::time::{iso_string, parse_ms};
use platform::wait_for;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::sync::oneshot;

const MIN: i64 = 60_000;
const VIEWER_ID: &str = "U_viewer";
const TRUSTED_REQUESTER_ID: &str = "U_owner";
const ALL: &[ReviewState] = &[
    ReviewState::Waiting,
    ReviewState::Running,
    ReviewState::Reviewed,
    ReviewState::Failed,
    ReviewState::Skipped,
];

fn t0() -> i64 {
    parse_ms("2026-10-24T08:00:00.000Z").expect("time")
}

fn agent() -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: "reviewer".to_string(),
        role: "You review pull requests.".to_string(),
        harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: None,
            context_limit: None,
        },
        project: None,
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: Vec::new(),
        allow: Vec::new(),
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(common::git_path())
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

struct Origin {
    _root: TempDir,
    repo: PathBuf,
    head: String,
    marker: PathBuf,
}

fn origin() -> Origin {
    let root = temp_dir();
    let bare = root.path().join("github.com").join("o").join("r.git");
    fs::create_dir_all(&bare).expect("mkdir");
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let seed = root.path().join("seed");
    git(
        root.path(),
        &[
            "clone",
            "-q",
            &bare.to_string_lossy(),
            &seed.to_string_lossy(),
        ],
    );
    fs::write(seed.join("a.txt"), "one\n").expect("write");
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "-qm", "base"]);
    git(&seed, &["push", "-q", "origin", "main"]);
    fs::write(seed.join("a.txt"), "two\n").expect("write");
    git(&seed, &["commit", "-qam", "change"]);
    let head = git(&seed, &["rev-parse", "HEAD"]);
    git(&seed, &["push", "-q", "origin", "HEAD:refs/pull/1/head"]);
    let repo = root.path().join("repo");
    git(
        root.path(),
        &[
            "clone",
            "-q",
            &bare.to_string_lossy(),
            &repo.to_string_lossy(),
        ],
    );
    let marker = root.path().join("hooked");
    let hook = repo.join(".git").join("hooks").join("post-checkout");
    fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", marker.display())).expect("hook");
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).expect("chmod");
    Origin {
        repo,
        head,
        marker,
        _root: root,
    }
}

fn sha(n: usize) -> String {
    n.to_string().repeat(40).chars().take(40).collect()
}

struct Pr {
    number: i64,
    head: String,
    draft: bool,
    login: &'static str,
    bot: bool,
    lines: i64,
    diff: Option<String>,
    requesters: Vec<Option<&'static str>>,
    withdrawn: bool,
    fulfilled: bool,
}

impl Pr {
    fn new(number: i64, head: String) -> Self {
        Self {
            number,
            head,
            draft: false,
            login: "alice",
            bot: false,
            lines: 10,
            diff: None,
            requesters: vec![Some(TRUSTED_REQUESTER_ID)],
            withdrawn: false,
            fulfilled: false,
        }
    }
}

fn gh_routes(prs: &[Pr]) -> Vec<Value> {
    let mut routes = vec![json!({
        "argv": ["search", "prs"],
        "stdout": Value::Array(prs.iter().map(|pr| json!({
            "repository": { "nameWithOwner": "o/r" },
            "number": pr.number,
            "url": format!("https://github.com/o/r/pull/{}", pr.number),
            "title": format!("PR {}", pr.number),
            "isDraft": pr.draft,
            "author": { "login": pr.login, "is_bot": pr.bot },
        })).collect::<Vec<_>>()).to_string(),
    })];
    for pr in prs {
        let mut events: Vec<Value> = pr
            .requesters
            .iter()
            .map(|requester| {
                let actor = requester.map_or_else(
                    || json!({ "__typename": "Bot" }),
                    |id| json!({ "__typename": "User", "id": id }),
                );
                json!({
                    "__typename": "ReviewRequestedEvent",
                    "actor": actor,
                    "requestedReviewer": {
                        "__typename": "User",
                        "id": VIEWER_ID
                    }
                })
            })
            .collect::<Vec<_>>();
        if pr.withdrawn {
            events.push(json!({
                "__typename": "ReviewRequestRemovedEvent",
                "requestedReviewer": { "__typename": "User", "id": VIEWER_ID }
            }));
        }
        routes.push(json!({
            "argv": [
                "api", "graphql", "-f", "owner=o", "-f", "name=r", "-F",
                format!("number={}", pr.number)
            ],
            "stdout": json!({
                "data": {
                    "viewer": { "id": VIEWER_ID },
                    "repository": {
                        "pullRequest": {
                            "headRefOid": pr.head,
                            "reviewRequests": { "nodes": if pr.fulfilled {
                                json!([])
                            } else {
                                json!([{ "requestedReviewer": { "__typename": "User", "id": VIEWER_ID } }])
                            } },
                            "timelineItems": {
                                "nodes": events
                            }
                        }
                    }
                }
            }).to_string(),
        }));
        routes.push(json!({
            "argv": ["pr", "view", pr.number.to_string()],
            "stdout": json!({
                "headRefOid": pr.head,
                "additions": pr.lines,
                "deletions": 0,
            }).to_string(),
        }));
        routes.push(json!({
            "argv": ["pr", "diff", pr.number.to_string()],
            "stdout": pr.diff.clone().unwrap_or_else(|| format!("diff of #{}\n", pr.number)),
        }));
    }
    routes
}

fn gh_state(prs: &[Pr]) -> Value {
    json!({ "routes": gh_routes(prs) })
}

type Requests = Rc<RefCell<Vec<(OneShotRequest, Option<String>)>>>;
type Reply = Rc<dyn Fn(OneShotRequest) -> LocalFuture<'static, CallResult<DaemonOneShotResult>>>;

fn ok_with(text: &str) -> DaemonOneShotResult {
    DaemonOneShotResult::Done {
        result: OneShotResult {
            outcome: OneShotOutcome::Ok,
            exit_code: Some(0),
            text: Some(text.to_string()),
            usage: None,
            error: None,
        },
        session_id: None,
    }
}

struct T {
    storage: Rc<Storage>,
    gh: FakeGh,
    clock: Rc<Cell<i64>>,
    log: Rc<RefCell<Vec<String>>>,
    requests: Requests,
    reviews: Rc<Reviews>,
    data_dir: PathBuf,
    reply: Rc<RefCell<Reply>>,
    _dir: TempDir,
}

impl T {
    fn reply(&self, next: Reply) {
        *self.reply.borrow_mut() = next;
    }

    fn rows(&self) -> Vec<(String, &'static str, Option<String>)> {
        self.storage
            .reviews_in(ALL, 50)
            .expect("rows")
            .into_iter()
            .map(|row| (row.id, row.state.as_str(), row.note))
            .collect()
    }

    fn in_state(&self, states: &[ReviewState]) -> Vec<ReviewRecord> {
        self.storage.reviews_in(states, 5).expect("reviews")
    }

    fn chains(&self) -> Vec<Option<String>> {
        self.requests
            .borrow()
            .iter()
            .map(|(request, _)| request.chain.clone())
            .collect()
    }

    fn logged(&self, prefix: &str) -> usize {
        self.log
            .borrow()
            .iter()
            .filter(|line| line.starts_with(prefix))
            .count()
    }

    fn advance(&self, ms: i64) {
        self.clock.set(self.clock.get() + ms);
    }
}

fn row(
    id: &str,
    state: &'static str,
    note: Option<&str>,
) -> (String, &'static str, Option<String>) {
    (id.to_string(), state, note.map(str::to_string))
}

fn setup(repos: &[&Path]) -> T {
    setup_in(repos, &[])
}

fn setup_in(repos: &[&Path], orgs: &[&str]) -> T {
    let dir = temp_dir();
    let data_dir = dir.path().to_path_buf();
    setup_at(dir, data_dir, repos, orgs)
}

fn setup_at(dir: TempDir, data_dir: PathBuf, repos: &[&Path], orgs: &[&str]) -> T {
    let storage = Rc::new(open_storage(data_dir.join("fleet.sqlite")).expect("open"));
    let gh = fake_gh();
    let clock = Rc::new(Cell::new(t0()));
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let requests: Requests = Rc::default();
    let reply: Rc<RefCell<Reply>> = Rc::new(RefCell::new(Rc::new(|_| {
        Box::pin(async { Ok(ok_with("Looks fine.\n\nverdict: approve")) })
    })));
    let run_observer = {
        let requests = Rc::clone(&requests);
        let reply = Rc::clone(&reply);
        Rc::new(
            move |request: OneShotRequest,
                  has_checkout: bool|
                  -> LocalFuture<'static, CallResult<DaemonOneShotResult>> {
                let checkout =
                    has_checkout.then(|| git(Path::new(&request.cwd), &["rev-parse", "HEAD"]));
                requests.borrow_mut().push((request.clone(), checkout));
                let reply = Rc::clone(&reply.borrow());
                reply(request)
            },
        )
    };
    let reviews = create_reviews(ReviewDeps {
        storage: Rc::clone(&storage),
        agent: agent(),
        gh: gh.binary.to_string_lossy().into_owned(),
        git: if dir.path().join("git").exists() {
            dir.path().join("git").to_string_lossy().into_owned()
        } else {
            common::git_path().to_string()
        },
        repos: repos
            .iter()
            .map(|repo| repo.to_string_lossy().into_owned())
            .collect(),
        data_dir: data_dir.clone(),
        run_observer,
        log: {
            let log = Rc::clone(&log);
            Rc::new(move |line: &str| log.borrow_mut().push(line.to_string()))
        },
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        poll_ms: None,
        settle_ms: None,
        now: Some({
            let clock = Rc::clone(&clock);
            Rc::new(move || clock.get())
        }),
        orgs: orgs.iter().map(ToString::to_string).collect(),
        trusted_requester_ids: vec![TRUSTED_REQUESTER_ID.to_string()],
    });
    T {
        storage,
        gh,
        clock,
        log,
        requests,
        reviews,
        data_dir,
        reply,
        _dir: dir,
    }
}

fn failing(message: &'static str) -> Reply {
    Rc::new(move |_| Box::pin(async move { Err(CallError::other(message)) }))
}

#[test]
fn waits_for_its_turn_to_make_and_remove_a_checkout() {
    run(async {
        let o = origin();
        let dir = temp_dir();
        let data_dir = dir.path().to_path_buf();
        let turns = Turns::new(dir.path());
        let t = setup_at(dir, data_dir, &[&o.repo], &[]);
        t.gh.set(&gh_state(&[Pr::new(1, o.head.clone())]));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        let review = async {
            t.reviews.poll().await;
            t.reviews.stop().await;
        };
        turns.during(&o.repo.to_string_lossy(), review).await;
        assert_eq!(t.in_state(&[ReviewState::Reviewed]).len(), 1);
        turns.assert_alone(&["worktree prune", "worktree add", "worktree remove"]);
    });
}

// it: waits 10 minutes on a head, reviews it in a detached checkout of exactly that head, writes the report and parses the verdict
#[test]
fn waits_10_minutes_on_a_head_reviews_it_in_a_detached_checkout_writes_the_report_and_parses_the_verdict()
 {
    run(async {
        let o = origin();
        let t = setup(&[&o.repo]);
        t.gh.set(&gh_state(&[Pr::new(1, o.head.clone())]));
        t.reviews.poll().await;
        let id = review_id("o/r", 1, &o.head);
        assert_eq!(t.rows(), vec![row(&id, "waiting", None)]);
        t.advance(9 * MIN);
        t.reviews.poll().await;
        assert!(t.requests.borrow().is_empty());
        t.advance(MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert_eq!(t.requests.borrow().len(), 1);
        let (request, checkout) = t.requests.borrow()[0].clone();
        assert_eq!(request.agent.as_deref(), Some("reviewer"));
        assert_eq!(request.chain.as_deref(), Some(id.as_str()));
        assert_eq!(checkout.as_deref(), Some(o.head.as_str()));
        assert!(
            request
                .prompt
                .contains("Your working directory is a detached checkout of exactly that head")
        );
        assert!(request.prompt.contains("Do not post anything to GitHub"));
        assert!(request.prompt.contains("diff of #1"));
        assert!(!Path::new(&request.cwd).exists());
        assert!(!o.marker.exists());
        let reviewed = t.in_state(&[ReviewState::Reviewed]);
        let found = &reviewed[0];
        assert_eq!(found.id, id);
        assert_eq!(found.verdict, Some(ReviewVerdict::Approve));
        assert_eq!(found.note, None);
        let report = t
            .data_dir
            .join("reviews")
            .join("reports")
            .join(format!("o_r-1-{}.md", o.head));
        assert_eq!(found.report.as_deref(), Some(&*report.to_string_lossy()));
        assert_eq!(
            fs::read_to_string(&report).expect("report"),
            "Looks fine.\n\nverdict: approve\n"
        );
        let mut seen: Vec<String> = Vec::new();
        for call in t.gh.calls() {
            let argv = call["argv"].as_array().expect("argv");
            let key = format!(
                "{} {}",
                argv[0].as_str().unwrap_or(""),
                argv[1].as_str().unwrap_or("")
            );
            if !seen.contains(&key) {
                seen.push(key);
            }
        }
        seen.sort();
        assert_eq!(
            seen,
            vec!["api graphql", "pr diff", "pr view", "search prs"]
        );
    });
}

#[cfg(target_os = "linux")]
fn mount(at: &Path) {
    let mounted = Command::new("mount")
        .args(["-t", "tmpfs", "none"])
        .arg(at)
        .status();
    assert!(mounted.unwrap().success());
}

#[cfg(target_os = "linux")]
#[test]
fn a_checkout_something_is_mounted_in_is_kept() {
    if common::support::in_mount_namespace(
        module_path!(),
        "a_checkout_something_is_mounted_in_is_kept",
        &[],
    ) {
        let o = origin();
        keeps_a_mounted_checkout(&o, &setup(&[&o.repo]));
    }
}

/// The test runs alone in its process, so it may change the folder it runs in.
#[cfg(target_os = "linux")]
#[test]
fn a_mounted_checkout_is_kept_in_a_relative_data_folder_too() {
    const TEST: &str = "a_mounted_checkout_is_kept_in_a_relative_data_folder_too";
    if common::support::in_mount_namespace(module_path!(), TEST, &[]) {
        let o = origin();
        let dir = temp_dir();
        fs::create_dir(dir.path().join("state")).unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        keeps_a_mounted_checkout(&o, &setup_at(dir, "state".into(), &[&o.repo], &[]));
    }
}

#[cfg(target_os = "linux")]
fn keeps_a_mounted_checkout(o: &Origin, t: &T) {
    run(async {
        t.reply(Rc::new(|request| {
            let data = Path::new(&request.cwd).join("data");
            if Path::new(&request.cwd).join(".git").exists() {
                fs::create_dir(&data).unwrap();
                mount(&data);
                fs::write(data.join("kept"), "").unwrap();
            }
            Box::pin(async { Err(CallError::other("kaput")) })
        }));
        t.gh.set(&gh_state(&[Pr::new(1, o.head.clone())]));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        wait_for(|| t.logged("reviews: worktree ") == 1, 5000).await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;

        let folders: Vec<String> = t
            .requests
            .borrow()
            .iter()
            .map(|(request, _)| request.cwd.clone())
            .collect();
        assert_eq!(folders.len(), 2);
        assert_ne!(folders[0], folders[1]);
        assert!(Path::new(&folders[0]).join("data/kept").is_file());
        let id = review_id("o/r", 1, &o.head);
        for line in [
            format!(
                "reviews: worktree {} not removed: something is mounted in it; unmount it, then delete the folder",
                folders[0]
            ),
            format!(
                "reviews: {id}: no checkout: something is mounted in {}",
                folders[0]
            ),
        ] {
            assert!(t.log.borrow().contains(&line), "{:?}", t.log.borrow());
        }
        assert_eq!(git(&o.repo, &["worktree", "list"]).lines().count(), 2);
        let data = Path::new(&folders[0]).join("data");
        assert!(Command::new("umount").arg(data).status().unwrap().success());
    });
}

#[test]
fn holds_a_review_whose_requester_stops_being_trusted_before_the_model_starts() {
    run(async {
        let o = origin();
        let t = setup(&[&o.repo]);
        let id = review_id("o/r", 1, &o.head);
        let untrusted = Pr {
            requesters: vec![Some("U_attacker")],
            ..Pr::new(1, o.head.clone())
        };
        let mut routes = gh_routes(&[Pr::new(1, o.head.clone())]);
        let diff = routes
            .iter_mut()
            .find(|route| route["argv"] == json!(["pr", "diff", "1"]))
            .expect("diff route");
        diff["becomes"] = json!(gh_routes(&[untrusted]));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        assert_eq!(t.rows(), vec![row(&id, "waiting", None)]);
        let started_at = t.in_state(&[ReviewState::Waiting])[0].started_at.clone();
        t.advance(10 * MIN);
        t.reviews.poll().await;
        wait_for(
            || {
                t.in_state(&[ReviewState::Waiting])
                    .first()
                    .is_some_and(|row| row.note.is_some())
            },
            5000,
        )
        .await;
        assert!(t.requests.borrow().is_empty(), "no model ran");
        assert_eq!(
            t.in_state(&[ReviewState::Waiting])[0].started_at,
            started_at,
            "a held review keeps its start time, so it counts against no quota"
        );
        assert_eq!(
            t.rows(),
            vec![row(
                &id,
                "waiting",
                Some("the review waits: requester is not trusted")
            )]
        );
        assert_eq!(
            t.gh.calls()
                .iter()
                .filter(|call| call["argv"][0] == "api")
                .count(),
            3,
            "the worker rechecked the requester after the checkout"
        );
        let worktrees = t.data_dir.join("reviews").join("worktrees");
        assert!(
            fs::read_dir(&worktrees)
                .map(|entries| entries.count())
                .unwrap_or(0)
                == 0,
            "the checkout of the held review is removed"
        );
        t.gh.set(&gh_state(&[Pr::new(1, o.head.clone())]));
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert_eq!(t.requests.borrow().len(), 1);
        assert_eq!(t.in_state(&[ReviewState::Reviewed])[0].id, id);
    });
}

#[test]
fn holds_a_review_whose_request_is_withdrawn_before_the_model_starts() {
    run(async {
        let o = origin();
        let t = setup(&[&o.repo]);
        let id = review_id("o/r", 1, &o.head);
        let mut routes = gh_routes(&[Pr::new(1, o.head.clone())]);
        let diff = routes
            .iter_mut()
            .find(|route| route["argv"] == json!(["pr", "diff", "1"]))
            .expect("diff route");
        diff["becomes"] = json!(gh_routes(&[Pr {
            withdrawn: true,
            ..Pr::new(1, o.head.clone())
        }]));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        wait_for(
            || {
                t.in_state(&[ReviewState::Waiting])
                    .first()
                    .is_some_and(|row| row.note.is_some())
            },
            5000,
        )
        .await;
        t.reviews.stop().await;
        assert!(t.requests.borrow().is_empty(), "no model ran");
        assert_eq!(
            t.rows(),
            vec![row(
                &id,
                "waiting",
                Some("the review waits: the review request was withdrawn")
            )]
        );
    });
}

#[test]
fn records_no_review_once_the_viewer_is_no_longer_a_pending_reviewer() {
    run(async {
        let t = setup(&[]);
        t.gh.set(&gh_state(&[Pr {
            fulfilled: true,
            ..Pr::new(1, sha(1))
        }]));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert!(t.rows().is_empty());
        assert!(t.requests.borrow().is_empty());
    });
}

#[test]
fn returns_a_fulfilled_review_to_waiting_until_it_is_requested_again() {
    run(async {
        let o = origin();
        let t = setup(&[&o.repo]);
        let id = review_id("o/r", 1, &o.head);
        let mut routes = gh_routes(&[Pr::new(1, o.head.clone())]);
        let diff = routes
            .iter_mut()
            .find(|route| route["argv"] == json!(["pr", "diff", "1"]))
            .expect("diff route");
        diff["becomes"] = json!(gh_routes(&[Pr {
            fulfilled: true,
            ..Pr::new(1, o.head.clone())
        }]));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        wait_for(
            || {
                t.in_state(&[ReviewState::Waiting])
                    .first()
                    .is_some_and(|row| row.note.as_deref() == Some("no longer awaits your review"))
            },
            5000,
        )
        .await;
        assert!(t.requests.borrow().is_empty(), "no model ran");
        assert_eq!(
            t.rows(),
            vec![row(&id, "waiting", Some("no longer awaits your review"))]
        );

        t.gh.set(&gh_state(&[Pr::new(1, o.head.clone())]));
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert_eq!(
            t.requests.borrow().len(),
            1,
            "requested again on the same head"
        );
        assert_eq!(t.in_state(&[ReviewState::Reviewed])[0].id, id);
    });
}

#[test]
fn reads_an_older_page_of_the_timeline_for_a_request_hidden_by_a_hundred_newer_ones() {
    run(async {
        let t = setup(&[]);
        let newer: Vec<Value> = (0..100)
            .map(|_| {
                json!({
                    "__typename": "ReviewRequestedEvent",
                    "actor": { "__typename": "User", "id": "U_OTHER" },
                    "requestedReviewer": { "__typename": "User", "id": "U_SOMEBODY" },
                })
            })
            .collect();
        let hidden = json!({
            "data": {
                "viewer": { "id": VIEWER_ID },
                "repository": { "pullRequest": {
                    "headRefOid": sha(1),
                    "reviewRequests": { "nodes": [
                        { "requestedReviewer": { "__typename": "User", "id": VIEWER_ID } },
                    ] },
                    "timelineItems": {
                        "pageInfo": { "hasPreviousPage": true, "startCursor": "cursor-100" },
                        "nodes": newer,
                    },
                } },
            },
        })
        .to_string();
        let mut routes = vec![json!({
            "argv": ["api", "graphql", "-f", "owner=o", "-f", "name=r", "-F", "number=1"],
            "once": true,
            "stdout": hidden,
        })];
        routes.extend(gh_routes(&[Pr::new(1, sha(1))]));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert_eq!(t.requests.borrow().len(), 1, "the hidden request is read");
        assert!(
            t.gh.calls().iter().any(|call| {
                call["argv"]
                    .as_array()
                    .is_some_and(|argv| argv.contains(&json!("before=cursor-100")))
            }),
            "the page before the cursor is read: {:?}",
            t.gh.calls()
                .iter()
                .map(|call| call["argv"].clone())
                .collect::<Vec<_>>()
        );
    });
}

#[test]
fn reads_the_newest_timeline_again_before_trusting_an_older_page() {
    run(async {
        let t = setup(&[]);
        let request = |who: &str| {
            json!({
                "__typename": "ReviewRequestedEvent",
                "actor": { "__typename": "User", "id": who },
                "requestedReviewer": { "__typename": "User", "id": VIEWER_ID },
            })
        };
        let page = |nodes: Value, previous: bool, start: &str, end: &str| {
            json!({
                "data": { "viewer": { "id": VIEWER_ID }, "repository": { "pullRequest": {
                    "headRefOid": sha(1),
                    "reviewRequests": { "nodes": [
                        { "requestedReviewer": { "__typename": "User", "id": VIEWER_ID } },
                    ] },
                    "timelineItems": {
                        "pageInfo": { "hasPreviousPage": previous, "startCursor": start, "endCursor": end },
                        "nodes": nodes,
                    },
                } } },
            })
            .to_string()
        };
        let others: Vec<Value> = (0..100)
            .map(|_| {
                json!({
                    "__typename": "ReviewRequestedEvent",
                    "actor": { "__typename": "User", "id": "U_OTHER" },
                    "requestedReviewer": { "__typename": "User", "id": "U_SOMEBODY" },
                })
            })
            .collect();
        let prefix = json!([
            "api", "graphql", "-f", "owner=o", "-f", "name=r", "-F", "number=1"
        ]);
        let mut routes = vec![
            json!({ "argv": prefix, "once": true, "stdout": page(json!(others), true, "c1", "e1") }),
            json!({ "argv": prefix, "once": true, "stdout": page(json!([request(TRUSTED_REQUESTER_ID)]), false, "c0", "c0") }),
            json!({ "argv": prefix, "once": true, "stdout": page(json!([request("U_attacker")]), true, "c2", "e2") }),
            json!({ "argv": prefix, "once": true, "stdout": page(json!([request("U_attacker")]), false, "c2", "e2") }),
        ];
        routes.extend(gh_routes(&[Pr::new(1, sha(1))]));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert!(t.rows().is_empty(), "the replacement request is held");
        assert!(t.requests.borrow().is_empty());
        assert_eq!(
            t.gh.calls()
                .iter()
                .filter(|call| call["argv"][0] == "api")
                .count(),
            4,
            "two pages, the newest again, then the read from the start"
        );
    });
}

#[test]
fn holds_a_withdrawn_request_at_polling_time() {
    run(async {
        let t = setup(&[]);
        t.gh.set(&gh_state(&[Pr {
            withdrawn: true,
            ..Pr::new(1, sha(1))
        }]));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert!(t.rows().is_empty());
        assert!(t.requests.borrow().is_empty());
    });
}

#[test]
fn drops_a_review_whose_head_moved_during_the_final_requester_lookup() {
    run(async {
        let o = origin();
        let t = setup(&[&o.repo]);
        let id = review_id("o/r", 1, &o.head);
        let mut routes = gh_routes(&[Pr::new(1, o.head.clone())]);
        let diff = routes
            .iter_mut()
            .find(|route| route["argv"] == json!(["pr", "diff", "1"]))
            .expect("diff route");
        let mut after = gh_routes(&[Pr::new(1, o.head.clone())]);
        let request = after
            .iter_mut()
            .find(|route| route["argv"][0] == "api")
            .expect("request route");
        let mut stdout: Value =
            serde_json::from_str(request["stdout"].as_str().expect("stdout")).expect("json");
        stdout["data"]["repository"]["pullRequest"]["headRefOid"] = json!(sha(2));
        request["stdout"] = json!(stdout.to_string());
        diff["becomes"] = json!(after);
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        wait_for(|| !t.in_state(&[ReviewState::Skipped]).is_empty(), 5000).await;
        t.reviews.stop().await;
        assert!(t.requests.borrow().is_empty(), "no model ran");
        assert_eq!(
            t.rows(),
            vec![row(&id, "skipped", Some("the head moved to 22222222"))]
        );
    });
}

// it: holds untrusted or unidentifiable requests before reading the head or launching a model
#[test]
fn holds_untrusted_or_unidentifiable_requests_before_reading_the_head_or_launching_a_model() {
    run(async {
        for requesters in [
            vec![Some("U_attacker")],
            vec![None],
            vec![Some(TRUSTED_REQUESTER_ID), Some("U_attacker")],
        ] {
            let t = setup(&[]);
            t.gh.set(&gh_state(&[Pr {
                requesters,
                ..Pr::new(1, sha(1))
            }]));
            t.reviews.poll().await;
            t.advance(10 * MIN);
            t.reviews.poll().await;
            t.reviews.stop().await;
            assert!(t.rows().is_empty());
            assert!(t.requests.borrow().is_empty());
            assert_eq!(
                t.gh.calls()
                    .iter()
                    .filter(|call| call["argv"][0] == "pr")
                    .count(),
                0,
                "an unauthorized request did not reach head or diff reads"
            );
        }
    });
}

// it: skips bots and oversized PRs, ignores drafts, drops a waiting head that moved, and holds one that no longer awaits review until it comes back
#[test]
fn skips_bots_and_oversized_prs_ignores_drafts_drops_a_waiting_head_that_moved_and_holds_one_that_no_longer_awaits_review_until_it_comes_back()
 {
    run(async {
        let t = setup(&[]);
        t.gh.set(&gh_state(&[
            Pr::new(1, sha(1)),
            Pr {
                login: "dependabot[bot]",
                ..Pr::new(2, sha(2))
            },
            Pr {
                bot: true,
                login: "renovate",
                ..Pr::new(3, sha(3))
            },
            Pr {
                lines: 5001,
                ..Pr::new(4, sha(4))
            },
            Pr {
                draft: true,
                ..Pr::new(5, sha(5))
            },
            Pr::new(6, sha(6)),
        ]));
        t.reviews.poll().await;
        let rows = t.rows();
        for expected in [
            row(&review_id("o/r", 1, &sha(1)), "waiting", None),
            row(
                &review_id("o/r", 2, &sha(2)),
                "skipped",
                Some("bot author dependabot[bot]"),
            ),
            row(
                &review_id("o/r", 3, &sha(3)),
                "skipped",
                Some("bot author renovate"),
            ),
            row(
                &review_id("o/r", 4, &sha(4)),
                "skipped",
                Some("5001 changed lines, over 5000"),
            ),
            row(&review_id("o/r", 6, &sha(6)), "waiting", None),
        ] {
            assert!(rows.contains(&expected), "{expected:?} in {rows:?}");
        }
        assert_eq!(rows.len(), 5);
        t.advance(5 * MIN);
        t.gh.set(&gh_state(&[Pr::new(1, sha(7))]));
        t.reviews.poll().await;
        let rows = t.rows();
        for expected in [
            row(&review_id("o/r", 1, &sha(7)), "waiting", None),
            row(
                &review_id("o/r", 1, &sha(1)),
                "skipped",
                Some("superseded by 77777777"),
            ),
            row(
                &review_id("o/r", 6, &sha(6)),
                "waiting",
                Some("no longer awaits your review"),
            ),
        ] {
            assert!(rows.contains(&expected), "{expected:?} in {rows:?}");
        }
        t.advance(6 * MIN);
        t.reviews.poll().await;
        assert!(t.requests.borrow().is_empty());
        t.gh.set(&gh_state(&[Pr::new(1, sha(7)), Pr::new(6, sha(6))]));
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert_eq!(t.chains(), vec![Some(review_id("o/r", 6, &sha(6)))]);
    });
}

fn view(head: &str) -> String {
    json!({ "headRefOid": head, "additions": 1, "deletions": 0 }).to_string()
}

// it: reviews from the diff alone when no project repo matches, and drops the run when the head moved
#[test]
fn reviews_from_the_diff_alone_when_no_project_repo_matches_and_drops_the_run_when_the_head_moved()
{
    run(async {
        let t = setup(&[]);
        t.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;
        let (request, _) = t.requests.borrow()[0].clone();
        assert_ne!(Path::new(&request.cwd), t.data_dir);
        assert!(
            !Path::new(&request.cwd).exists(),
            "temporary reviewer folder was removed"
        );
        assert!(
            request
                .prompt
                .contains("No checkout of the repository is available")
        );

        let moved = setup(&[]);
        moved.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        moved.reviews.poll().await;
        moved.advance(10 * MIN);
        let mut routes = vec![
            json!({ "argv": ["pr", "view"], "stdout": view(&sha(1)), "once": true }),
            json!({ "argv": ["pr", "view"], "stdout": view(&sha(2)) }),
        ];
        routes.extend(gh_routes(&[Pr::new(1, sha(1))]));
        moved.gh.set(&json!({ "routes": routes }));
        moved.reviews.poll().await;
        moved.reviews.stop().await;
        assert!(moved.requests.borrow().is_empty());
        assert_eq!(
            moved.rows(),
            vec![row(
                &review_id("o/r", 1, &sha(1)),
                "skipped",
                Some("the head moved to 22222222")
            )]
        );
    });
}

// it: retries a failed run up to 3 attempts, keeps a paused one waiting, and runs 2 at once
#[test]
fn retries_a_failed_run_up_to_3_attempts_keeps_a_paused_one_waiting_and_runs_2_at_once() {
    run(async {
        let t = setup(&[]);
        t.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        t.reply(Rc::new(|_| {
            Box::pin(async {
                Ok(DaemonOneShotResult::Done {
                    result: OneShotResult {
                        outcome: OneShotOutcome::Error,
                        exit_code: Some(1),
                        text: None,
                        usage: None,
                        error: Some("boom".to_string()),
                    },
                    session_id: None,
                })
            })
        }));
        t.reviews.poll().await;
        let id = review_id("o/r", 1, &sha(1));
        for attempt in [1, 2, 3] {
            t.advance(10 * MIN);
            t.reviews.poll().await;
            wait_for(
                || {
                    t.in_state(&[ReviewState::Waiting, ReviewState::Failed])
                        .first()
                        .is_some_and(|row| row.attempts == attempt)
                },
                5000,
            )
            .await;
            let found = t.in_state(&[ReviewState::Waiting, ReviewState::Failed]);
            assert_eq!(found[0].attempts, attempt);
            assert_eq!(
                found[0].note.as_deref(),
                Some(format!("attempt {attempt} failed: error: boom").as_str())
            );
        }
        assert_eq!(
            t.rows(),
            vec![row(&id, "failed", Some("attempt 3 failed: error: boom"))]
        );
        assert!(t.log.borrow().contains(&format!(
            "reviews: {id} attempt 3 failed for good: error: boom"
        )));

        let p = setup(&[]);
        p.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        p.reply(Rc::new(|_| {
            Box::pin(async { Ok(DaemonOneShotResult::Paused) })
        }));
        p.reviews.poll().await;
        p.advance(10 * MIN);
        p.reviews.poll().await;
        p.reviews.stop().await;
        let waiting = p.in_state(&[ReviewState::Waiting]);
        assert_eq!(waiting[0].attempts, 0);
        assert_eq!(
            waiting[0].note.as_deref(),
            Some("the review waits: the fleet is paused or the daemon stopped")
        );

        let c = setup(&[]);
        let release: Rc<RefCell<Vec<oneshot::Sender<DaemonOneShotResult>>>> = Rc::default();
        c.reply({
            let release = Rc::clone(&release);
            Rc::new(move |_| {
                let (sender, receiver) = oneshot::channel();
                release.borrow_mut().push(sender);
                Box::pin(async move { Ok(receiver.await.expect("released")) })
            })
        });
        c.gh.set(&gh_state(
            &(1..=3)
                .map(|n| Pr::new(n, sha(n as usize)))
                .collect::<Vec<_>>(),
        ));
        c.reviews.poll().await;
        c.advance(10 * MIN);
        c.reviews.poll().await;
        wait_for(|| c.requests.borrow().len() == 2, 5000).await;
        c.reviews.poll().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(c.requests.borrow().len(), 2);
        for sender in release.borrow_mut().drain(..) {
            let _ = sender.send(ok_with("ok"));
        }
        c.reviews.stop().await;
        let reviewed = c.in_state(&[ReviewState::Reviewed]);
        assert_eq!(reviewed[0].verdict, None);
        assert_eq!(reviewed[0].note.as_deref(), Some("no verdict line"));
    });
}

// it: stops polling on the GitHub rate limit
#[test]
fn stops_polling_on_the_github_rate_limit() {
    run(async {
        let t = setup(&[]);
        t.gh.set(&json!({
            "stderr": "gh: API rate limit already exceeded for user ID 1.",
            "exit": 1
        }));
        t.reviews.poll().await;
        t.reviews.poll().await;
        assert_eq!(t.gh.calls().len(), 1);
        assert_eq!(t.logged("gh: GitHub API rate limit reached"), 1);
        assert_eq!(t.logged("reviews: poll failed:"), 1);
    });
}

// it: launches no review once a view hits the GitHub rate limit
#[test]
fn launches_no_review_once_a_view_hits_the_github_rate_limit() {
    run(async {
        let late = setup(&[]);
        let prs = [Pr::new(1, sha(1)), Pr::new(2, sha(2))];
        late.gh.set(&gh_state(&prs));
        late.reviews.poll().await;
        late.advance(10 * MIN);
        let mut routes = vec![json!({
            "argv": ["pr", "view", "2"],
            "stderr": "gh: API rate limit already exceeded for user ID 1.",
            "exit": 1
        })];
        routes.extend(gh_routes(&prs));
        late.gh.set(&json!({ "routes": routes }));
        late.reviews.poll().await;
        late.reviews.stop().await;
        assert!(late.requests.borrow().is_empty());
    });
}

// it: logs a failed search or view once, drops an oversized diff, reviews from the diff when the checkout fails, settles a run that throws, and puts back a review the daemon stopped during
#[test]
fn logs_a_failed_search_or_view_once_drops_an_oversized_diff_reviews_from_the_diff_when_the_checkout_fails_settles_a_run_that_throws_and_puts_back_a_review_the_daemon_stopped_during()
 {
    run(async {
        let t = setup(&[]);
        t.gh.set(&json!({ "stderr": "rate limited", "exit": 1 }));
        t.reviews.poll().await;
        t.reviews.poll().await;
        assert_eq!(t.logged("reviews: poll failed:"), 1);
        let mut routes = vec![json!({ "argv": ["pr", "view"], "stderr": "not found", "exit": 1 })];
        routes.extend(gh_routes(&[Pr::new(1, sha(1))]));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.reviews.poll().await;
        assert_eq!(t.logged("reviews: o/r#1 not read:"), 1);
        assert!(t.rows().is_empty());

        let big = setup(&[]);
        big.gh.set(&gh_state(&[Pr {
            diff: Some("x".repeat(400_001)),
            ..Pr::new(1, sha(1))
        }]));
        big.reviews.poll().await;
        big.advance(10 * MIN);
        big.reviews.poll().await;
        big.reviews.stop().await;
        assert!(big.requests.borrow().is_empty());
        assert_eq!(
            big.rows(),
            vec![row(
                &review_id("o/r", 1, &sha(1)),
                "skipped",
                Some("diff of 400001 chars, over 400000")
            )]
        );

        let o = origin();
        let thrown = setup(&[&o.repo]);
        thrown.gh.set(&gh_state(&[Pr::new(1, sha(9))]));
        thrown.reply(failing("kaput"));
        thrown.reviews.poll().await;
        thrown.advance(10 * MIN);
        thrown.reviews.poll().await;
        thrown.reviews.stop().await;
        let id = review_id("o/r", 1, &sha(9));
        assert!(
            thrown
                .log
                .borrow()
                .iter()
                .any(|line| line.starts_with(&format!("reviews: {id}: no checkout:")))
        );
        assert_ne!(
            Path::new(&thrown.requests.borrow()[0].0.cwd),
            thrown.data_dir
        );
        assert_eq!(
            thrown.rows(),
            vec![row(&id, "waiting", Some("attempt 1 failed: error: kaput"))]
        );

        let restarted = setup(&[]);
        restarted.gh.set(&gh_state(&[Pr::new(1, sha(9))]));
        restarted
            .storage
            .record_review(&NewReview {
                id: id.clone(),
                repo: "o/r".to_string(),
                number: 1,
                head: sha(9),
                url: "u".to_string(),
                title: "PR 1".to_string(),
                author: Some("alice".to_string()),
                state: ReviewState::Running,
                note: None,
                seen_at: iso_string(t0()),
                ended_at: None,
            })
            .expect("record");
        restarted.reviews.start().expect("start");
        restarted.reviews.stop().await;
        assert_eq!(
            restarted.rows(),
            vec![row(
                &id,
                "waiting",
                Some("the daemon stopped during the review")
            )]
        );
    });
}

// it: starts no review once 20 started in the last 24 hours, and starts again once one leaves the window
#[test]
fn starts_no_review_once_20_started_in_the_last_24_hours_and_starts_again_once_one_leaves_the_window()
 {
    run(async {
        let t = setup(&[]);
        for n in 0..20usize {
            let id = review_id("o/old", n as i64 + 1, &sha(n % 10));
            t.storage
                .record_review(&NewReview {
                    id: id.clone(),
                    repo: "o/old".to_string(),
                    number: n as i64 + 1,
                    head: sha(n % 10),
                    url: "u".to_string(),
                    title: "old".to_string(),
                    author: Some("alice".to_string()),
                    state: ReviewState::Reviewed,
                    note: None,
                    seen_at: iso_string(t0() - 23 * 60 * MIN),
                    ended_at: None,
                })
                .expect("record");
            t.storage
                .set_review(
                    &id,
                    &ReviewPatch {
                        started_at: Some(Some(iso_string(
                            t0() - (if n == 0 { 14 } else { 13 }) * 60 * MIN,
                        ))),
                        ..ReviewPatch::default()
                    },
                )
                .expect("set");
        }
        t.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        t.reviews.poll().await;
        t.advance(10 * MIN);
        t.reviews.poll().await;
        assert!(t.requests.borrow().is_empty());
        assert!(
            t.log
                .borrow()
                .contains(&"reviews: 20 review runs in 24 h: 1 wait".to_string())
        );
        t.clock.set(t0() + 10 * 60 * MIN + MIN);
        t.reviews.poll().await;
        t.reviews.stop().await;
        assert_eq!(t.requests.borrow().len(), 1);
    });
}

// it: reads the verdict from the last line only
#[test]
fn reads_the_verdict_from_the_last_line_only() {
    assert_eq!(
        verdict_of("ok\nverdict: request-changes\n"),
        Some(ReviewVerdict::RequestChanges)
    );
    assert_eq!(
        verdict_of("ok\n**Verdict: Approve**"),
        Some(ReviewVerdict::Approve)
    );
    assert_eq!(verdict_of("verdict: approve\nmore text"), None);
    assert_eq!(verdict_of("verdict: maybe"), None);
}

#[test]
fn native_observer_uses_only_read_tools_at_spawn_and_workers_can_write() {
    use common::support::Setup;
    use common::{FleetFixture, agent_file, files, project_file_default, write_fleet};
    use fleet::daemon::daemon::start_daemon;
    use fleet::daemon::panes::pane_args;
    use fleet::daemon::threads::{SessionThread, session_harness};
    use fleet::storage::db::ThreadKind;

    run(async {
        let o = origin();
        let bin = temp_dir();
        let probe = bin.path().join("probe");
        fs::write(
            &probe,
            format!(
                "#!{}\n{}",
                platform::node_path().display(),
                include_str!("fixtures/review-tools.cjs")
            ),
        )
        .unwrap();
        fs::set_permissions(&probe, fs::Permissions::from_mode(0o755)).unwrap();
        let old_pi = bin.path().join("old-pi");
        fs::copy(&probe, &old_pi).unwrap();
        for (kind, binary, refusal) in [
            (HarnessKind::Claude, &probe, None),
            (HarnessKind::Pi, &probe, None),
            (
                HarnessKind::Codex,
                &probe,
                Some("Codex native review observer"),
            ),
            (
                HarnessKind::Pi,
                &old_pi,
                Some("installed Pi must support --no-mcp"),
            ),
        ] {
            let gh = fake_gh();
            let mut missing = Pr::new(2, sha(2));
            missing.diff = Some("diff-only marker".into()); // No ref for this head.
            let mut placed = Pr::new(1, o.head.clone());
            placed.diff = Some("checkout diff marker".into());
            gh.set(&gh_state(&[placed, missing]));
            let default_args = match kind {
                HarnessKind::Claude => vec!["--tools", "Read,Write,Bash", "--effort", "medium"],
                HarnessKind::Pi => vec![
                    "--tools",
                    "read,write,bash",
                    "--thinking",
                    "medium",
                    "--provider",
                    "fixture-provider",
                ],
                HarnessKind::Codex => vec!["--sandbox", "workspace-write"],
            };
            let model = if kind == HarnessKind::Pi {
                "common-id"
            } else {
                "provider/model"
            };
            let project = temp_dir();
            let setup = Setup::with_fleet(write_fleet(FleetFixture {
                toml: Some(format!(
                    "timezone='UTC'\n[binaries]\nherdr='/usr/bin/true'\nnode='{}'\ngh='{}'\nclaude='{}'\npi='{}'\ncodex='{}'\n[reviews]\nagent='observer'\ntrusted-requester-ids=['{TRUSTED_REQUESTER_ID}']\n",
                    platform::node_path().display(),
                    gh.binary.display(),
                    binary.display(),
                    binary.display(),
                    binary.display()
                )),
                agents: files(&[(
                    "observer.md",
                    &agent_file(
                        &format!(
                            "harness:\n  kind: {}\n  model: {model}\n  args: {}",
                            kind.as_str(),
                            json!(default_args)
                        ),
                        "Read the fixture.",
                    ),
                )]),
                projects: files(&[(
                    "test.md",
                    &project_file_default(&format!(
                        "goal: Observe\ndir: {}\nrepos: [{}]\nthreadHarness:\n  kind: {}",
                        project.path().display(),
                        o.repo.display(),
                        kind.as_str()
                    )),
                )]),
            }));
            fs::write(
                bin.path().join("socket-path"),
                setup.socket().to_string_lossy().as_bytes(),
            )
            .unwrap();
            let mut options = setup.options();
            options.review_settle_ms = Some(0);
            options.review_poll_ms = Some(60_000);
            options.environment = Some(vec![
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("GH_TOKEN".into(), "synthetic-test-value".into()),
                ("GITHUB_TOKEN".into(), "synthetic-test-value".into()),
            ]);
            let daemon = start_daemon(options).await.expect("isolated daemon");
            let db = Storage::open_read_only(setup.data_dir().join("fleet.sqlite")).unwrap();
            wait_for(
                || {
                    db.reviews_in(
                        &[
                            ReviewState::Reviewed,
                            ReviewState::Waiting,
                            ReviewState::Failed,
                        ],
                        2,
                    )
                    .unwrap()
                    .iter()
                    .filter(|r| {
                        r.report.is_some()
                            || r.note.as_ref().is_some_and(|note| note.contains("attempt"))
                    })
                    .count()
                        == 2
                },
                20_000,
            )
            .await;
            let rows = db.reviews_in(ALL, 2).unwrap();
            for row in rows {
                if let Some(refusal) = refusal {
                    assert!(row.note.unwrap().contains(refusal), "explicit refusal");
                    assert!(row.session_id.is_none());
                    continue;
                }
                let report = fs::read_to_string(row.report.unwrap()).unwrap();
                let probe: Value = serde_json::from_str(report.lines().next().unwrap()).unwrap();
                let from_checkout = row.number == 1 && kind == HarnessKind::Claude;
                assert_eq!(
                    probe["read"],
                    if from_checkout { "two\n" } else { "denied" },
                    "{probe}"
                );
                assert_eq!(probe["placed"], from_checkout, "{probe}");
                assert_eq!(probe["sawDiff"], true, "{probe}");
                assert_eq!(probe["socketRefused"], true, "{probe}");
                assert_eq!(probe["resolverReachable"], true, "{probe}");
                let flags = probe["argv"].as_array().unwrap();
                let expected = match kind {
                    HarnessKind::Claude => vec![
                        "--restricted",
                        "--safe-mode",
                        "--strict-mcp-config",
                        "--mcp-config",
                        r#"{"mcpServers":{}}"#,
                        "--setting-sources",
                    ],
                    HarnessKind::Pi => vec![
                        "--no-tools",
                        "--no-mcp",
                        "--no-extensions",
                        "--no-skills",
                        "--no-context-files",
                        "--no-prompt-templates",
                        "--no-approve",
                    ],
                    HarnessKind::Codex => unreachable!(),
                };
                for flag in expected {
                    assert!(flags.contains(&json!(flag)), "{probe}");
                }
                assert_eq!(probe["write"], "denied", "{probe}");
                assert_eq!(probe["githubEnv"], false, "{probe}");
                assert_eq!(probe["fleetEnv"], false, "{probe}");
                assert_eq!(probe["extension"], false, "{probe}");
                assert_eq!(probe["model"], model, "{probe}");
                assert_eq!(
                    probe["tools"],
                    if from_checkout {
                        json!(["read", "glob", "grep"])
                    } else {
                        json!([])
                    }
                );
                if kind == HarnessKind::Pi {
                    let providers: Vec<_> = flags
                        .windows(2)
                        .filter(|pair| pair[0] == "--provider")
                        .map(|pair| &pair[1])
                        .collect();
                    assert_eq!(providers, vec![&json!("fixture-provider")], "{probe}");
                }
                assert_eq!(probe["effort"], "medium", "{probe}");
                assert_eq!(row.verdict, Some(ReviewVerdict::Comment));
            }
            daemon.stop().await.unwrap();
            if refusal.is_none() {
                // A code worker receives its configured pane tools in a writable worktree.
                let worker = temp_dir();
                fs::write(worker.path().join("a.txt"), "worker input").unwrap();
                let profile = HarnessProfile {
                    kind,
                    model: None,
                    args: Some(default_args.iter().map(|s| s.to_string()).collect()),
                    context_limit: None,
                };
                let thread = SessionThread {
                    id: "worker".into(),
                    slug: "worker".into(),
                    dir: worker.path().to_string_lossy().into_owned(),
                    kind: ThreadKind::Thread,
                    harness: None,
                    profile: None,
                    model: None,
                    effort: None,
                };
                let output = Command::new(&probe)
                    .args(pane_args(&session_harness(&profile, &thread), "worker"))
                    .current_dir(worker.path())
                    .env_clear()
                    .output()
                    .unwrap();
                assert!(output.status.success());
                assert_eq!(
                    fs::read_to_string(worker.path().join("written")).unwrap(),
                    "worker input"
                );
            }
        }
    });
}

#[test]
fn records_no_review_for_a_pr_outside_the_configured_orgs() {
    run(async {
        let outside = setup_in(&[], &["acmecompany"]);
        outside.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        outside.reviews.poll().await;
        assert!(outside.rows().is_empty());
        assert_eq!(outside.gh.calls().len(), 1, "no PR is read");
        assert!(
            outside.gh.calls()[0]["argv"]
                .as_array()
                .unwrap()
                .contains(&json!("org:acmecompany"))
        );
        let inside = setup_in(&[], &["O"]);
        inside.gh.set(&gh_state(&[Pr::new(1, sha(1))]));
        inside.reviews.poll().await;
        assert_eq!(
            inside.rows(),
            vec![row(&review_id("o/r", 1, &sha(1)), "waiting", None)]
        );
    });
}

#[test]
fn skips_pr_view_when_graphql_includes_additions_and_deletions() {
    run(async {
        let t = setup(&[]);
        let mut routes = gh_routes(&[Pr::new(1, sha(1)), Pr::new(2, sha(2))]);
        for (number, additions, deletions) in [(1, 7, 3), (2, 4000, 1001)] {
            let gql = routes
                .iter_mut()
                .find(|route| {
                    route["argv"][0] == "api"
                        && route["argv"]
                            .as_array()
                            .is_some_and(|argv| argv.contains(&json!(format!("number={number}"))))
                })
                .expect("graphql route");
            let mut stdout: Value =
                serde_json::from_str(gql["stdout"].as_str().expect("stdout")).expect("json");
            stdout["data"]["repository"]["pullRequest"]["additions"] = json!(additions);
            stdout["data"]["repository"]["pullRequest"]["deletions"] = json!(deletions);
            gql["stdout"] = json!(stdout.to_string());
        }
        // Remove the `pr view` routes so any fallback attempt would fail.
        routes.retain(|route| route["argv"][0] != "pr" || route["argv"][1] != "view");
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        t.reviews.stop().await;
        let id1 = review_id("o/r", 1, &sha(1));
        let id2 = review_id("o/r", 2, &sha(2));
        let mut rows = t.rows();
        rows.sort();
        assert_eq!(
            rows,
            vec![
                row(&id1, "waiting", None),
                row(&id2, "skipped", Some("5001 changed lines, over 5000"))
            ]
        );
        assert!(
            !t.gh
                .calls()
                .iter()
                .any(|call| call["argv"][0] == "pr" && call["argv"][1] == "view"),
            "expected no `gh pr view` when GraphQL returned headRefOid/additions/deletions"
        );
    });
}

#[test]
fn a_rate_limit_in_the_first_group_keeps_unread_heads_waiting() {
    run(async {
        let t = setup(&[]);
        let prs = (1..=6)
            .map(|n| Pr::new(n, sha(n as usize)))
            .collect::<Vec<_>>();
        t.gh.set(&gh_state(&prs));
        t.reviews.poll().await;
        let before = t.rows();
        assert_eq!(before.len(), 6);
        let mut routes = vec![
            json!({"argv":["pr","view","1"],"stderr":"gh: API rate limit already exceeded for user ID 1.","exit":1}),
        ];
        routes.extend(gh_routes(&prs));
        t.gh.set(&json!({"routes":routes}));
        t.reviews.poll().await;
        assert_eq!(t.rows(), before);
        t.reviews.stop().await;
    });
}

#[test]
fn a_server_that_is_out_holds_the_poll_for_the_time_it_gave() {
    run(async {
        let t = setup(&[]);
        let prs = [Pr::new(1, sha(1))];
        let mut routes = vec![json!({
            "argv": ["api", "graphql"],
            "stdout": "HTTP/2.0 503 Service Unavailable\r\nRetry-After: 120\r\n\r\n{}",
            "stderr": "gh: HTTP 503",
            "exit": 1
        })];
        routes.extend(gh_routes(&prs));
        t.gh.set(&json!({ "routes": routes }));
        t.reviews.poll().await;
        assert!(fleet::daemon::gh::paused());
        let asked = t.gh.calls().len();
        t.reviews.poll().await;
        assert_eq!(t.gh.calls().len(), asked);
        t.reviews.stop().await;
    });
}

#[test]
fn a_time_that_rest_gave_holds_the_poll_that_starts_with_it() {
    run(async {
        let t = setup(&[]);
        let prs = [Pr::new(1, sha(1))];
        t.gh.set(&json!({ "routes": gh_routes(&prs) }));
        let now = fleet::time::now_ms();
        fleet::daemon::gh::hold(fleet::daemon::gh::Api::Rest, now + 120_000);
        assert!(!fleet::daemon::gh::paused());
        t.reviews.poll().await;
        assert!(t.gh.calls().is_empty(), "{:?}", t.gh.calls());
        t.reviews.stop().await;
    });
}

#[test]
fn a_limit_that_one_pr_meets_stops_the_pages_of_the_ones_read_with_it() {
    run(async {
        let t = setup(&[]);
        let prs = [Pr::new(1, sha(1)), Pr::new(2, sha(2))];
        t.gh.set(&gh_state(&prs));
        t.reviews.poll().await;
        let before = t.rows();
        assert_eq!(before.len(), 2);
        let asks = |number: i64| {
            let number = format!("number={number}");
            json!([
                "api", "graphql", "-f", "owner=o", "-f", "name=r", "-F", number
            ])
        };
        let older = json!({"data": {"viewer": {"id": VIEWER_ID}, "repository": {"pullRequest": {
            "headRefOid": sha(2),
            "reviewRequests": {"nodes": []},
            "timelineItems": {
                "pageInfo": {"hasPreviousPage": true, "startCursor": "c1"},
                "nodes": [],
            },
        }}}});
        let mut routes = vec![
            json!({"argv": asks(1), "exit": 1,
                "stderr": "gh: API rate limit already exceeded for user ID 1."}),
            // It answers once the other one met its limit.
            json!({"argv": asks(2), "delayMs": 1_500, "stdout": older.to_string()}),
        ];
        routes.extend(gh_routes(&prs));
        t.gh.set(&json!({ "routes": routes }));
        t.gh.forget_calls();
        t.reviews.poll().await;
        assert!(fleet::daemon::gh::paused());
        let calls = t.gh.calls();
        let pages = calls.iter().filter(|call| call["argv"][0] == "api");
        assert_eq!(pages.count(), 2, "{calls:?}");
        assert_eq!(t.rows(), before, "a head that is not read is not gone");
        t.reviews.stop().await;
    });
}
