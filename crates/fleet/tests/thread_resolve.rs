mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::gh::{FakeGh, fake_gh};
use common::support::{Setup, Turns, run};
use common::{FleetFixture, files, project_file_default, temp_dir, write_fleet};
use fleet::board::model::Snapshot;
use fleet::board::render::{need_entries, render_board};
use fleet::config::schema::FleetSpec;
use fleet::daemon::board::{BoardDeps, board_snapshot};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::panes::PaneStatus;
use fleet::daemon::socket::CallError;
use fleet::daemon::tasks::Done;
use fleet::daemon::threads::ThreadResolveResult;
use fleet::harness::run::READ_COMMAND_BYTES;
use fleet::storage::db::{
    NewQuestion, NewThread, PaneFields, QuestionFrom, Resolved, SlackReview, SlackReviewExecutor,
    Storage, ThreadFields, ThreadResolution, ThreadState,
};
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use regex::Regex;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;
use support::{Env, WORKING, as_session, git, project_with, setup_with};

const BRANCH: &str = "fleet/t1-login";

struct R {
    t: Env,
    gh: FakeGh,
    repo: String,
    remote: String,
    dir: String,
    head: String,
    project_dir: String,
}

fn pr(extra: &[(&str, Value)]) -> Value {
    let mut value = json!({
        "number": 7,
        "url": "https://example.test/pull/7",
        "state": "MERGED",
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

fn failing_git(fails: &str) -> String {
    let path = format!("{}/git", support::keep_dir());
    fs::write(
        &path,
        format!(
            "#!/bin/sh\ncase \"$*\" in *\"{fails}\"*) echo \"fatal: {fails} broke\" >&2; exit 1;; esac\nexec {git} \"$@\"\n",
            git = common::git_path()
        ),
    )
    .expect("write git");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn setup(git_binary: Option<String>, with_repo: bool) -> R {
    let root = fs::canonicalize(support::keep_dir())
        .expect("realpath")
        .display()
        .to_string();
    let repo = format!("{root}/repo");
    let remote = format!("{root}/origin.git");
    assert!(
        Command::new(common::git_path())
            .args(["init", "--quiet", "-b", "main", &repo])
            .status()
            .expect("git init")
            .success()
    );
    fs::write(format!("{repo}/one"), "one").expect("write");
    git(&repo, &["add", "one"]);
    git(&repo, &["commit", "--quiet", "-m", "one"]);
    if with_repo {
        git(&root, &["init", "--quiet", "--bare", "-b", "main", &remote]);
        git(&repo, &["remote", "add", "origin", &remote]);
        git(&repo, &["push", "--quiet", "origin", "HEAD:main"]);
    }
    let project_dir = format!("{root}/project");
    fs::create_dir_all(format!("{project_dir}/reports")).expect("mkdir");
    fs::write(format!("{project_dir}/reports/r.md"), "kept").expect("write");
    fs::create_dir(format!("{project_dir}/threads")).expect("mkdir");
    let dir = format!("{project_dir}/threads/t1");
    if with_repo {
        git(
            &repo,
            &["worktree", "add", "--quiet", "-b", BRANCH, &dir, "main"],
        );
        fs::write(format!("{dir}/two"), "two").expect("write");
        git(&dir, &["add", "two"]);
        git(&dir, &["commit", "--quiet", "-m", "two"]);
        git(
            &dir,
            &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
        );
    } else {
        fs::create_dir(&dir).expect("mkdir");
    }
    let head = if with_repo {
        git(&dir, &["rev-parse", "HEAD"])
    } else {
        String::new()
    };
    fs::write(format!("{dir}.handoff.md"), "Left: nothing.").expect("write");
    let gh = fake_gh();
    let spec = project_with(|spec| {
        spec.dir = project_dir.clone();
        spec.repos = if with_repo {
            vec![repo.clone()]
        } else {
            Vec::new()
        };
    });
    let t = setup_with(vec![spec], |deps| {
        deps.gh = Some(gh.binary.to_string_lossy().into_owned());
        deps.sleep_after_ms = Some(60_000);
        if let Some(binary) = &git_binary {
            deps.git = binary.clone();
        }
    });
    t.panes.start_with.set("paused");
    *t.panes.state_hook.borrow_mut() = Some(Rc::new(|_id| Box::pin(async { Some(Ok(WORKING)) })));
    t.storage
        .record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "login".into(),
            repo: with_repo.then(|| repo.clone()),
            dir: dir.clone(),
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
        .expect("record");
    t.storage
        .prepare_thread("t1", with_repo.then_some((BRANCH, "main")))
        .expect("prepare");
    t.storage
        .begin_session(
            "s1",
            t.run_id,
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
        .expect("session");
    t.storage
        .set_thread_state(
            "t1",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some("s1".into()),
                error: None,
            },
        )
        .expect("state");
    R {
        t,
        gh,
        repo,
        remote,
        dir,
        head,
        project_dir,
    }
}

impl R {
    fn branches(&self) -> String {
        git(&self.repo, &["branch", "--list", BRANCH])
    }

    fn worktrees(&self) -> String {
        git(&self.repo, &["worktree", "list", "--porcelain"])
    }

    fn merged(&self) {
        self.gh
            .set(&json!({ "prs": [pr(&[("headRefOid", json!(self.head))])] }));
    }

    async fn resolve(&self, params: Value) -> Result<Value, CallError> {
        self.t
            .threads
            .resolve(Some(&params))
            .await
            .map(|result| result.to_value())
    }

    async fn refused(&self, params: Value) -> CallError {
        self.t
            .threads
            .resolve(Some(&params))
            .await
            .expect_err("refused")
    }

    fn last(&self) -> String {
        self.t.log().last().cloned().unwrap_or_default()
    }

    fn ended(&self) -> Vec<String> {
        self.t.panes.ends.borrow().clone()
    }

    fn state(&self, id: &str) -> ThreadState {
        self.t.thread(id).state
    }

    fn new_thread(&self, id: &str, slug: &str, dir: &str) {
        self.t
            .storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: slug.into(),
                repo: None,
                dir: dir.into(),
                task: "Next.".into(),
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
    }

    /// Run the owner's resolve of `t1` until it waits in `end`, then `during`.
    async fn resolve_during_end(&self, during: impl FnOnce()) -> Result<Value, CallError> {
        let gate = Done::new();
        *self.t.panes.end_gate.borrow_mut() = Some(gate.clone());
        let threads = Rc::clone(&self.t.threads);
        let pending = tokio::task::spawn_local(async move {
            threads
                .resolve(Some(&json!({ "id": "t1" })))
                .await
                .map(|result| result.to_value())
        });
        wait_for(|| !self.ended().is_empty(), 5000).await;
        during();
        gate.finish();
        pending.await.expect("join")
    }
}

fn sqlite(env: &Env, sql: &str) {
    let connection = rusqlite::Connection::open(format!("{}/fleet.sqlite", env.dir)).expect("open");
    connection.execute_batch(sql).expect("sql");
}

// it: resolves a thread whose PR merged at its head: session ended, worktree removed, branch deleted, questions withdrawn, note and reports kept
#[test]
fn resolves_a_thread_whose_pr_merged_at_its_head() {
    run(async {
        let t = setup(None, true);
        t.t.storage
            .record_question(&NewQuestion {
                id: "q1".into(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "t1".into(),
                digest: "q1".into(),
                session_id: None,
                text: "Which?".into(),
                options: Vec::new(),
                created_at: fleet::time::iso_string(fleet::time::now_ms()),
            })
            .expect("question");
        let settings = format!("{}.settings.json", t.dir);
        std::fs::write(&settings, "{}").expect("settings");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert!(!Path::new(&settings).exists());
        assert_eq!(
            t.t.log(),
            vec![
                "thread t1: PR #7 MERGED".to_string(),
                format!(
                    "thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} deleted"
                ),
            ]
        );
        assert_eq!(t.ended(), vec!["s1"]);
        assert!(!Path::new(&t.dir).exists());
        assert!(!t.worktrees().contains(&t.dir));
        assert_eq!(t.branches(), "");
        assert!(Path::new(&format!("{}.handoff.md", t.dir)).exists());
        assert!(Path::new(&format!("{}/reports/r.md", t.project_dir)).exists());
        let thread = t.t.thread("t1");
        assert_eq!(thread.state, ThreadState::Resolved);
        assert_eq!(thread.resolution, Some(ThreadResolution::Merged));
        assert_eq!(thread.resolved_head.as_deref(), Some(t.head.as_str()));
        assert_eq!(thread.kept, None);
        assert_eq!(thread.session_id, None);
        assert_eq!(thread.error, None);
        assert_eq!(t.t.storage.open_thread_question("t1").expect("open"), None);
        assert_eq!(
            t.t.storage
                .question("q1")
                .expect("read")
                .expect("question")
                .status
                .as_str(),
            "withdrawn"
        );
        assert!(
            t.t.storage
                .live_threads(None, 10)
                .expect("live")
                .items
                .is_empty()
        );
        assert!(t.t.storage.kept_threads(10).expect("kept").items.is_empty());
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(t.gh.calls().len(), 1);
        assert!(t.t.fatal.borrow().is_empty());
    });
}

// it: keeps a merged branch with commits after the PR head until the owner resolves it again at that head
#[test]
fn keeps_a_merged_branch_with_commits_after_the_pr_head_until_the_owner_resolves_it_again() {
    run(async {
        let t = setup(None, true);
        fs::write(format!("{}/three", t.dir), "three").expect("write");
        git(&t.dir, &["add", "three"]);
        git(&t.dir, &["commit", "--quiet", "-m", "three"]);
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        let kept = "worktree kept: HEAD is not verified on origin";
        assert_eq!(
            t.last(),
            format!("thread t1 resolved: PR #7 merged; {kept}")
        );
        assert!(Path::new(&t.dir).exists());
        assert!(t.branches().contains(BRANCH));
        let thread = t.t.thread("t1");
        assert_eq!(thread.state, ThreadState::Resolved);
        assert_eq!(thread.kept.as_deref(), Some(kept));
        let ids: Vec<String> =
            t.t.storage
                .kept_threads(10)
                .expect("kept")
                .items
                .into_iter()
                .map(|item| item.id)
                .collect();
        assert_eq!(ids, vec!["t1"]);
        assert_eq!(
            t.t.storage
                .live_threads(None, 10)
                .expect("live")
                .items
                .len(),
            1
        );
        assert_eq!(
            t.resolve(json!({ "id": "t1" })).await.expect("resolve"),
            json!({ "thread": "t1", "resolution": "merged", "kept": kept })
        );
        git(&t.dir, &["reset", "--hard", &t.head]);
        assert_eq!(
            t.resolve(json!({ "id": "t1" })).await.expect("resolve"),
            json!({ "thread": "t1", "resolution": "merged", "kept": null })
        );
        assert_eq!(
            t.last(),
            format!("thread t1 cleaned: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
        assert_eq!(t.branches(), "");
        let again =
            json!({ "thread": "t1", "resolution": "merged", "kept": null, "already": true });
        assert_eq!(
            t.resolve(json!({ "id": "t1" })).await.expect("again"),
            again
        );
        assert_eq!(
            t.resolve(json!({ "id": "login" })).await.expect("by slug"),
            again
        );
        assert_eq!(
            t.resolve(json!({ "id": "p1/login" }))
                .await
                .expect("by ref"),
            again
        );
        assert_eq!(
            t.refused(json!({ "id": "p2/login" })).await.message(),
            "unknown thread p2/login"
        );
    });
}

// it: keeps a closed thread's worktree with changes on the board, then removes it on the owner's retry and keeps the branch
#[test]
fn keeps_a_closed_threads_worktree_with_changes_on_the_board_then_removes_it_on_the_owners_retry() {
    run(async {
        let t = setup(None, true);
        fs::write(format!("{}/draft", t.dir), "wip").expect("write");
        t.gh.set(
            &json!({ "prs": [pr(&[("state", json!("CLOSED")), ("headRefOid", json!(t.head))])] }),
        );
        t.t.threads.pr_sweep().await.expect("sweep");
        let kept = "worktree kept: uncommitted changes";
        assert_eq!(
            t.last(),
            format!("thread t1 resolved: PR #7 closed; {kept}")
        );
        let deps = BoardDeps {
            github_orgs: vec![],
            storage: Rc::clone(&t.t.storage),
            worker: None,
            fleet: FleetSpec {
                timezone: "Europe/Paris".into(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
            pane_state: Rc::new(|_id: &str| Box::pin(async { Ok(PaneStatus::Gone) })),
            blocked_since: Rc::new(|_| None),
            pending: None,
            untrusted: None,
            reviews: None,
            pr_reviews: None,
            routines: None,
            recap_at: Vec::new(),
            prs: None,
            homes: None,
            turns: Default::default(),
            pid: 1,
            started_at: fleet::time::iso_string(fleet::time::now_ms()),
            rss_bytes: Rc::new(|| 0),
            now: None,
            mode: None,
        };
        let board = Snapshot::from_value(board_snapshot(&deps).await.expect("snapshot"))
            .expect("snapshot shape");
        assert_eq!(need_entries(&board), Vec::new());
        let lines = render_board(&board, 200, None).expect("render");
        assert!(
            lines.contains(&"Failed / stopped  1".to_string()),
            "{lines:#?}"
        );
        assert!(
            lines.contains(&"  ! login  Saved work: uncommitted changes".to_string()),
            "{lines:#?}"
        );
        assert!(Path::new(&format!("{}/draft", t.dir)).exists());
        let thread = t.t.thread("t1");
        assert_eq!(thread.resolution, Some(ThreadResolution::Closed));
        assert_eq!(thread.resolved_head, None);
        assert_eq!(thread.kept.as_deref(), Some(kept));
        let again = t.resolve(json!({ "id": "t1" })).await.expect("resolve");
        assert_eq!(again["kept"], kept);
        fs::remove_file(format!("{}/draft", t.dir)).expect("rm");
        assert_eq!(
            t.resolve(json!({ "id": "t1" })).await.expect("resolve"),
            json!({ "thread": "t1", "resolution": "closed", "kept": null })
        );
        assert_eq!(
            t.last(),
            "thread t1 cleaned: PR #7 closed; worktree removed; branch kept"
        );
        assert!(!Path::new(&t.dir).exists());
        assert!(t.branches().contains(BRANCH));
        assert!(t.t.storage.kept_threads(10).expect("kept").items.is_empty());
    });
}

#[test]
fn waits_for_its_turn_to_remove_a_worktree_and_its_branch() {
    run(async {
        for gone in [false, true] {
            let turns = Turns::new(Path::new(&support::keep_dir()));
            let t = setup(Some(turns.git()), true);
            if gone {
                fs::remove_dir_all(&t.dir).expect("rm");
            }
            t.merged();
            turns
                .during(&t.repo, async {
                    t.t.threads.pr_sweep().await.expect("sweep");
                })
                .await;
            assert_eq!(
                t.last(),
                format!(
                    "thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} deleted"
                )
            );
            turns.assert_alone(&["worktree remove", "branch -D"]);
        }
    });
}

// it: resolves a thread whose folder is gone: reads its PR from the repo, removes only its worktree entry and deletes the branch
#[test]
fn resolves_a_thread_whose_folder_is_gone() {
    run(async {
        let t = setup(None, true);
        let other = format!("{}/threads/other", t.project_dir);
        git(
            &t.repo,
            &["worktree", "add", "--quiet", "-b", "other", &other, "main"],
        );
        fs::remove_dir_all(&other).expect("rm");
        fs::remove_dir_all(&t.dir).expect("rm");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(t.gh.calls()[0]["cwd"], json!(t.repo));
        assert_eq!(
            t.last(),
            format!("thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
        assert!(!t.worktrees().contains(&t.dir));
        assert!(t.worktrees().contains(&other));
        assert_eq!(t.branches(), "");
        assert_eq!(git(&t.repo, &["branch", "--list", "other"]), "+ other");
    });
}

// it: counts a branch already gone, and keeps the worktree or the branch on any git failure
#[test]
fn counts_a_branch_already_gone_and_keeps_the_worktree_or_the_branch_on_any_git_failure() {
    run(async {
        let t = setup(None, true);
        git(&t.repo, &["worktree", "remove", &t.dir]);
        fs::create_dir(&t.dir).expect("mkdir");
        fs::write(format!("{}/x", t.dir), "x").expect("write");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert!(
            Regex::new(r"^thread t1 resolved: PR #7 merged; cleanup failed: fatal: not a git repository \(or any of the parent directories\): \.git$")
                .expect("pattern")
                .is_match(&t.last()),
            "{}",
            t.last()
        );
        let u = setup(None, true);
        git(&u.dir, &["checkout", "--quiet", "--detach", "main"]);
        git(&u.repo, &["branch", "-D", BRANCH]);
        u.merged();
        u.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            u.last(),
            format!("thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} gone")
        );
        assert_eq!(u.t.thread("t1").kept, None);
        let w = setup(None, true);
        git(&w.dir, &["checkout", "--quiet", "--detach"]);
        git(
            &w.dir,
            &["commit", "--quiet", "--allow-empty", "-m", "loose"],
        );
        w.merged();
        w.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            w.last(),
            "thread t1 resolved: PR #7 merged; worktree kept: HEAD is not verified on origin"
        );
        assert!(Path::new(&w.dir).exists());
        for (fails, kept) in [
            (
                "worktree remove",
                "cleanup failed: fatal: worktree remove broke",
            ),
            (
                "ls-remote",
                "cleanup failed: cannot verify origin (check connectivity and authentication)",
            ),
            ("for-each-ref", "branch kept: fatal: for-each-ref broke"),
            ("branch -D", "branch kept: fatal: branch -D broke"),
        ] {
            let v = setup(Some(failing_git(fails)), true);
            v.merged();
            v.t.threads.pr_sweep().await.expect("sweep");
            assert_eq!(v.t.thread("t1").kept.as_deref(), Some(kept), "{fails}");
            assert!(v.last().contains(kept), "{fails}: {}", v.last());
        }
        assert!(Path::new(&format!("{}/x", t.dir)).exists());
    });
}

fn wrapped_git(on_remove: &str) -> String {
    let path = format!("{}/git", support::keep_dir());
    fs::write(
        &path,
        format!(
            "#!/bin/sh\ncase \"$*\" in *\"worktree remove\"*) eval last=\\${{$#}}; {on_remove};; esac\nexec {git} \"$@\"\n",
            git = common::git_path()
        ),
    )
    .expect("write git");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn entries(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn moves_the_worktree_aside_before_git_drops_it() {
    run(async {
        let probe = format!("{}/probe", support::keep_dir());
        let t = setup(
            Some(wrapped_git(&format!(
                "if [ -e \"$last\" ]; then echo present > {probe}; else echo moved > {probe}; fi"
            ))),
            true,
        );
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(fs::read_to_string(&probe).expect("probe"), "moved\n");
        assert_eq!(
            t.last(),
            format!("thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
        assert!(!Path::new(&t.dir).exists());
        assert!(!t.worktrees().contains(&t.dir));
    });
}

#[test]
fn deletes_the_moved_worktree_and_fleets_leftovers_in_the_background() {
    run(async {
        let t = setup(None, true);
        let parent = format!("{}/threads", t.project_dir);
        for name in [
            "t9.1.deleting",
            "x.removing",
            "t9.1.removing",
            "notes.deleting",
        ] {
            fs::create_dir(format!("{parent}/{name}")).expect("mkdir");
            fs::write(format!("{parent}/{name}/f"), "f").expect("write");
        }
        let outside = format!("{}/outside", t.project_dir);
        fs::create_dir(&outside).expect("mkdir");
        fs::write(format!("{outside}/f"), "f").expect("write");
        std::os::unix::fs::symlink(&outside, format!("{parent}/t8.2.deleting")).expect("symlink");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        let left = [
            "notes.deleting",
            "t1.handoff.md",
            "t8.2.deleting",
            "t9.1.removing",
            "x.removing",
        ];
        wait_for(|| entries(&parent) == left, 5000).await;
        assert!(Path::new(&format!("{outside}/f")).exists());
        assert!(t.last().contains("worktree removed"), "{}", t.last());
    });
}

#[test]
fn puts_the_worktree_back_when_git_cannot_drop_it() {
    run(async {
        let t = setup(Some(failing_git("worktree remove")), true);
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.t.thread("t1").kept.as_deref(),
            Some("cleanup failed: fatal: worktree remove broke")
        );
        assert!(Path::new(&format!("{}/two", t.dir)).exists());
        assert!(t.worktrees().contains(&t.dir));
        assert_eq!(
            entries(&format!("{}/threads", t.project_dir)),
            ["t1", "t1.handoff.md"]
        );
        let u = setup(
            Some(wrapped_git(&format!(
                "{git} \"$@\"; echo \"fatal: killed late\" >&2; exit 1",
                git = common::git_path()
            ))),
            true,
        );
        u.merged();
        u.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(u.t.thread("t1").kept, None);
        assert!(u.last().contains("worktree removed"), "{}", u.last());
        assert!(!Path::new(&u.dir).exists());
        assert!(!u.worktrees().contains(&u.dir));
    });
}

struct Writable(String);

impl Drop for Writable {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn keeps_the_worktree_in_place_when_it_cannot_move_it_aside() {
    let uid = Command::new("id").arg("-u").output().expect("id");
    if String::from_utf8_lossy(&uid.stdout).trim() == "0" {
        return;
    }
    run(async {
        let t = setup(None, true);
        let parent = format!("{}/threads", t.project_dir);
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).expect("chmod");
        let _writable = Writable(parent.clone());
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        let kept = t.t.thread("t1").kept.expect("kept");
        assert!(
            kept.starts_with("cleanup failed: cannot move it aside: "),
            "{kept}"
        );
        assert!(fleet::daemon::threads::transient_kept(&kept));
        assert!(Path::new(&format!("{}/two", t.dir)).exists());
        assert!(t.worktrees().contains(&t.dir));
        assert_eq!(entries(&parent), ["t1", "t1.handoff.md"]);
    });
}

#[test]
fn takes_back_a_worktree_left_aside_while_git_still_lists_it() {
    run(async {
        let t = setup(None, true);
        let parent = format!("{}/threads", t.project_dir);
        fs::rename(&t.dir, format!("{}.5.removing", t.dir)).expect("rename");
        fs::write(format!("{}.5.removing/three", t.dir), "three").expect("write");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.t.thread("t1").kept.as_deref(),
            Some("worktree kept: uncommitted changes")
        );
        assert_eq!(entries(&parent), ["t1", "t1.handoff.md"]);
        assert!(Path::new(&format!("{}/three", t.dir)).exists());
        fs::remove_file(format!("{}/three", t.dir)).expect("rm");
        t.resolve(json!({ "id": "t1" })).await.expect("resolve");
        assert_eq!(t.t.thread("t1").kept, None);
        wait_for(|| entries(&parent) == ["t1.handoff.md"], 5000).await;
        assert!(!t.worktrees().contains(&t.dir));
    });
}

#[test]
fn keeps_a_worktree_left_aside_once_git_dropped_it() {
    run(async {
        let t = setup(None, true);
        let parent = format!("{}/threads", t.project_dir);
        fs::rename(&t.dir, format!("{}.5.removing", t.dir)).expect("rename");
        git(&t.repo, &["worktree", "prune"]);
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        let kept = t.t.thread("t1").kept.expect("kept");
        assert!(kept.starts_with("cleanup failed: fatal: "), "{kept}");
        assert_eq!(entries(&parent), ["t1", "t1.handoff.md"]);
        assert!(Path::new(&format!("{}/two", t.dir)).exists());
    });
}

#[test]
fn leaves_a_worktree_with_submodules_to_git() {
    run(async {
        let probe = format!("{}/probe", support::keep_dir());
        let t = setup(
            Some(wrapped_git(&format!(
                "if [ -e \"$last\" ]; then echo present > {probe}; else echo moved > {probe}; fi"
            ))),
            true,
        );
        fs::write(format!("{}/.gitmodules", t.dir), "").expect("write");
        git(&t.dir, &["add", ".gitmodules"]);
        git(&t.dir, &["commit", "--quiet", "-m", "modules"]);
        git(
            &t.dir,
            &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
        );
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(fs::read_to_string(&probe).expect("probe"), "moved\n");
        assert!(t.last().contains("worktree removed"), "{}", t.last());
        assert!(!Path::new(&t.dir).exists());
    });
}

// it: keeps a folder thread's folder when the owner resolves it, ignoring noReport
#[test]
fn keeps_a_folder_threads_folder_when_the_owner_resolves_it() {
    run(async {
        let t = setup(None, false);
        assert_eq!(
            t.resolve(json!({ "id": "t1", "noReport": true }))
                .await
                .expect("resolve"),
            json!({ "thread": "t1", "resolution": "owner", "kept": null })
        );
        assert_eq!(
            t.t.log(),
            vec!["thread t1 resolved: by the owner; folder kept"]
        );
        assert!(Path::new(&t.dir).exists());
        assert_eq!(t.ended(), vec!["s1"]);
    });
}

// it: resolves a thread by its slug or project/slug, names the ambiguous ones, live or resolved, and takes an id over a slug
#[test]
fn resolves_a_thread_by_its_slug_or_project_slug_names_the_ambiguous_ones_and_takes_an_id_over_a_slug()
 {
    run(async {
        let t = setup(None, false);
        let error = t.refused(json!({ "id": "ghost" })).await;
        assert!(matches!(error, CallError::Range(_)), "{error:?}");
        assert_eq!(error.message(), "unknown thread ghost");
        let error = t.refused(json!({ "id": "p2/login" })).await;
        assert_eq!(error.message(), "unknown thread p2/login");
        t.new_thread("t2", "login", &format!("{}/threads/t2", t.project_dir));
        t.t.storage
            .set_thread_state("t2", ThreadState::Working, &ThreadFields::default())
            .expect("state");
        let error = t.refused(json!({ "id": "p1/login" })).await;
        assert!(matches!(error, CallError::Range(_)), "{error:?}");
        assert_eq!(
            error.message(),
            "thread p1/login is ambiguous: p1/login (t1), p1/login (t2)"
        );
        assert_eq!(
            t.refused(json!({ "id": "login" })).await.message(),
            "thread login is ambiguous: p1/login (t1), p1/login (t2)"
        );
        t.new_thread("t3", "t1", &format!("{}/threads/t3", t.project_dir));
        t.t.storage
            .set_thread_state("t3", ThreadState::Working, &ThreadFields::default())
            .expect("state");
        assert_eq!(
            t.resolve(json!({ "id": "t1" })).await.expect("resolve")["thread"],
            "t1"
        );
        assert_eq!(t.state("t1"), ThreadState::Resolved);
        assert_ne!(t.state("t3"), ThreadState::Resolved);
        assert_eq!(
            t.resolve(json!({ "id": "p1/t1" })).await.expect("resolve")["thread"],
            "t3"
        );
        assert_eq!(t.state("t3"), ThreadState::Resolved);
        assert_eq!(
            t.resolve(json!({ "id": "login" })).await.expect("resolve")["thread"],
            "t2"
        );
        let again = t.resolve(json!({ "id": "login" })).await.expect("again");
        assert_eq!(again["already"], true);
        assert_eq!(again["thread"], "t2");
        t.t.storage
            .record_thread(&NewThread {
                id: "t4".into(),
                project: "p2".into(),
                slug: "login".into(),
                repo: None,
                dir: format!("{}/threads/t4", t.project_dir),
                task: "Next.".into(),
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
        t.t.storage
            .set_thread_state("t4", ThreadState::Working, &ThreadFields::default())
            .expect("state");
        t.t.storage
            .resolve_thread(
                "t4",
                &Resolved {
                    resolution: ThreadResolution::Owner,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve")
            .expect("resolved");
        let error = t.refused(json!({ "id": "login" })).await;
        assert!(matches!(error, CallError::Range(_)), "{error:?}");
        assert_eq!(
            error.message(),
            "thread login is ambiguous: p1/login, p2/login"
        );
        assert_eq!(
            t.resolve(json!({ "id": "p2/login" }))
                .await
                .expect("by ref")["thread"],
            "t4"
        );
    });
}

// it: keeps the branch of a thread the owner resolves, also while paused
#[test]
fn keeps_the_branch_of_a_thread_the_owner_resolves_also_while_paused() {
    run(async {
        let t = setup(None, true);
        t.t.storage.set_paused(true).expect("pause");
        let resolved = t.resolve(json!({ "id": "t1" })).await.expect("resolve");
        assert_eq!(resolved["resolution"], "owner");
        assert_eq!(resolved["kept"], Value::Null);
        assert_eq!(
            t.t.log(),
            vec!["thread t1 resolved: by the owner; worktree removed; branch kept"]
        );
        assert!(t.branches().contains(BRANCH));
        assert_eq!(t.t.thread("t1").resolved_head, None);
    });
}

// it: leaves the thread as it is when its session cannot close, logged once in a row, and gives the owner the error
#[test]
fn leaves_the_thread_as_it_is_when_its_session_cannot_close_and_gives_the_owner_the_error() {
    run(async {
        let t = setup(None, true);
        *t.t.panes.end_error.borrow_mut() = Some("herdr down".into());
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.t.log(),
            vec![
                "thread t1: PR #7 MERGED",
                "thread t1: cannot resolve: cannot close its session: herdr down",
            ]
        );
        assert_eq!(
            t.refused(json!({ "id": "t1" })).await.message(),
            "cannot close its session: herdr down"
        );
        assert_eq!(t.state("t1"), ThreadState::Working);
        assert!(Path::new(&t.dir).exists());
        *t.t.panes.end_error.borrow_mut() = None;
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(t.state("t1"), ThreadState::Resolved);
        assert!(t.t.fatal.borrow().is_empty());
    });
}

async fn resolve_while_busy(
    wait_ms: u64,
    release_ms: u64,
    waits: bool,
) -> (
    Result<ThreadResolveResult, String>,
    Result<ThreadResolveResult, String>,
) {
    let t = setup(None, true);
    let threads = (t.t.restart)(&|deps| deps.busy_wait_ms = Some(wait_ms));
    let gate = Done::new();
    *t.t.panes.end_gate.borrow_mut() = Some(gate.clone());
    let first = {
        let threads = Rc::clone(&threads);
        tokio::task::spawn_local(async move { threads.resolve(Some(&json!({ "id": "t1" }))).await })
    };
    wait_for(|| !t.ended().is_empty(), 5000).await;
    tokio::task::spawn_local(async move {
        tokio::time::sleep(Duration::from_millis(release_ms)).await;
        gate.finish();
    });
    let params = json!({ "id": "t1" });
    let second = tokio::time::timeout(Duration::from_secs(10), async {
        if waits {
            threads
                .resolve_for(&fleet::peer::caller::Caller::Owner, Some(&params))
                .await
        } else {
            threads.resolve(Some(&params)).await
        }
    })
    .await
    .expect("bounded wait");
    let first = first.await.expect("join");
    let message = |error: CallError| error.message().to_string();
    (first.map_err(message), second.map_err(message))
}

// it: waits for a busy thread before an owner's resolve, refuses past the wait, and never waits for an internal resolve
#[test]
fn waits_for_a_busy_thread_before_resolving_it_and_refuses_past_the_wait() {
    run(async {
        let busy = Some("thread t1 is busy; try again");
        let (first, second) = resolve_while_busy(5_000, 200, true).await;
        assert_eq!(
            first.expect("first").resolution,
            Some(ThreadResolution::Owner)
        );
        assert!(second.expect("second").already);
        let (first, second) = resolve_while_busy(100, 1_000, true).await;
        assert_eq!(
            first.expect("first").resolution,
            Some(ThreadResolution::Owner)
        );
        assert_eq!(second.err().as_deref(), busy);
        let started = std::time::Instant::now();
        let (_, second) = resolve_while_busy(5_000, 200, false).await;
        assert_eq!(second.err().as_deref(), busy);
        assert!(started.elapsed() < Duration::from_secs(5));
    });
}

/// The owner asked for the review `t1` runs.
fn asked_review(storage: &Storage) {
    storage
        .insert_slack_review(&SlackReview {
            thread: "t1".into(),
            channel: String::new(),
            root_ts: String::new(),
            request_ts: "local-1".into(),
            repo: "o/r".into(),
            number: 7,
            head: "a".repeat(40),
            reviewer: "me".into(),
            own: false,
            baseline_review: 0,
            executor: SlackReviewExecutor::Thread,
            receipt: None,
            created_at: "2026-12-22T10:00:00.000Z".into(),
            verify_started_at: None,
            result: None,
            reaction: "pending".into(),
            reacted_at: None,
        })
        .expect("review");
}

/// The next attempt of that review runs in `t2`.
fn move_review(database: &str) {
    rusqlite::Connection::open(database)
        .expect("open")
        .execute_batch(
            "UPDATE slack_reviews SET thread = 't2';
             INSERT INTO slack_review_retries (thread, attempt, result, earlier) VALUES ('t2', 1, '', '[\"t1\"]');",
        )
        .expect("move");
}

// it: a stop by the identifier the review first had reaches the discussion that runs it now, from
// the command and from the Slack button; a discard stays on the discussion it names
#[test]
fn a_stop_by_the_first_identifier_reaches_the_running_review() {
    run(async {
        for (button, discard) in [(true, false), (false, false), (false, true)] {
            let t = setup(None, false);
            t.new_thread("t2", "next", &format!("{}/threads/t2", t.project_dir));
            fs::create_dir_all(format!("{}/threads/t2", t.project_dir)).expect("mkdir");
            t.t.storage
                .set_thread_state("t2", ThreadState::Working, &ThreadFields::default())
                .expect("state");
            asked_review(&t.t.storage);
            let threads = (t.t.restart)(&|_| {});
            threads
                .resolve(Some(&json!({ "id": "t1", "noReport": true })))
                .await
                .expect("first");
            move_review(&format!("{}/fleet.sqlite", t.t.dir));
            let asked = json!({ "id": "t1", "noReport": true, "discard": discard });
            let stopped = if button {
                threads.resolve(Some(&asked)).await
            } else {
                let owner = fleet::peer::caller::Caller::Owner;
                threads.resolve_for(&owner, Some(&asked)).await
            };
            let next = if discard {
                ThreadState::Working
            } else {
                assert_eq!(stopped.expect("stop").thread, "t2");
                ThreadState::Resolved
            };
            assert_eq!(t.state("t2"), next, "{button} {discard}");
        }
    });
}

// it: a discard of the kept folder of a review that starts again by itself does not stop it
#[test]
fn a_discard_does_not_stop_a_review_that_starts_again() {
    run(async {
        let t = setup(None, false);
        asked_review(&t.t.storage);
        let threads = (t.t.restart)(&|_| {});
        threads
            .resolve(Some(&json!({ "id": "t1", "noReport": true })))
            .await
            .expect("first");
        rusqlite::Connection::open(format!("{}/fleet.sqlite", t.t.dir))
            .expect("open")
            .execute(
                "UPDATE threads SET kept = 'worktree kept: x', resolve_reason = 'retried' WHERE id = 't1'",
                [],
            )
            .expect("kept");
        for discard in [true, false] {
            threads
                .resolve(Some(&json!({ "id": "t1", "discard": discard })))
                .await
                .expect("again");
            let reason = t.t.thread("t1").resolve_reason;
            let expected = if discard { "retried" } else { "abandoned" };
            assert_eq!(reason.as_deref(), Some(expected));
        }
    });
}

// it: an owner's stop of a review asked again after a push also stops the review of that push; the
// follow-up of earlier findings goes on, and a discard stops neither
#[test]
fn a_stop_ends_the_follow_up_of_a_review_asked_again() {
    run(async {
        // The review whose findings opened a follow-up in the Slack thread of the request.
        let (none, same, earlier) = (None, Some("t1"), Some("t0"));
        for (button, discard, ended, findings, open) in [
            (false, false, false, none, 0),
            (true, false, false, none, 0),
            (false, false, true, none, 0),
            (false, false, false, same, 1),
            (false, false, false, earlier, 1),
            (false, true, true, none, 1),
        ] {
            let case = format!("{button} {discard} {ended} {findings:?}");
            let t = setup(None, false);
            asked_review(&t.t.storage);
            let row = t.t.storage.slack_review("t1").expect("row").expect("t1");
            if let Some(thread) = findings {
                let reviewed = SlackReview {
                    thread: thread.into(),
                    channel: "C1".into(),
                    root_ts: "1.0".into(),
                    request_ts: "1.1".into(),
                    ..row.clone()
                };
                t.t.storage
                    .open_review_followup(&reviewed, 1, 1)
                    .expect("findings");
            }
            let asked = SlackReview {
                channel: "C1".into(),
                root_ts: "1.0".into(),
                request_ts: "1.2".into(),
                head: "b".repeat(40),
                ..row
            };
            t.t.storage
                .hasten_slack_review_retry(&asked, "2026-12-22T10:01:00.000Z")
                .expect("asked");
            let followups = || t.t.storage.open_review_followups().expect("open").len();
            assert_eq!(followups(), 1, "{case}");
            let threads = (t.t.restart)(&|_| {});
            if ended {
                rusqlite::Connection::open(format!("{}/fleet.sqlite", t.t.dir))
                    .expect("open")
                    .execute(
                        "UPDATE threads SET state = 'resolved', kept = 'worktree kept: x', resolve_reason = 'retried' WHERE id = 't1'",
                        [],
                    )
                    .expect("ended");
            }
            let params = json!({ "id": "t1", "noReport": true, "discard": discard });
            if button {
                threads.resolve(Some(&params)).await
            } else {
                let owner = fleet::peer::caller::Caller::Owner;
                threads.resolve_for(&owner, Some(&params)).await
            }
            .expect("stop");
            assert_eq!(followups(), open, "{case}");
        }
    });
}

// it: an owner's stop that waited while its review moved to a new discussion stops that one
#[test]
fn a_stop_follows_the_review_that_moved_while_it_waited() {
    run(async {
        for moves in [true, false] {
            let t = setup(None, false);
            t.new_thread("t2", "next", &format!("{}/threads/t2", t.project_dir));
            fs::create_dir_all(format!("{}/threads/t2", t.project_dir)).expect("mkdir");
            t.t.storage
                .set_thread_state("t2", ThreadState::Working, &ThreadFields::default())
                .expect("state");
            asked_review(&t.t.storage);
            let threads = (t.t.restart)(&|deps| deps.busy_wait_ms = Some(5_000));
            let gate = Done::new();
            *t.t.panes.end_gate.borrow_mut() = Some(gate.clone());
            let first = {
                let threads = Rc::clone(&threads);
                tokio::task::spawn_local(async move {
                    threads.resolve(Some(&json!({ "id": "t1" }))).await
                })
            };
            wait_for(|| !t.ended().is_empty(), 5000).await;
            let database = format!("{}/fleet.sqlite", t.t.dir);
            tokio::task::spawn_local(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if moves {
                    move_review(&database);
                }
                gate.finish();
            });
            let stopped = tokio::time::timeout(
                Duration::from_secs(10),
                threads.resolve_for(
                    &fleet::peer::caller::Caller::Owner,
                    Some(&json!({ "id": "t1", "noReport": true })),
                ),
            )
            .await
            .expect("bounded wait")
            .expect("stop");
            first.await.expect("join").expect("first");
            assert_eq!(stopped.thread, if moves { "t2" } else { "t1" });
            assert_eq!(stopped.already, !moves);
            let next = if moves {
                ThreadState::Resolved
            } else {
                ThreadState::Working
            };
            assert_eq!(t.state("t2"), next);
        }
    });
}

// it: refuses the owner's call for a bad param, an unknown, starting, busy or stopping thread
#[test]
fn refuses_the_owners_call_for_a_bad_param_an_unknown_starting_busy_or_stopping_thread() {
    run(async {
        let t = setup(None, true);
        let error = t.refused(json!({ "id": "t1", "force": true })).await;
        assert!(matches!(error, CallError::Other(_)), "{error:?}");
        assert_eq!(
            error.message(),
            "thread-resolve takes only id, noReport, reason and discard"
        );
        let error = t.refused(json!({ "id": "t1", "noReport": "yes" })).await;
        assert!(matches!(error, CallError::Other(_)), "{error:?}");
        assert_eq!(error.message(), "noReport must be a boolean");
        let _ = t.refused(json!({})).await;
        let error = t.refused(json!({ "id": "t9" })).await;
        assert!(matches!(error, CallError::Range(_)), "{error:?}");
        assert_eq!(error.message(), "unknown thread t9");
        let gate = Done::new();
        *t.t.panes.end_gate.borrow_mut() = Some(gate.clone());
        let first = {
            let threads = Rc::clone(&t.t.threads);
            tokio::task::spawn_local(
                async move { threads.resolve(Some(&json!({ "id": "t1" }))).await },
            )
        };
        wait_for(|| !t.ended().is_empty(), 5000).await;
        assert_eq!(
            t.refused(json!({ "id": "t1" })).await.message(),
            "thread t1 is busy; try again"
        );
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert!(t.gh.calls().is_empty());
        gate.finish();
        let first = first.await.expect("join").expect("resolve");
        assert_eq!(first.resolution, Some(ThreadResolution::Owner));
        t.new_thread("t2", "next", &format!("{}/threads/t2", t.project_dir));
        assert_eq!(
            t.refused(json!({ "id": "t2" })).await.message(),
            "thread t2 is starting"
        );
        t.t.storage
            .set_thread_state(
                "t2",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("boom".into()),
                },
            )
            .expect("fail");
        t.t.stopping.set(true);
        assert_eq!(
            t.refused(json!({ "id": "t2" })).await.message(),
            "daemon stopped"
        );
        t.t.stopping.set(false);
        let resolved = t.resolve(json!({ "id": "t2" })).await.expect("resolve");
        assert_eq!(resolved["resolution"], "owner");
        let thread = t.t.thread("t2");
        assert_eq!(thread.state, ThreadState::Resolved);
        assert_eq!(thread.error, None);
    });
}

// it: skips a thread the owner resolved during the PR sweep, and a thread whose resolution storage refused
#[test]
fn skips_a_thread_the_owner_resolved_during_the_pr_sweep_and_a_thread_whose_resolution_storage_refused()
 {
    run(async {
        let t = setup(None, true);
        t.new_thread("t0", "first", &t.project_dir);
        t.t.storage
            .prepare_thread("t0", Some(("fleet/t0-first", "main")))
            .expect("prepare");
        t.t.storage
            .set_thread_state("t0", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        // The TS spies `prThreads` to list t0 before t1; the same order comes
        // from an earlier creation time of t0.
        sqlite(
            &t.t,
            "UPDATE threads SET created_at = '2000-01-01T00:00:00.000Z' WHERE id = 't0'",
        );
        t.gh.set(&json!({ "prs": [pr(&[("headRefOid", json!(t.head))])], "delayMs": 300 }));
        let sweep = {
            let threads = Rc::clone(&t.t.threads);
            tokio::task::spawn_local(async move { threads.pr_sweep().await })
        };
        wait_for(|| t.gh.calls().len() == 1, 5000).await;
        t.resolve(json!({ "id": "t1" })).await.expect("resolve");
        sweep.await.expect("join").expect("sweep");
        let log = t.t.log();
        let resolved: Vec<&String> = log
            .iter()
            .filter(|line| line.starts_with("thread t1 resolved"))
            .collect();
        assert_eq!(
            resolved,
            vec!["thread t1 resolved: by the owner; worktree removed; branch kept"]
        );
        assert!(!log.iter().any(|line| line.starts_with("thread t1 cleaned")));
        assert!(!log.contains(&"thread t1: PR #7 MERGED".to_string()));
        assert_eq!(t.t.thread("t1").pr, None);
        // The TS mocks `resolveThread` to answer null; the same answer comes
        // from the thread changing under the owner's resolve, during the end
        // of its session. "is working" cannot be reproduced without the spy:
        // the thread is then starting.
        let u = setup(None, false);
        let error = u
            .resolve_during_end(|| {
                u.t.storage
                    .set_thread_state("t1", ThreadState::Starting, &ThreadFields::default())
                    .expect("starting");
            })
            .await
            .expect_err("refused");
        assert_eq!(error.message(), "thread t1 is starting");
        assert!(u.t.log().is_empty());
        let v = setup(None, false);
        let already = v
            .resolve_during_end(|| {
                v.t.storage
                    .resolve_thread(
                        "t1",
                        &Resolved {
                            resolution: ThreadResolution::Owner,
                            head: None,
                            kept: None,
                        },
                    )
                    .expect("resolve")
                    .expect("resolved");
            })
            .await
            .expect("already");
        assert_eq!(
            already,
            json!({ "thread": "t1", "resolution": "owner", "kept": null, "already": true })
        );
    });
}

// it: leaves a starting thread alone, and leaves the thread when the daemon stops during its PR read
#[test]
fn leaves_a_starting_thread_alone_and_leaves_the_thread_when_the_daemon_stops_during_its_pr_read() {
    run(async {
        let t = setup(None, true);
        // The TS spies `prThreads` to feed a starting thread t2 to the sweep;
        // the real query never returns one, so t2 is a sleeping thread whose
        // PR read finds nothing, first in the order like the spy's.
        t.new_thread("t2", "next", &t.project_dir);
        t.t.storage
            .prepare_thread("t2", Some(("fleet/t2-next", "main")))
            .expect("prepare");
        t.t.storage
            .set_thread_state("t2", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        sqlite(
            &t.t,
            "UPDATE threads SET created_at = '2000-01-01T00:00:00.000Z' WHERE id = 't2'",
        );
        t.gh.set(&json!({
            "prs": [pr(&[("headRefOid", json!(t.head))])],
            "delayMs": 300,
            "routes": [{ "argv": ["pr", "list", "--head", "fleet/t2-next"], "stdout": "[]" }],
        }));
        let sweep = {
            let threads = Rc::clone(&t.t.threads);
            tokio::task::spawn_local(async move { threads.pr_sweep().await })
        };
        wait_for(|| t.gh.calls().len() == 2, 5000).await;
        t.t.stopping.set(true);
        sweep.await.expect("join").expect("sweep");
        let calls = t.gh.calls();
        let asked = calls.iter().map(|call| call["argv"][3].as_str());
        assert!(asked.eq([Some("fleet/t2-next"), Some(BRANCH)]), "{calls:?}");
        assert_eq!(t.state("t2"), ThreadState::Sleeping);
        assert_eq!(t.state("t1"), ThreadState::Working);
        assert!(t.ended().is_empty());
        assert!(Path::new(&t.dir).exists());
        assert!(!t.t.log().iter().any(|line| line.contains("resolved")));
    });
}

// it: reports a storage error of the resolution as fatal through the PR sweep
#[test]
fn reports_a_storage_error_of_the_resolution_as_fatal_through_the_pr_sweep() {
    run(async {
        let t = setup(None, true);
        // The TS makes `resolveThread` throw; a trigger makes the real
        // statement fail the same way.
        sqlite(
            &t.t,
            "CREATE TRIGGER broken BEFORE UPDATE ON threads WHEN NEW.state = 'resolved' BEGIN SELECT RAISE(ABORT, 'broken'); END",
        );
        t.merged();
        let error = t.t.threads.pr_sweep().await.expect_err("storage error");
        assert!(matches!(error, CallError::Storage(_)), "{error:?}");
        assert_eq!(error.message(), "storage: resolve thread: broken");
        let u = setup(None, true);
        *u.t.panes.end_failures.borrow_mut() =
            std::collections::VecDeque::from([fixtures::storage_error()]);
        u.merged();
        let error = u.t.threads.pr_sweep().await.expect_err("storage error");
        assert!(matches!(error, CallError::Storage(_)), "{error:?}");
    });
}

// it: resolves a folder thread for the owner over the socket and drops it from the context
#[test]
fn resolves_a_folder_thread_for_the_owner_over_the_socket_and_drops_it_from_the_context() {
    run(async {
        let project_dir = support::keep_dir();
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = fixtures::bound_herdr(&fake.binary, &fake.dir);
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                node_path().display(),
                herdr.display(),
                harness.display()
            )),
            agents: None,
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {project_dir}\nthreadHarness:\n  kind: claude"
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
        let prefix = format!("thread {id} started");
        wait_for(
            || lines.borrow().iter().any(|line| line.starts_with(&prefix)),
            20_000,
        )
        .await;
        assert_eq!(
            owner(json!({ "method": "thread-resolve", "params": { "id": id } })).await,
            json!({ "ok": true, "result": { "thread": id, "resolution": "owner", "kept": null } })
        );
        assert!(
            lines
                .borrow()
                .contains(&format!("thread {id} resolved: by the owner; folder kept"))
        );
        let context = owner(json!({ "method": "context", "params": { "project": "p1" } })).await;
        assert_eq!(context["result"]["threads"], json!([]));
        let again = owner(json!({ "method": "thread-resolve", "params": { "id": id } })).await;
        assert_eq!(
            again,
            json!({ "ok": true, "result": { "thread": id, "resolution": "owner", "kept": null, "already": true } })
        );
        daemon.stop().await.expect("stop");
    });
}

const RESOLVE_REFUSED: &str = "; ask chief-of-staff or the owner with `fleet question`";

struct Crew {
    t: R,
}

impl Crew {
    fn new() -> Crew {
        let t = setup(None, false);
        t.t.storage.set_specialists([
            ("backend".to_string(), Vec::new()),
            ("other".to_string(), Vec::new()),
        ]);
        for (id, agent) in [
            ("sp-a", "backend"),
            ("sp-b", "other"),
            ("chief", "chief-of-staff"),
        ] {
            t.t.storage
                .begin_session(id, t.t.run_id, "claude", None, Some(agent), None, None)
                .expect("session");
        }
        let crew = Crew { t };
        crew.thread("by-a", "sp-a", None);
        crew.thread("by-b", "sp-b", None);
        for (id, session) in [("c1", "cs1"), ("c2", "cs2")] {
            crew.thread(id, "owner", None);
            crew.t.t.session(session, id, id);
            crew.working(id, session);
        }
        crew.thread("w1", "owner", Some("c1"));
        crew.thread("w2", "owner", Some("c2"));
        crew.thread("top", "owner", None);
        crew
    }

    fn thread(&self, id: &str, created_by: &str, parent: Option<&str>) {
        self.thread_named(id, id, created_by, parent);
    }

    fn thread_named(&self, id: &str, slug: &str, created_by: &str, parent: Option<&str>) {
        let dir = format!("{}/threads/{id}", self.t.project_dir);
        fs::create_dir_all(&dir).expect("mkdir");
        self.t
            .t
            .storage
            .record_thread(&NewThread {
                id: id.into(),
                project: "p1".into(),
                slug: slug.into(),
                repo: None,
                dir,
                task: "Next.".into(),
                created_by: created_by.into(),
                kind: None,
                parent: parent.map(str::to_string),
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record");
        self.t
            .t
            .storage
            .set_thread_state(
                id,
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("boom".into()),
                },
            )
            .expect("fail");
    }

    fn working(&self, id: &str, session: &str) {
        self.t
            .t
            .storage
            .set_thread_state(
                id,
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some(session.into()),
                    error: None,
                },
            )
            .expect("working");
    }

    async fn resolve(&self, session: &str, id: &str) -> Result<Value, String> {
        self.t
            .t
            .threads
            .resolve_for(&as_session(session), Some(&json!({ "id": id })))
            .await
            .map(|result| result.to_value())
            .map_err(|error| error.message().to_string())
    }

    async fn allowed(&self, session: &str, id: &str) {
        let resolved = self.resolve(session, id).await.expect("resolves");
        assert_eq!(resolved["thread"], id);
        assert_eq!(self.t.state(id), ThreadState::Resolved);
    }

    async fn refused(&self, session: &str, id: &str, who: &str, what: &str) {
        let before = self.t.t.thread(id);
        assert_eq!(
            self.resolve(session, id).await,
            Err(format!(
                "thread resolve refused: {who} resolves only {what}{RESOLVE_REFUSED}"
            ))
        );
        let after = self.t.t.thread(id);
        assert_eq!(after.state, before.state);
        assert_ne!(after.state, ThreadState::Resolved);
        assert_eq!(after.resolution, before.resolution);
        assert_eq!(after.error, before.error);
        assert!(self.t.ended().is_empty());
    }
}

// it: lets a specialist resolve a thread it started and refuses one it did not
#[test]
fn a_specialist_resolves_only_the_threads_it_started() {
    run(async {
        let crew = Crew::new();
        crew.refused(
            "sp-a",
            "by-b",
            "specialist backend",
            "the threads it started",
        )
        .await;
        crew.refused(
            "sp-a",
            "top",
            "specialist backend",
            "the threads it started",
        )
        .await;
        crew.refused("sp-a", "w1", "specialist backend", "the threads it started")
            .await;
        crew.allowed("sp-a", "by-a").await;
    });
}

// it: refuses a specialist the resolved thread a slug names when it did not start it
#[test]
fn refuses_a_specialist_a_resolved_thread_it_did_not_start_by_its_slug() {
    run(async {
        let crew = Crew::new();
        crew.allowed("chief", "by-b").await;
        for reference in ["p1/by-b", "by-b"] {
            assert_eq!(
                crew.resolve("sp-a", reference).await,
                Err(format!(
                    "thread resolve refused: specialist backend resolves only the threads it started{RESOLVE_REFUSED}"
                ))
            );
        }
        crew.thread_named("new", "by-b", "sp-a", None);
        crew.allowed("sp-a", "new").await;
        let again = crew.resolve("sp-a", "p1/by-b").await.expect("latest");
        assert_eq!(again["already"], true);
        assert_eq!(again["thread"], "new");
        assert!(crew.resolve("sp-b", "p1/by-b").await.is_err());
    });
}

// it: lets a coordinator resolve its own worker and refuses any other thread
#[test]
fn a_coordinator_resolves_only_its_workers() {
    run(async {
        let crew = Crew::new();
        crew.refused("cs1", "w2", "coordinator c1", "its workers")
            .await;
        crew.refused("cs1", "top", "coordinator c1", "its workers")
            .await;
        crew.refused("cs1", "c1", "coordinator c1", "its workers")
            .await;
        crew.refused("cs1", "by-a", "coordinator c1", "its workers")
            .await;
        crew.allowed("cs1", "w1").await;
    });
}

// it: lets the chief resolve any thread
#[test]
fn the_chief_and_the_owner_resolve_any_thread() {
    run(async {
        let crew = Crew::new();
        crew.allowed("chief", "by-a").await;
        crew.allowed("chief", "w2").await;
        let owner = crew
            .t
            .t
            .threads
            .resolve_for(
                &fleet::peer::caller::Caller::Owner,
                Some(&json!({ "id": "top" })),
            )
            .await
            .expect("owner resolves");
        assert_eq!(owner.to_value()["thread"], "top");
    });
}

// it: binds the resolve to the thread the check approved, not to a reference reused during the wait
#[test]
fn the_resolve_acts_on_the_thread_the_check_approved() {
    run(async {
        let mut crew = Crew::new();
        crew.t.t.threads = (crew.t.t.restart)(&|deps| deps.busy_wait_ms = Some(5_000));
        crew.t.t.session("active", "by-a", "by-a");
        crew.working("by-a", "active");
        let gate = Done::new();
        *crew.t.t.panes.end_gate.borrow_mut() = Some(gate.clone());
        let threads = Rc::clone(&crew.t.t.threads);
        let first = tokio::task::spawn_local(async move {
            threads.resolve(Some(&json!({ "id": "by-a" }))).await
        });
        wait_for(|| !crew.t.ended().is_empty(), 5000).await;
        let second = crew.resolve("sp-a", "p1/by-a");
        tokio::pin!(second);
        tokio::select! {
            biased;
            result = &mut second => panic!("should wait: {result:?}"),
            () = tokio::task::yield_now() => {}
        }
        crew.thread_named("next", "by-a", "sp-b", None);
        gate.finish();
        first.await.expect("join").expect("first");
        let again = second.await.expect("second");
        assert_eq!(again["thread"], "by-a");
        assert_eq!(again["already"], true);
        assert_eq!(crew.t.state("next"), ThreadState::Failed);
    });
}

// it: refuses a worker session its own thread
#[test]
fn a_worker_session_does_not_resolve_even_its_own_thread() {
    run(async {
        let crew = Crew::new();
        crew.t.t.session("ws1", "w1", "w1");
        crew.working("w1", "ws1");
        let error = crew.resolve("ws1", "w1").await.expect_err("refused");
        assert!(
            error.starts_with("thread resolve refused: only the owner,"),
            "{error}"
        );
        assert_eq!(crew.t.state("w1"), ThreadState::Working);
    });
}

// it: removes a worktree under the threads root when its PR merges, keeps it with changes, and leaves the project folder's reports and note in place
#[test]
fn removes_the_worktree_of_a_project_with_whitespace_from_the_threads_root_and_keeps_a_dirty_one() {
    run(async {
        let repos = support::repos();
        let base = support::keep_dir();
        let project_dir = format!("{base}/my projects/p1");
        fs::create_dir_all(format!("{project_dir}/reports")).expect("mkdir");
        let root = format!("{base}/root");
        let gh = fake_gh();
        let spec = project_with(|spec| {
            spec.dir = project_dir.clone();
            spec.repos = vec![repos.clone.clone()];
        });
        let t = setup_with(vec![spec], |deps| {
            deps.gh = Some(gh.binary.to_string_lossy().into_owned());
            deps.sleep_after_ms = Some(60_000);
            deps.threads_root = Some(root.clone());
        });
        *t.panes.state_hook.borrow_mut() =
            Some(Rc::new(|_id| Box::pin(async { Some(Ok(WORKING)) })));
        let began = t
            .threads
            .start(
                &fleet::peer::caller::Caller::Owner,
                Some(&json!({ "project": "p1", "slug": "login", "task": "Fix." })),
            )
            .await
            .expect("start");
        let dir = began.dir.clone();
        assert_eq!(dir, format!("{root}/p1/{}", began.thread));
        git(&dir, &["commit", "--quiet", "--allow-empty", "-m", "two"]);
        git(
            &dir,
            &[
                "push",
                "--quiet",
                "origin",
                "HEAD:refs/heads/whitespace-fixture",
            ],
        );
        git(
            &dir,
            &["push", "--quiet", "origin", "HEAD:refs/pull/7/head"],
        );
        fs::write(format!("{dir}.handoff.md"), "Finished.").expect("note");
        fs::write(format!("{dir}/draft"), "wip").expect("write");
        let head = git(&dir, &["rev-parse", "HEAD"]);
        let found = pr(&[
            ("headRefName", json!(began.branch)),
            ("headRefOid", json!(head)),
        ]);
        gh.set(&json!({ "prs": [found] }));
        t.threads.pr_sweep().await.expect("sweep");
        let last = || t.log().last().cloned().unwrap_or_default();
        assert!(
            last().ends_with("worktree kept: uncommitted changes"),
            "{}",
            last()
        );
        assert!(Path::new(&dir).exists());
        fs::remove_file(format!("{dir}/draft")).expect("rm");
        t.threads
            .resolve(Some(&json!({ "id": began.thread })))
            .await
            .expect("resolve");
        assert!(last().contains("worktree removed"), "{}", last());
        assert!(!Path::new(&dir).exists());
        assert!(!git(&repos.clone, &["worktree", "list"]).contains(&dir));
        assert!(Path::new(&format!("{project_dir}/reports")).is_dir());
    });
}

// it: ends the kept pane of a sleeping thread at its resolve
#[test]
fn ends_the_kept_pane_of_a_sleeping_thread_at_its_resolve() {
    run(async {
        let t = setup(None, true);
        t.t.storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .expect("sleep");
        t.resolve(json!({ "id": "t1" })).await.expect("resolve");
        assert_eq!(t.ended(), vec!["s1"]);
        assert_eq!(t.state("t1"), ThreadState::Resolved);
    });
}

type Arrange = Box<dyn Fn(&R)>;

fn exclude(t: &R, lines: &str) {
    fs::write(format!("{}/.git/info/exclude", t.repo), lines).expect("exclude");
}

fn plan(dir: &str, name: &str, text: &str) {
    fs::create_dir_all(format!("{dir}/docs/plan")).expect("mkdir");
    fs::write(format!("{dir}/docs/plan/{name}"), text).expect("write");
}

fn fifo(path: &str) {
    assert!(
        Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("mkfifo")
            .success()
    );
}

// it: copies the ignored plan archives of a merged thread into its repo, then removes the worktree
#[test]
fn copies_the_ignored_plan_archives_of_a_merged_thread_into_its_repo_then_removes_the_worktree() {
    run(async {
        let t = setup(None, true);
        exclude(&t, "/docs/plan/\n");
        plan(&t.dir, "20261027-new.md", "new");
        plan(&t.dir, "20261026-same.md", "same");
        plan(&t.repo, "20261026-same.md", "same");
        plan(&t.dir, ".DS_Store", "finder");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.last(),
            format!("thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
        assert!(!Path::new(&t.dir).exists());
        let read = |name: &str| fs::read_to_string(format!("{}/docs/plan/{name}", t.repo));
        assert_eq!(read("20261027-new.md").expect("new"), "new");
        assert_eq!(read("20261026-same.md").expect("same"), "same");
        assert!(read(".DS_Store").is_err());
    });
}

#[test]
fn saves_an_ignored_root_plan_beside_the_handoff_note_then_removes_the_worktree() {
    run(async {
        let t = setup(None, true);
        exclude(&t, "/PLAN.md\n/docs/plan/\n");
        fs::write(format!("{}/PLAN.md", t.dir), "plan").expect("plan");
        plan(&t.dir, "20261028-done.md", "done");
        let saved = format!("{}.plan.md", t.dir);
        fs::write(&saved, "older").expect("older copy");
        t.merged();
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.last(),
            format!("thread t1 resolved: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
        assert!(!Path::new(&t.dir).exists());
        assert_eq!(fs::read_to_string(&saved).expect("saved"), "plan");
        assert_eq!(
            fs::read_to_string(format!("{}/docs/plan/20261028-done.md", t.repo)).expect("archive"),
            "done"
        );
    });
}

// it: keeps a worktree whose plan is not archived or whose archives cannot be copied safely
#[test]
fn keeps_a_worktree_whose_plan_is_not_archived_or_whose_archives_cannot_be_copied_safely() {
    run(async {
        let outside = temp_dir();
        let outside_path = outside.path().to_string_lossy().into_owned();
        let cases: Vec<(&str, Arrange, String)> = vec![
            (
                "a root plan symlink",
                Box::new(|t: &R| {
                    exclude(t, "/PLAN.md\n");
                    std::os::unix::fs::symlink(
                        format!("{}/one", t.repo),
                        format!("{}/PLAN.md", t.dir),
                    )
                    .expect("symlink");
                }),
                "worktree kept: PLAN.md is not a regular file".into(),
            ),
            (
                "a source symlink",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    fs::create_dir_all(format!("{}/docs/plan", t.dir)).expect("mkdir");
                    std::os::unix::fs::symlink(
                        format!("{}/one", t.repo),
                        format!("{}/docs/plan/a.md", t.dir),
                    )
                    .expect("symlink");
                }),
                "worktree kept: docs/plan/a.md is not a regular file".into(),
            ),
            (
                "a source fifo",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    fs::create_dir_all(format!("{}/docs/plan", t.dir)).expect("mkdir");
                    fifo(&format!("{}/docs/plan/a.md", t.dir));
                }),
                "worktree kept: docs/plan/a.md is not a regular file".into(),
            ),
            (
                "a name that is no archive",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    plan(&t.dir, "notes.txt", "notes");
                }),
                "worktree kept: docs/plan/notes.txt is not a plan archive".into(),
            ),
            (
                "a hidden archive",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    plan(&t.dir, ".20261027-x.md", "hidden");
                }),
                "worktree kept: docs/plan/.20261027-x.md is not a plan archive".into(),
            ),
            (
                "an archive over 1 MiB",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    plan(&t.dir, "a.md", "");
                    fs::File::options()
                        .write(true)
                        .open(format!("{}/docs/plan/a.md", t.dir))
                        .expect("open")
                        .set_len(1024 * 1024 + 1)
                        .expect("grow");
                }),
                "worktree kept: docs/plan/a.md is over 1048576 bytes".into(),
            ),
            (
                "a different archive in the repo",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    plan(&t.dir, "a.md", "mine");
                    plan(&t.repo, "a.md", "theirs");
                }),
                "worktree kept: docs/plan/a.md differs from the repo's".into(),
            ),
            (
                "a fifo in the repo",
                Box::new(|t: &R| {
                    exclude(t, "/docs/plan/\n");
                    plan(&t.dir, "a.md", "mine");
                    fs::create_dir_all(format!("{}/docs/plan", t.repo)).expect("mkdir");
                    fifo(&format!("{}/docs/plan/a.md", t.repo));
                }),
                "worktree kept: docs/plan/a.md differs from the repo's".into(),
            ),
            (
                "an archive the repo does not ignore",
                Box::new(|t: &R| {
                    fs::write(format!("{}/.gitignore", t.dir), "/docs/plan/\n").expect("write");
                    git(&t.dir, &["add", ".gitignore"]);
                    git(&t.dir, &["commit", "--quiet", "-m", "ignore"]);
                    git(
                        &t.dir,
                        &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
                    );
                    plan(&t.dir, "a.md", "mine");
                }),
                "is not ignored in".into(),
            ),
            (
                "a repo docs/plan that leaves the repo",
                Box::new(move |t: &R| {
                    exclude(t, "/docs/plan/\n");
                    plan(&t.dir, "a.md", "mine");
                    fs::create_dir_all(format!("{}/docs", t.repo)).expect("mkdir");
                    std::os::unix::fs::symlink(&outside_path, format!("{}/docs/plan", t.repo))
                        .expect("symlink");
                }),
                "cleanup failed: fatal: pathspec 'docs/plan/a.md' is beyond a symbolic link".into(),
            ),
        ];
        for (case, arrange, kept) in cases {
            let t = setup(None, true);
            arrange(&t);
            t.merged();
            t.t.threads.pr_sweep().await.expect("sweep");
            assert!(
                t.last().starts_with("thread t1 resolved: PR #7 merged; ")
                    && t.last().contains(&kept),
                "{case}: {}",
                t.last()
            );
            assert!(Path::new(&t.dir).exists(), "{case}");
        }
        assert_eq!(fs::read_dir(outside.path()).expect("outside").count(), 0);
    });
}

fn flaky_git(fails: &str, flag: &str) -> String {
    let path = format!("{}/git", support::keep_dir());
    fs::write(
        &path,
        format!(
            "#!/bin/sh\ncase \"$*\" in *\"{fails}\"*) if [ -e \"{flag}\" ]; then echo \"fatal: {fails} broke\" >&2; exit 1; fi;; esac\nexec {git} \"$@\"\n",
            git = common::git_path()
        ),
    )
    .expect("write git");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn due_now(env: &Env) {
    sqlite(
        env,
        "UPDATE threads SET kept_retry_at = '2000-01-01T00:00:00.000Z' WHERE kept_retry_at IS NOT NULL",
    );
}

#[test]
fn retries_a_worktree_a_git_failure_kept_every_ten_minutes_and_cleans_it_once_git_works() {
    run(async {
        let flag = format!("{}/broken", support::keep_dir());
        fs::write(&flag, "").expect("flag");
        let t = setup(Some(flaky_git("worktree remove", &flag)), true);
        t.merged();
        t.t.threads.pr_sweep().await.expect("pr sweep");
        let kept = "cleanup failed: fatal: worktree remove broke";
        assert_eq!(t.t.thread("t1").kept.as_deref(), Some(kept));
        let before = fleet::time::now_ms();
        t.t.threads.sweep().await.expect("sweep");
        let scheduled = t.t.thread("t1");
        assert_eq!(scheduled.kept_attempts, 0);
        let at = fleet::time::parse_ms(scheduled.kept_retry_at.as_deref().expect("scheduled"))
            .expect("iso");
        assert!(at >= before + 10 * 60_000, "{at}");
        t.t.threads.sweep().await.expect("not due");
        assert_eq!(t.t.thread("t1").kept_retry_at, scheduled.kept_retry_at);
        due_now(&t.t);
        t.t.threads.sweep().await.expect("retry");
        let again = t.t.thread("t1");
        assert_eq!(
            (again.kept.as_deref(), again.kept_attempts),
            (Some(kept), 1)
        );
        assert!(again.kept_retry_at.is_some());
        fs::remove_file(&flag).expect("fix git");
        due_now(&t.t);
        t.t.threads.sweep().await.expect("clean");
        assert_eq!(t.t.thread("t1").kept, None);
        assert!(!Path::new(&t.dir).exists());
        assert_eq!(
            t.last(),
            format!("thread t1 cleaned: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
    });
}

#[test]
fn gives_up_on_a_kept_worktree_after_three_retries_and_never_retries_a_fixed_reason() {
    run(async {
        let flag = format!("{}/broken", support::keep_dir());
        fs::write(&flag, "").expect("flag");
        let t = setup(Some(flaky_git("worktree remove", &flag)), true);
        t.merged();
        t.t.threads.pr_sweep().await.expect("pr sweep");
        t.t.threads.sweep().await.expect("schedule");
        for attempt in 1..=3 {
            due_now(&t.t);
            t.t.threads.sweep().await.expect("retry");
            assert_eq!(t.t.thread("t1").kept_attempts, attempt);
        }
        let given_up = t.t.thread("t1");
        assert_eq!(given_up.kept_retry_at, None);
        t.t.threads.sweep().await.expect("given up");
        assert_eq!(t.t.thread("t1").kept_attempts, 3);
        let ids: Vec<String> =
            t.t.storage
                .kept_to_clean()
                .expect("kept")
                .into_iter()
                .map(|thread| thread.id)
                .collect();
        assert_eq!(ids, vec!["t1"]);
        let u = setup(None, true);
        fs::write(format!("{}/dirty", u.dir), "x").expect("dirty");
        u.merged();
        u.t.threads.pr_sweep().await.expect("pr sweep");
        u.t.threads.sweep().await.expect("sweep");
        let dirty = u.t.thread("t1");
        assert_eq!(
            (
                dirty.kept.as_deref(),
                dirty.kept_attempts,
                dirty.kept_retry_at
            ),
            (Some("worktree kept: uncommitted changes"), 0, None)
        );
    });
}

#[test]
fn cleans_a_kept_worktree_left_to_the_owner_once_its_folder_is_gone() {
    run(async {
        let t = setup(None, true);
        fs::write(format!("{}/dirty", t.dir), "x").expect("dirty");
        t.merged();
        t.t.threads.pr_sweep().await.expect("pr sweep");
        t.t.storage
            .mark_decider(&[], &[], &["t1".to_string()], "2026-10-28T00:00:00.000Z")
            .expect("left to the owner");
        t.t.threads.sweep().await.expect("present");
        assert_eq!(t.t.thread("t1").kept_retry_at, None);
        let parent = Path::new(&t.dir).parent().expect("parent").to_path_buf();
        let away = parent.with_extension("away");
        fs::rename(&parent, &away).expect("unmount");
        t.t.threads.sweep().await.expect("unmounted");
        fs::rename(&away, &parent).expect("mount");
        assert_eq!(t.t.thread("t1").kept_retry_at, None);
        fs::remove_dir_all(&t.dir).expect("owner deletes it");
        t.t.threads.sweep().await.expect("schedule");
        assert!(t.t.thread("t1").kept_retry_at.is_some());
        due_now(&t.t);
        t.t.threads.sweep().await.expect("clean");
        assert_eq!(t.t.thread("t1").kept, None);
        assert!(!t.worktrees().contains(&t.dir), "{}", t.worktrees());
        assert_eq!(
            t.last(),
            format!("thread t1 cleaned: PR #7 merged; worktree removed; branch {BRANCH} deleted")
        );
    });
}

#[test]
fn tells_a_transient_kept_reason_from_one_a_retry_cannot_fix() {
    for (kept, transient) in [
        ("cleanup failed: fatal: status broke", true),
        ("worktree kept: fatal: legacy failure", true),
        ("worktree kept: git worktree remove timed out", true),
        ("cleanup failed: fatal: worktree remove broke", true),
        ("branch kept: fatal: branch -D broke", true),
        ("review checkout kept: Permission denied", true),
        ("worktree kept: docs/plan: Permission denied", true),
        ("worktree kept: uncommitted changes", false),
        ("worktree kept: commits on no branch", false),
        ("worktree kept: PLAN.md not archived", false),
        ("worktree kept: PLAN.md is over 1048576 bytes", false),
        ("worktree kept: docs/plan/a.md is not a plan archive", false),
        (
            "worktree kept: docs/plan/a.md differs from the repo's",
            false,
        ),
        (
            "worktree kept: docs/plan holds a name that is not UTF-8",
            false,
        ),
        ("worktree kept: docs/plan/a.md is not ignored in /r", false),
        ("worktree kept: /r/docs/plan leaves the repo", false),
        ("branch kept: local commits after the PR head", false),
    ] {
        assert_eq!(
            fleet::daemon::threads::transient_kept(kept),
            transient,
            "{kept}"
        );
    }
}

#[test]
fn follows_the_branch_its_worktree_checked_out_once_that_branch_has_an_open_pr() {
    run(async {
        let t = setup(None, true);
        let other = "fix/eng-9-other";
        git(&t.dir, &["checkout", "--quiet", "-b", other]);
        let branch = || {
            t.t.storage
                .thread("t1")
                .expect("read")
                .expect("thread")
                .branch
                .unwrap_or_default()
        };
        let open = pr(&[
            ("number", json!(9)),
            ("state", json!("OPEN")),
            ("headRefName", json!(other)),
            ("headRefOid", json!(t.head)),
        ]);
        let mine = json!({ "argv": ["pr", "list", "--head", BRANCH], "stdout": "[]" });
        t.gh.set(&json!({ "routes": [mine], "prs": [] }));
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(branch(), BRANCH);
        t.t.storage
            .record_thread(&NewThread {
                id: "t2".into(),
                project: "p1".into(),
                slug: "other".into(),
                repo: Some(t.repo.clone()),
                dir: format!("{}/threads/t2", t.project_dir),
                task: "Other.".into(),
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
        t.t.storage
            .prepare_thread("t2", Some((other, "main")))
            .expect("prepare");
        t.t.storage
            .set_thread_state("t2", ThreadState::Failed, &ThreadFields::default())
            .expect("fail");
        t.gh.set(&json!({ "routes": [mine], "prs": [open] }));
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(branch(), BRANCH);
        t.t.storage
            .set_thread_state("t2", ThreadState::Resolved, &ThreadFields::default())
            .expect("resolve");
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(branch(), other);
        assert!(
            t.t.log()
                .contains(&format!("thread t1 follows branch {other}")),
            "{:?}",
            t.t.log()
        );
        let thread = t.t.storage.thread("t1").expect("read").expect("thread");
        assert_eq!(thread.pr.map(|pr| pr.number), Some(9));
        assert_eq!(thread.state, ThreadState::Working);
    });
}

#[test]
fn saves_report_files_beside_the_worktree_before_it_removes_it_and_keeps_any_other_change() {
    run(async {
        let closed = || json!({ "prs": [pr(&[("state", json!("CLOSED"))])] });
        let saved = |t: &R, name: &str| format!("{}/threads/t1.{name}", t.project_dir);
        let t = setup(None, true);
        fs::write(format!("{}/REVIEW-PR-7.md", t.dir), "review").expect("write");
        fs::write(format!("{}/notes.md", t.dir), "notes").expect("write");
        fs::write(format!("{}/draft", t.dir), "wip").expect("write");
        t.gh.set(&closed());
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.last(),
            "thread t1 resolved: PR #7 closed; worktree kept: uncommitted changes"
        );
        assert!(Path::new(&format!("{}/REVIEW-PR-7.md", t.dir)).exists());
        assert!(!Path::new(&saved(&t, "REVIEW-PR-7.md")).exists());
        let t = setup(None, true);
        fs::write(format!("{}/REVIEW-PR-7.md", t.dir), "review").expect("write");
        fs::write(format!("{}/notes.md", t.dir), "notes").expect("write");
        fs::write(saved(&t, "notes.md"), "other").expect("write");
        t.gh.set(&closed());
        t.t.threads.pr_sweep().await.expect("sweep");
        assert_eq!(
            t.last(),
            "thread t1 resolved: PR #7 closed; worktree kept: notes.md differs from the saved copy"
        );
        assert!(Path::new(&format!("{}/REVIEW-PR-7.md", t.dir)).exists());
        assert!(Path::new(&format!("{}/notes.md", t.dir)).exists());
        let t = setup(None, true);
        fs::write(format!("{}/REVIEW-PR-7.md", t.dir), "review").expect("write");
        fs::write(format!("{}/notes.md", t.dir), "notes").expect("write");
        t.gh.set(&closed());
        t.t.threads.pr_sweep().await.expect("sweep");
        assert!(
            t.last()
                .starts_with("thread t1 resolved: PR #7 closed; worktree removed"),
            "{}",
            t.last()
        );
        assert!(!Path::new(&t.dir).exists());
        assert_eq!(
            fs::read_to_string(saved(&t, "REVIEW-PR-7.md")).expect("saved"),
            "review"
        );
        assert_eq!(
            fs::read_to_string(saved(&t, "notes.md")).expect("saved"),
            "notes"
        );
    });
}

#[test]
fn a1_reports_inspection_failures_without_claiming_saved_work() {
    run(async {
        let t = setup(Some(failing_git("status")), true);
        t.merged();
        t.t.threads.pr_sweep().await.expect("resolve");
        assert_eq!(
            t.t.thread("t1").kept.as_deref(),
            Some("cleanup failed: fatal: status broke")
        );
        assert!(Path::new(&t.dir).exists());

        let u = setup(None, true);
        fs::rename(&u.dir, format!("{}.original", u.dir)).expect("replace with bare directory");
        assert!(
            Command::new(common::git_path())
                .args(["init", "--bare", "--quiet", &u.dir])
                .status()
                .expect("bare init")
                .success()
        );
        fs::write(format!("{}/private-work", u.dir), "preserve").expect("work");
        u.merged();
        u.t.threads.pr_sweep().await.expect("resolve bare");
        let kept = u.t.thread("t1").kept.expect("refusal");
        assert!(kept.starts_with("cleanup failed: "), "{kept}");
        assert_eq!(
            fs::read_to_string(format!("{}/private-work", u.dir)).expect("retained"),
            "preserve"
        );
        assert_eq!(git(&u.dir, &["config", "core.bare"]), "true");
        u.t.storage.kept_retry("t1", 3, None).expect("exhausted");
        let restarted = (u.t.restart)(&|_| {});
        restarted.sweep().await.expect("recheck bare");
        restarted.sweep().await.expect("no repeated recheck");
        assert_eq!(u.t.thread("t1").kept_attempts, 3);
        assert_eq!(u.t.thread("t1").kept_retry_at, None);
        assert!(Path::new(&u.dir).exists());
    });
}

#[test]
fn a1_reconciles_exhausted_legacy_errors_once_without_resetting_the_budget() {
    run(async {
        for dirty in [false, true] {
            let t = setup(None, true);
            let file = format!("{}/draft", t.dir);
            fs::write(&file, "preserve").expect("draft");
            t.merged();
            t.t.threads.pr_sweep().await.expect("resolve");
            t.t.storage
                .set_thread_kept("t1", Some("worktree kept: fatal: old failure"))
                .expect("legacy error");
            t.t.storage.kept_retry("t1", 3, None).expect("exhausted");
            if !dirty {
                fs::remove_file(&file).expect("recovered");
            }
            let before_sweep = (t.t.restart)(&|_| {});
            drop(before_sweep);
            let restarted = (t.t.restart)(&|_| {});
            restarted.sweep().await.expect("startup reconciliation");
            if dirty {
                assert_eq!(
                    t.t.thread("t1").kept.as_deref(),
                    Some("worktree kept: uncommitted changes")
                );
                assert_eq!(t.t.thread("t1").kept_attempts, 3);
                assert_eq!(fs::read_to_string(&file).expect("retained"), "preserve");
                fs::remove_file(&file).expect("owner removes draft");
                restarted.sweep().await.expect("not reconciled twice");
                assert!(Path::new(&t.dir).exists());
            } else {
                assert_eq!(t.t.thread("t1").kept, None);
                assert!(!Path::new(&t.dir).exists());
            }
        }
    });
}

#[test]
fn a1_collects_a_cleanup_failure_when_its_folder_is_gone() {
    run(async {
        let t = setup(None, true);
        fs::write(format!("{}/draft", t.dir), "x").expect("draft");
        t.merged();
        t.t.threads.pr_sweep().await.expect("resolve");
        t.t.storage
            .set_thread_kept("t1", Some("cleanup failed: fatal: old failure"))
            .expect("error");
        t.t.storage
            .mark_decider(&[], &[], &["t1".into()], "2026-10-28T00:00:00.000Z")
            .expect("owner");
        fs::remove_dir_all(&t.dir).expect("owner removes folder");
        t.t.threads.sweep().await.expect("schedule");
        assert!(t.t.thread("t1").kept_retry_at.is_some());
        due_now(&t.t);
        t.t.threads.sweep().await.expect("collect");
        assert_eq!(t.t.thread("t1").kept, None);
        assert!(!t.worktrees().contains(&t.dir));
    });
}

#[test]
fn a1_pins_the_locale_of_inspection_and_removal_errors() {
    run(async {
        for fails in ["status", "worktree remove"] {
            let path = format!("{}/git", support::keep_dir());
            fs::write(&path, format!(
                "#!/bin/sh\ncase \"$*\" in *\"{fails}\"*) if [ \"${{LC_ALL-}}\" = C ]; then echo \"fatal: {fails} broke\"; else echo 'fatal: unpinned git locale'; fi >&2; exit 1;; esac\nexec {git} \"$@\"\n",
                git = common::git_path()
            )).expect("git wrapper");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("executable");
            let t = setup(Some(path), true);
            t.merged();
            t.t.threads.pr_sweep().await.expect("resolve");
            assert_eq!(
                t.t.thread("t1").kept.as_deref(),
                Some(format!("cleanup failed: fatal: {fails} broke").as_str())
            );
            assert!(Path::new(&t.dir).exists());
        }
    });
}

#[test]
fn a1_postpones_startup_cleanup_until_the_parent_folder_returns() {
    run(async {
        let t = setup(None, true);
        fs::write(format!("{}/draft", t.dir), "preserve").expect("draft");
        t.merged();
        t.t.threads.pr_sweep().await.expect("resolve");
        t.t.storage
            .set_thread_kept("t1", Some("worktree kept: fatal: legacy error"))
            .expect("legacy");
        t.t.storage.kept_retry("t1", 3, None).expect("exhausted");
        let parent = Path::new(&t.dir).parent().expect("parent");
        let away = parent.with_extension("away");
        fs::rename(parent, &away).expect("unmount");
        let restarted = (t.t.restart)(&|_| {});
        restarted.sweep().await.expect("missing parent");
        assert!(t.worktrees().contains(&t.dir));
        assert_eq!(t.t.thread("t1").kept_attempts, 3);
        assert_eq!(t.t.thread("t1").kept_retry_at, None);
        fs::rename(&away, parent).expect("mount");
        restarted.sweep().await.expect("recheck");
        assert_eq!(
            t.t.thread("t1").kept.as_deref(),
            Some("worktree kept: uncommitted changes")
        );
        assert_eq!(
            fs::read_to_string(format!("{}/draft", t.dir)).expect("retained"),
            "preserve"
        );
    });
}

async fn recheck_replaced_worktree(symlink: bool) {
    let t = setup(None, true);
    fs::write(format!("{}/draft", t.dir), "preserve").expect("draft");
    t.merged();
    t.t.threads.pr_sweep().await.expect("resolve");
    t.t.storage
        .set_thread_kept("t1", Some("cleanup failed: fatal: old failure"))
        .expect("cleanup error");
    t.t.storage.kept_retry("t1", 3, None).expect("exhausted");
    let original = format!("{}.original", t.dir);
    fs::rename(&t.dir, &original).expect("retain original");
    let foreign = setup(None, true);
    let target = if symlink {
        std::os::unix::fs::symlink(&foreign.dir, &t.dir).expect("symlink worktree");
        foreign.dir.clone()
    } else {
        git(
            &foreign.repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "foreign-replacement",
                &t.dir,
                "main",
            ],
        );
        t.dir.clone()
    };
    fs::write(format!("{target}/canary"), "foreign work").expect("canary");
    git(&target, &["add", "canary"]);
    git(&target, &["commit", "--quiet", "-m", "canary"]);
    let metadata = |repo: &str| {
        (
            git(repo, &["worktree", "list", "--porcelain"]),
            git(repo, &["for-each-ref", "--format=%(refname) %(objectname)"]),
        )
    };
    let before = (metadata(&t.repo), metadata(&foreign.repo));
    let dot_git = fs::read(format!("{target}/.git")).expect("foreign admin pointer");
    let restarted = (t.t.restart)(&|_| {});
    restarted.sweep().await.expect("recheck");
    restarted.sweep().await.expect("not repeated");
    let why = if symlink {
        "worktree directory is a symlink"
    } else {
        "worktree belongs to a different repository"
    };
    assert_eq!(
        t.t.thread("t1").kept.as_deref(),
        Some(format!("cleanup failed: {why}").as_str())
    );
    assert_eq!(t.t.thread("t1").kept_attempts, 3);
    assert_eq!(t.t.thread("t1").kept_retry_at, None);
    assert_eq!(
        fs::read_to_string(format!("{target}/canary")).expect("canary retained"),
        "foreign work"
    );
    assert_eq!(
        fs::read_to_string(format!("{original}/draft")).expect("draft retained"),
        "preserve"
    );
    assert_eq!(
        fs::read(format!("{target}/.git")).expect("pointer retained"),
        dot_git
    );
    assert_eq!((metadata(&t.repo), metadata(&foreign.repo)), before);
}

#[test]
fn a1_recheck_retains_symlinked_worktree() {
    run(recheck_replaced_worktree(true));
}

#[test]
fn a1_recheck_retains_foreign_repository() {
    run(recheck_replaced_worktree(false));
}

#[test]
fn keeps_work_when_a_remote_tracking_ref_is_stale_and_removes_after_fresh_pr_proof() {
    run(async {
        let t = setup(None, true);
        git(
            &t.remote,
            &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
        );
        assert_eq!(
            git(
                &t.repo,
                &["rev-parse", &format!("refs/remotes/origin/{BRANCH}")]
            ),
            t.head
        );
        t.merged();
        t.t.threads.pr_sweep().await.unwrap();
        assert_eq!(
            t.t.thread("t1").kept.as_deref(),
            Some("worktree kept: HEAD is not verified on origin")
        );
        assert!(Path::new(&t.dir).is_dir());
        git(&t.remote, &["update-ref", "refs/pull/7/head", &t.head]);
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            Value::Null
        );
        assert!(!Path::new(&t.dir).exists());
    });
}

#[test]
fn keeps_a_hidden_untracked_file_and_requires_a_saved_handoff() {
    run(async {
        let t = setup(None, true);
        let local = format!("{}/draft", t.dir);
        fs::write(&local, "draft").unwrap();
        git(&t.dir, &["config", "status.showUntrackedFiles", "no"]);
        assert!(git(&t.dir, &["status", "--porcelain"]).is_empty());
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: uncommitted changes"
        );
        assert_eq!(fs::read_to_string(&local).unwrap(), "draft");
        fs::remove_file(&local).unwrap();
        let note = format!("{}.handoff.md", t.dir);
        fs::write(&note, " \n").unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: handoff note missing or unreadable"
        );
        fs::remove_file(&note).unwrap();
        std::os::unix::fs::symlink(format!("{}/one", t.repo), &note).unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: handoff note missing or unreadable"
        );
        fs::remove_file(&note).unwrap();
        fs::write(&note, "x".repeat(80 * 1024)).unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            Value::Null
        );
        assert!(Path::new(&note).is_file());
    });
}

#[test]
fn discard_removes_a_worktree_kept_for_ignored_local_files() {
    run(async {
        let t = setup(None, true);
        exclude(&t, ".secret\n");
        let secret = format!("{}/.secret", t.dir);
        fs::write(&secret, "local file").unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: ignored local files: .secret"
        );
        assert!(Path::new(&secret).is_file());
        let discarded = t.resolve(json!({"id":"t1","discard":true})).await.unwrap();
        assert_eq!(discarded["kept"], Value::Null);
        assert!(!Path::new(&t.dir).exists());
        assert_eq!(t.t.thread("t1").kept, None);
        assert_eq!(git(&t.repo, &["rev-parse", BRANCH]), t.head);
    });
}

#[test]
fn discard_removes_a_worktree_whose_head_or_note_is_not_verified() {
    run(async {
        let t = setup(None, true);
        git(
            &t.remote,
            &["update-ref", "-d", &format!("refs/heads/{BRANCH}")],
        );
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: HEAD is not verified on origin"
        );
        fs::remove_file(format!("{}.handoff.md", t.dir)).unwrap();
        let discarded = t.resolve(json!({"id":"t1","discard":true})).await.unwrap();
        assert_eq!(discarded["kept"], Value::Null);
        assert!(!Path::new(&t.dir).exists());
        assert_eq!(git(&t.repo, &["rev-parse", BRANCH]), t.head);
    });
}

#[test]
fn discard_still_keeps_uncommitted_changes() {
    run(async {
        let t = setup(None, true);
        exclude(&t, ".secret\n");
        fs::write(format!("{}/.secret", t.dir), "local file").unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: ignored local files: .secret"
        );
        let draft = format!("{}/draft", t.dir);
        fs::write(&draft, "draft").unwrap();
        let discarded = t.resolve(json!({"id":"t1","discard":true})).await.unwrap();
        assert_eq!(discarded["kept"], "worktree kept: uncommitted changes");
        assert_eq!(fs::read_to_string(&draft).unwrap(), "draft");
    });
}

#[test]
fn discard_is_refused_on_a_thread_that_is_not_resolved() {
    run(async {
        let t = setup(None, true);
        let error = t.refused(json!({"id":"t1","discard":true})).await;
        let message = error.message().to_string();
        assert!(
            message.starts_with("thread resolve --discard refused: thread"),
            "{message}"
        );
        assert!(Path::new(&t.dir).is_dir());
        assert_ne!(t.state("t1"), ThreadState::Resolved);
        let error = t.refused(json!({"id":"t1","discard":"yes"})).await;
        assert_eq!(error.message(), "discard must be a boolean");
    });
}

#[test]
fn keeps_unknown_ignored_data_and_accepts_normal_monorepo_caches() {
    run(async {
        let t = setup(None, true);
        exclude(&t, "node_modules/\ntarget/\n.nx/\ndist/\n.secret\n");
        for path in [
            "packages/app/node_modules/pkg",
            "apps/web/node_modules/pkg",
            "packages/app/dist",
            "node_modules/pkg",
            "node_modules/pkg/node_modules/inner",
            "scripts/generate/node_modules/pkg",
            ".agents/skills/drive/harness/node_modules/pkg",
            "target/debug",
            ".nx/cache",
            ".husky/_",
        ] {
            let dir = Path::new(&t.dir).join(path);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("cache"), "generated").unwrap();
        }
        // Husky ignores its generated hooks from inside, so Git lists each file.
        fs::write(Path::new(&t.dir).join(".husky/_/.gitignore"), "*").unwrap();
        let secret = format!("{}/.secret", t.dir);
        fs::write(&secret, "local file").unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: ignored local files: .secret"
        );
        assert!(Path::new(&secret).is_file());
        fs::remove_file(&secret).unwrap();
        let env = Path::new(&t.dir).join(".husky/_/.env");
        fs::write(&env, "TOKEN=local").unwrap();
        let kept = t.resolve(json!({"id":"t1"})).await.unwrap()["kept"].clone();
        let kept = kept.as_str().unwrap();
        assert!(
            kept.starts_with("worktree kept: local environment file: ") && kept.ends_with(".env"),
            "{kept}"
        );
        assert!(env.is_file());
        fs::remove_file(&env).unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            Value::Null
        );
        assert!(!Path::new(&t.dir).exists());
    });
}

#[test]
fn keeps_a_local_file_named_like_installed_packages() {
    run(async {
        let t = setup(None, true);
        exclude(&t, "node_modules\n");
        let file = Path::new(&t.dir).join("scripts/node_modules");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "local file").unwrap();
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: ignored local files: scripts/node_modules"
        );
        assert!(file.is_file());
    });
}

#[test]
fn keeps_tracked_edits_and_deletions_hidden_by_git_index_flags() {
    run(async {
        for flag in ["--assume-unchanged", "--skip-worktree"] {
            for deleted in [false, true] {
                let t = setup(None, true);
                git(&t.dir, &["update-index", flag, "two"]);
                let file = Path::new(&t.dir).join("two");
                if deleted {
                    fs::remove_file(&file).unwrap();
                } else {
                    fs::write(&file, "local change").unwrap();
                }
                assert!(
                    git(&t.dir, &["status", "--porcelain", "--untracked-files=all"]).is_empty()
                );
                let resolved = t.resolve(json!({"id":"t1"})).await.unwrap();
                assert_eq!(
                    resolved["kept"],
                    "worktree kept: Git index hides local files"
                );
                assert!(Path::new(&t.dir).is_dir());
                if !deleted {
                    assert_eq!(fs::read_to_string(file).unwrap(), "local change");
                }
            }
        }
    });
}

/// Commits and publishes files whose index list passes the limit of a command
/// Fleet reads, with `two` listed after them.
fn track_a_long_list(t: &mut R) {
    let folder = format!("{}/{}", "a".repeat(240), "b".repeat(240));
    fs::create_dir_all(format!("{}/{folder}", t.dir)).unwrap();
    for n in 0..1600 {
        let name = format!("{folder}/{n:04}{}", "c".repeat(200));
        fs::write(format!("{}/{name}", t.dir), "").unwrap();
    }
    git(&t.dir, &["add", "."]);
    git(&t.dir, &["commit", "--quiet", "-m", "many"]);
    git(
        &t.dir,
        &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
    );
    t.head = git(&t.dir, &["rev-parse", "HEAD"]);
    let list = git(&t.dir, &["ls-files", "-v", "-z"]);
    assert!(list.find("H two").unwrap() > READ_COMMAND_BYTES);
}

/// A git whose index list ends with the shell lines `end`.
fn git_listing(end: &str) -> String {
    let path = format!("{}/git", support::keep_dir());
    fs::write(
        &path,
        format!(
            "#!/bin/sh\ncase \" $* \" in *\" ls-files -v \"*)\n{end}\n;; esac\nexec {git} \"$@\"\n",
            git = common::git_path()
        ),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn removes_a_worktree_whose_index_list_is_over_the_command_limit() {
    run(async {
        let mut t = setup(None, true);
        track_a_long_list(&mut t);
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            Value::Null
        );
        assert!(!Path::new(&t.dir).exists());
    });
}

#[test]
fn keeps_an_edit_hidden_after_the_command_limit_of_the_index_list() {
    run(async {
        for flag in ["--assume-unchanged", "--skip-worktree"] {
            let mut t = setup(None, true);
            track_a_long_list(&mut t);
            git(&t.dir, &["update-index", flag, "two"]);
            let file = Path::new(&t.dir).join("two");
            fs::write(&file, "local change").unwrap();
            assert_eq!(
                t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
                "worktree kept: Git index hides local files"
            );
            assert_eq!(fs::read_to_string(file).unwrap(), "local change");
        }
    });
}

#[test]
fn keeps_a_worktree_whose_index_list_fails_or_is_cut() {
    run(async {
        let list = format!("{} \"$@\"", common::git_path());
        let over = 64 * READ_COMMAND_BYTES + 1;
        for (end, why) in [
            (format!("{list}; exit 1"), "Command failed"),
            (format!("{list}; kill -9 $$"), "Command failed"),
            (
                format!("exec head -c {over} /dev/zero"),
                "printed over 67108864 bytes",
            ),
        ] {
            let t = setup(Some(git_listing(&end)), true);
            let kept = t.resolve(json!({"id":"t1"})).await.unwrap()["kept"].clone();
            let kept = kept.as_str().unwrap();
            assert!(
                kept.starts_with("cleanup failed: ") && kept.contains(why),
                "{end}: {kept}"
            );
            assert!(Path::new(&t.dir).join("two").is_file());
        }
    });
}

#[test]
fn keeps_a_worktree_whose_index_list_times_out() {
    run(async {
        let marker = format!("{}/listing", support::keep_dir());
        let list = format!("{} \"$@\"", common::git_path());
        let t = setup(
            Some(git_listing(&format!(
                "{list}; touch '{marker}'; exec sleep 30"
            ))),
            true,
        );
        let threads = Rc::clone(&t.t.threads);
        let pending = tokio::task::spawn_local(async move {
            threads
                .resolve(Some(&json!({"id":"t1"})))
                .await
                .map(|result| result.to_value())
        });
        wait_for(|| Path::new(&marker).exists(), 10_000).await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(61)).await;
        tokio::time::resume();
        let kept = pending.await.unwrap().unwrap()["kept"].clone();
        let kept = kept.as_str().unwrap();
        assert!(
            kept.starts_with("cleanup failed: ") && kept.contains("timed out after 60000 ms"),
            "{kept}"
        );
        assert!(Path::new(&t.dir).join("two").is_file());
    });
}

#[test]
fn keeps_an_executable_bit_change_when_the_repo_ignores_file_modes() {
    run(async {
        let t = setup(None, true);
        git(&t.dir, &["config", "core.fileMode", "false"]);
        let file = Path::new(&t.dir).join("two");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(git(&t.dir, &["status", "--porcelain", "--untracked-files=all"]).is_empty());
        let resolved = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert_eq!(resolved["kept"], "worktree kept: uncommitted changes");
        assert!(Path::new(&t.dir).is_dir());
    });
}

#[test]
fn origin_ancestry_ignores_local_grafts() {
    run(async {
        let t = setup(None, true);
        let tree = git(&t.dir, &["rev-parse", "HEAD^{tree}"]);
        let unpublished = git(&t.dir, &["commit-tree", &tree, "-m", "unpublished"]);
        git(&t.dir, &["checkout", "--quiet", "--detach", &unpublished]);
        fs::write(
            format!("{}/.git/info/grafts", t.repo),
            format!("{} {unpublished}\n", t.head),
        )
        .unwrap();
        git(
            &t.dir,
            &[
                "--no-replace-objects",
                "merge-base",
                "--is-ancestor",
                &unpublished,
                &t.head,
            ],
        );
        let resolved = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert_eq!(
            resolved["kept"],
            "worktree kept: HEAD is not verified on origin"
        );
        assert_eq!(git(&t.dir, &["rev-parse", "HEAD"]), unpublished);
    });
}

#[test]
fn keeps_an_edit_hidden_by_an_index_flag_set_during_cleanup() {
    run(async {
        let control = support::keep_dir();
        let binary = format!("{control}/git");
        fs::write(
            &binary,
            format!(
                r#"#!/bin/sh
case " $* " in
    *" ls-files -v "*)
        if [ ! -f '{control}/seen' ]; then
            touch '{control}/seen'
            /usr/bin/git "$@"
            code=$?
            /usr/bin/git -C "$2" update-index --assume-unchanged two
            printf 'late edit' > "$2/two"
            exit $code
        fi
        ;;
esac
exec /usr/bin/git "$@"
"#
            ),
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let t = setup(Some(binary), true);
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: worktree changed during cleanup"
        );
        assert_eq!(
            fs::read_to_string(Path::new(&t.dir).join("two")).unwrap(),
            "late edit"
        );
    });
}

#[test]
fn keeps_an_edit_hidden_by_an_index_flag_set_just_before_the_final_status() {
    run(async {
        let control = support::keep_dir();
        let binary = format!("{control}/git");
        fs::write(
            &binary,
            format!(
                r#"#!/bin/sh
case " $* " in
    *" ls-files -v "*) touch '{control}/flags' ;;
    *" status --porcelain "*)
        if [ -f '{control}/flags' ] && [ ! -f '{control}/hidden' ]; then
            touch '{control}/hidden'
            /usr/bin/git -C "$2" update-index --assume-unchanged two
            printf 'late edit' > "$2/two"
        fi
        ;;
esac
exec /usr/bin/git "$@"
"#
            ),
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let t = setup(Some(binary), true);
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: worktree changed during cleanup"
        );
        assert_eq!(
            fs::read_to_string(Path::new(&t.dir).join("two")).unwrap(),
            "late edit"
        );
    });
}

#[test]
fn keeps_a_file_saved_while_the_last_git_checks_run() {
    run(async {
        let control = support::keep_dir();
        let binary = format!("{control}/git");
        fs::write(
            &binary,
            format!(
                r#"#!/bin/sh
case " $* " in
    *" rev-parse --verify HEAD "*)
        if [ -f '{control}/seen' ]; then
            printf 'draft' > "$2/late.txt"
        else
            touch '{control}/seen'
        fi
        ;;
esac
exec /usr/bin/git "$@"
"#
            ),
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let t = setup(Some(binary), true);
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: worktree changed during cleanup"
        );
        assert_eq!(
            fs::read_to_string(Path::new(&t.dir).join("late.txt")).unwrap(),
            "draft"
        );
    });
}

#[test]
fn keeps_a_plan_added_after_the_ignored_directory_was_examined() {
    run(async {
        let control = support::keep_dir();
        let binary = format!("{control}/git");
        fs::write(
            &binary,
            format!(
                r#"#!/bin/sh
case " $* " in
    *" status --porcelain "*)
        if [ -f '{control}/seen' ]; then
            printf 'Late plan\n' > "$2/docs/plan/20261119-late.md"
        else
            touch '{control}/seen'
        fi
        ;;
esac
exec /usr/bin/git "$@"
"#
            ),
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let t = setup(Some(binary), true);
        exclude(&t, "/docs/plan/\n");
        plan(&t.dir, "20261119-early.md", "Existing plan");
        let result = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert_eq!(
            result["kept"],
            "worktree kept: worktree changed during cleanup"
        );
        let late = format!("{}/docs/plan/20261119-late.md", t.dir);
        assert_eq!(fs::read_to_string(late).unwrap(), "Late plan\n");
    });
}

#[test]
fn stores_the_resolve_reason_and_refuses_an_unknown_one() {
    run(async {
        let t = setup(None, true);
        let said = t
            .refused(json!({ "id": "t1", "reason": "because" }))
            .await
            .message()
            .to_string();
        assert_eq!(
            said,
            "reason must be one of done, superseded, abandoned, moot"
        );
        assert_eq!(t.t.thread("t1").state, ThreadState::Working);
        assert_eq!(t.t.thread("t1").resolve_reason, None);
        t.resolve(json!({ "id": "t1", "reason": "superseded" }))
            .await
            .expect("resolve");
        let thread = t.t.thread("t1");
        assert_eq!(thread.state, ThreadState::Resolved);
        assert_eq!(thread.resolve_reason.as_deref(), Some("superseded"));
        // A reason given again on a resolved thread still lands.
        t.resolve(json!({ "id": "t1", "reason": "moot" }))
            .await
            .expect("resolve again");
        assert_eq!(t.t.thread("t1").resolve_reason.as_deref(), Some("moot"));
    });
}

#[test]
fn leaves_the_resolve_reason_empty_when_none_is_given() {
    run(async {
        let t = setup(None, true);
        t.resolve(json!({ "id": "t1" })).await.expect("resolve");
        assert_eq!(t.t.thread("t1").resolve_reason, None);
    });
}

#[test]
fn cleanup_runs_no_repo_command() {
    run(async {
        let markers = Path::new(&support::keep_dir()).join("markers");
        fs::create_dir_all(&markers).unwrap();
        let cmd = |label: &str| format!("sh -c 'touch {} && cat'", markers.join(label).display());
        let stat_dirty = |path: &Path| {
            assert!(
                Command::new("touch")
                    .args(["-t", "203001010000", path.to_str().unwrap()])
                    .status()
                    .unwrap()
                    .success()
            );
        };

        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join(".gitattributes"), "two filter=c1\n").unwrap();
            git(&t.dir, &["add", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "attr"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "filter.c1.clean", &cmd("clean")]);
            stat_dirty(&Path::new(&t.dir).join("two"));
            let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
        }

        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join(".gitattributes"), "two filter=c2\n").unwrap();
            git(&t.dir, &["add", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "attr"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(
                &t.repo,
                &[
                    "config",
                    "filter.c2.process",
                    &format!("sh -c 'touch \"{}\"'", markers.join("process").display()),
                ],
            );
            stat_dirty(&Path::new(&t.dir).join("two"));
            let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
        }

        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join(".gitmodules"), "").unwrap();
            git(&t.dir, &["add", ".gitmodules"]);
            git(&t.dir, &["commit", "--quiet", "-m", "modules"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(
                &t.repo,
                &[
                    "config",
                    "core.fsmonitor",
                    &format!("sh -c 'touch \"{}\"'", markers.join("fsmonitor").display()),
                ],
            );
            git(&t.repo, &["config", "core.fsmonitorHookVersion", "2"]);
            stat_dirty(&Path::new(&t.dir).join("two"));
            let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
        }

        {
            let t = setup(None, true);
            let sub_origin = Path::new(&support::keep_dir()).join("sub-origin");
            fs::create_dir_all(&sub_origin).unwrap();
            git(
                sub_origin.to_str().unwrap(),
                &["init", "--quiet", "-b", "main"],
            );
            fs::write(sub_origin.join("s.txt"), "sub\n").unwrap();
            fs::write(sub_origin.join(".gitattributes"), "*.txt filter=subc\n").unwrap();
            git(sub_origin.to_str().unwrap(), &["add", "."]);
            git(
                sub_origin.to_str().unwrap(),
                &["commit", "--quiet", "-m", "sub"],
            );
            git(
                &t.dir,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_origin.to_str().unwrap(),
                    "sub",
                ],
            );
            git(&t.dir, &["commit", "--quiet", "-m", "add sub"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let sub_dir = Path::new(&t.dir).join("sub");
            git(
                sub_dir.to_str().unwrap(),
                &["config", "filter.subc.clean", &cmd("submodule")],
            );
            stat_dirty(&sub_dir.join("s.txt"));
            let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
        }

        {
            let root = fs::canonicalize(support::keep_dir()).unwrap();
            let origin = root.join("origin.git");
            let seed = root.join("seed");
            let repo = root.join("repo");
            let project_dir = root.join("project");
            fs::create_dir_all(project_dir.join("threads")).unwrap();
            let dir = project_dir.join("threads/t1");
            assert!(
                Command::new(common::git_path())
                    .args([
                        "init",
                        "--quiet",
                        "--bare",
                        "-b",
                        "main",
                        origin.to_str().unwrap()
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            git(
                origin.to_str().unwrap(),
                &["config", "uploadpack.allowfilter", "true"],
            );
            git(
                origin.to_str().unwrap(),
                &["config", "uploadpack.allowanysha1inwant", "true"],
            );
            assert!(
                Command::new(common::git_path())
                    .args([
                        "clone",
                        "--quiet",
                        origin.to_str().unwrap(),
                        seed.to_str().unwrap()
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            fs::write(seed.join("one"), "one\n").unwrap();
            git(seed.to_str().unwrap(), &["add", "one"]);
            git(seed.to_str().unwrap(), &["commit", "--quiet", "-m", "one"]);
            git(
                seed.to_str().unwrap(),
                &["push", "--quiet", "origin", "HEAD:main"],
            );
            assert!(
                Command::new(common::git_path())
                    .args([
                        "clone",
                        "--quiet",
                        "--filter=tree:0",
                        "--no-checkout",
                        &format!("file://{}", origin.display()),
                        repo.to_str().unwrap(),
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            git(
                repo.to_str().unwrap(),
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "--no-checkout",
                    "-b",
                    BRANCH,
                    dir.to_str().unwrap(),
                    "main",
                ],
            );
            let head = git(dir.to_str().unwrap(), &["rev-parse", "HEAD"]);
            git(
                repo.to_str().unwrap(),
                &[
                    "config",
                    "remote.origin.uploadpack",
                    &format!(
                        "sh -c 'touch \"{}\"; exit 1'",
                        markers.join("partial-clone").display()
                    ),
                ],
            );
            let env = setup_with(
                vec![project_with(|spec| {
                    spec.dir = project_dir.display().to_string();
                    spec.repos = vec![repo.display().to_string()];
                })],
                |_| {},
            );
            env.storage
                .record_thread(&NewThread {
                    id: "t1".into(),
                    project: "p1".into(),
                    slug: "login".into(),
                    repo: Some(repo.display().to_string()),
                    dir: dir.display().to_string(),
                    task: "t".into(),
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
                .set_thread_state("t1", ThreadState::Working, &ThreadFields::default())
                .unwrap();
            fs::write(format!("{}.handoff.md", dir.display()), "done\n").unwrap();
            let _ = env
                .storage
                .resolve_thread(
                    "t1",
                    &Resolved {
                        resolution: ThreadResolution::Owner,
                        head: Some(head),
                        kept: Some("worktree kept: test".into()),
                    },
                )
                .unwrap();
            let _ = env
                .threads
                .resolve(Some(&json!({ "id": "t1", "discard": true })))
                .await
                .unwrap();
        }

        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join(".gitattributes"), "two filter=c7\n").unwrap();
            git(&t.dir, &["add", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "attr"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let inc = Path::new(&t.dir).join("included.cfg");
            fs::write(
                &inc,
                format!("[filter \"c7\"]\n\tclean = {}\n", cmd("included-config")),
            )
            .unwrap();
            git(&t.dir, &["add", "included.cfg"]);
            git(&t.dir, &["commit", "--quiet", "-m", "inc"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "include.path", inc.to_str().unwrap()]);
            stat_dirty(&Path::new(&t.dir).join("two"));
            let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
        }

        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join(".gitattributes"), "two filter=c8\n").unwrap();
            git(&t.dir, &["add", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "attr"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            stat_dirty(&Path::new(&t.dir).join("two"));
            let cfg_path = Path::new(&t.repo).join(".git/config");
            let base_cfg = fs::read(&cfg_path).unwrap();
            let mut late_cfg = base_cfg.clone();
            late_cfg.extend_from_slice(
                format!("\n[filter \"c8\"]\n\tclean = {}\n", cmd("config-swap")).as_bytes(),
            );
            let tmp_cfg = cfg_path.with_extension("tmp");
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let racer = {
                let stop = std::sync::Arc::clone(&stop);
                let target = cfg_path.clone();
                let base_copy = base_cfg.clone();
                std::thread::spawn(move || {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        for body in [&late_cfg, &base_copy] {
                            let _ = fs::write(&tmp_cfg, body);
                            let _ = fs::rename(&tmp_cfg, &target);
                        }
                    }
                })
            };
            fs::write(Path::new(&t.dir).join("keep-dirty.txt"), "draft\n").unwrap();
            let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
            for _ in 0..12 {
                let _ = t
                    .resolve(json!({ "id": "t1", "discard": true }))
                    .await
                    .unwrap();
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
            racer.join().unwrap();
            fs::write(&cfg_path, &base_cfg).unwrap();
        }

        let mut triggered: Vec<_> = fs::read_dir(&markers)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        triggered.sort();
        assert!(
            triggered.is_empty(),
            "repo commands must not run during cleanup: {triggered:?}"
        );
    });
}

fn lfs_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

fn lfs_pointer(bytes: &[u8]) -> String {
    let hex = lfs_hex(bytes);
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{hex}\nsize {}\n",
        bytes.len()
    )
}

fn commit_lfs_file(dir: &str, path: &str, content: &[u8], executable: bool) {
    let hex = lfs_hex(content);
    let ptr = lfs_pointer(content);
    let common = git(
        dir,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    let obj = Path::new(common.trim())
        .join("lfs/objects")
        .join(&hex[..2])
        .join(&hex[2..4])
        .join(&hex);
    fs::create_dir_all(obj.parent().unwrap()).unwrap();
    fs::write(&obj, content).unwrap();
    let full = Path::new(dir).join(path);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&full, &ptr).unwrap();
    if executable {
        fs::set_permissions(&full, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(dir, &["add", path]);
    git(dir, &["commit", "--quiet", "-m", &format!("lfs {path}")]);
    fs::write(&full, content).unwrap();
    if executable {
        fs::set_permissions(&full, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(
        Command::new("touch")
            .args(["-t", "203001010000", full.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn cleanup_handles_git_lfs_clean_and_dirty_without_running_filter() {
    run(async {
        let markers = Path::new(&support::keep_dir()).join("markers");
        fs::create_dir_all(&markers).unwrap();
        let lfs_cmd = format!(
            "sh -c 'touch {} && cat'",
            markers.join("lfs-clean").display()
        );

        {
            let t = setup(None, true);
            fs::write(
                Path::new(&t.dir).join(".gitattributes"),
                "*.bin filter=lfs diff=lfs merge=lfs -text\n",
            )
            .unwrap();
            git(&t.dir, &["add", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "lfs attrs"]);
            fs::write(
                Path::new(&t.repo).join(".git/info/attributes"),
                "*.dat filter=lfs\n",
            )
            .unwrap();
            commit_lfs_file(&t.dir, "asset.bin", b"\x00binary-payload-1234\xff", false);
            commit_lfs_file(&t.dir, "tool.bin", b"#!/bin/sh\necho hi\n", true);
            commit_lfs_file(&t.dir, "empty.bin", b"", false);
            commit_lfs_file(&t.dir, "info.dat", b"via info attributes\n", false);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "filter.lfs.clean", &lfs_cmd]);

            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "{res}");
            assert!(!Path::new(&t.dir).exists());
        }

        for case in [
            "same-size",
            "diff-size",
            "mode",
            "symlink",
            "staged",
            "missing-lfs-object",
            "wrong-size-lfs-object",
        ] {
            let t = setup(None, true);
            fs::write(
                Path::new(&t.dir).join(".gitattributes"),
                "*.bin filter=lfs -text\n",
            )
            .unwrap();
            git(&t.dir, &["add", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "lfs attrs"]);
            commit_lfs_file(&t.dir, "asset.bin", b"original-16bytes", false);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "filter.lfs.clean", &lfs_cmd]);
            let full = Path::new(&t.dir).join("asset.bin");
            match case {
                "same-size" => fs::write(&full, b"modified-16bytes").unwrap(),
                "diff-size" => fs::write(&full, b"short").unwrap(),
                "mode" => fs::set_permissions(&full, fs::Permissions::from_mode(0o755)).unwrap(),
                "symlink" => {
                    let ext = Path::new(&support::keep_dir()).join("target.bin");
                    fs::write(&ext, b"original-16bytes").unwrap();
                    fs::remove_file(&full).unwrap();
                    std::os::unix::fs::symlink(&ext, &full).unwrap();
                }
                "staged" => {
                    let new_ptr = lfs_pointer(b"new-staged-bytes");
                    fs::write(&full, &new_ptr).unwrap();
                    git(&t.dir, &["-c", "filter.lfs.clean=", "add", "asset.bin"]);
                    fs::write(&full, b"new-staged-bytes").unwrap();
                }
                "missing-lfs-object" => {
                    let lfs_dir = Path::new(&t.repo).join(".git/lfs/objects");
                    let _ = fs::remove_dir_all(&lfs_dir);
                }
                "wrong-size-lfs-object" => {
                    let hex = lfs_hex(b"original-16bytes");
                    let obj = Path::new(&t.repo)
                        .join(".git/lfs/objects")
                        .join(&hex[..2])
                        .join(&hex[2..4])
                        .join(&hex);
                    fs::create_dir_all(obj.parent().unwrap()).unwrap();
                    fs::write(&obj, b"truncated").unwrap();
                }
                _ => unreachable!(),
            }
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: uncommitted changes",
                "dirty LFS case {case}: {res}"
            );
            assert!(Path::new(&t.dir).is_dir());
        }

        {
            let t = setup(None, true);
            fs::write(
                Path::new(&t.dir).join(".gitattributes"),
                "custom.txt filter=other\n",
            )
            .unwrap();
            fs::write(Path::new(&t.dir).join("custom.txt"), "CLEANED\n").unwrap();
            git(&t.dir, &["add", ".gitattributes", "custom.txt"]);
            git(&t.dir, &["commit", "--quiet", "-m", "custom"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            fs::write(Path::new(&t.dir).join("custom.txt"), "smudged-raw\n").unwrap();
            git(
                &t.repo,
                &[
                    "config",
                    "filter.other.clean",
                    &format!(
                        "sh -c 'touch {} && printf \"CLEANED\\n\"'",
                        markers.join("other-clean").display()
                    ),
                ],
            );
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], "worktree kept: uncommitted changes", "{res}");
            assert!(Path::new(&t.dir).is_dir());
        }

        let fired: Vec<_> = fs::read_dir(&markers)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(fired.is_empty(), "LFS/custom filter ran: {fired:?}");
    });
}

#[test]
fn cleanup_handles_autocrlf_filemode_split_index_sha256_and_excludes() {
    run(async {
        let touch_dirty = |path: &Path| {
            assert!(
                Command::new("touch")
                    .args(["-t", "203001010000", path.to_str().unwrap()])
                    .status()
                    .unwrap()
                    .success()
            );
        };

        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join("text.txt"), "line1\nline2\n").unwrap();
            git(&t.dir, &["add", "text.txt"]);
            git(&t.dir, &["commit", "--quiet", "-m", "lf"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "core.autocrlf", "true"]);
            fs::remove_file(Path::new(&t.dir).join("text.txt")).unwrap();
            git(&t.dir, &["checkout", "--", "text.txt"]);
            assert_eq!(
                fs::read(Path::new(&t.dir).join("text.txt")).unwrap(),
                b"line1\r\nline2\r\n"
            );
            touch_dirty(&Path::new(&t.dir).join("text.txt"));
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "{res}");
            assert!(!Path::new(&t.dir).exists());
        }
        {
            let t = setup(None, true);
            fs::write(Path::new(&t.dir).join("text.txt"), "line1\nline2\n").unwrap();
            git(&t.dir, &["add", "text.txt"]);
            git(&t.dir, &["commit", "--quiet", "-m", "lf"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "core.autocrlf", "true"]);
            fs::write(Path::new(&t.dir).join("text.txt"), "line1\r\nedited\r\n").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], "worktree kept: uncommitted changes", "{res}");
        }

        {
            let t = setup(None, true);
            git(&t.repo, &["config", "core.fileMode", "false"]);
            touch_dirty(&Path::new(&t.dir).join("two"));
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "{res}");
            assert!(!Path::new(&t.dir).exists());
        }

        {
            let t = setup(None, true);
            git(&t.dir, &["update-index", "--split-index"]);
            touch_dirty(&Path::new(&t.dir).join("two"));
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "{res}");
            assert!(!Path::new(&t.dir).exists());
        }
        {
            let t = setup(None, true);
            git(&t.dir, &["update-index", "--split-index"]);
            fs::write(Path::new(&t.dir).join("two"), "dirty").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], "worktree kept: uncommitted changes", "{res}");
        }

        {
            let fake_home = Path::new(&support::keep_dir()).join("home");
            fs::create_dir_all(&fake_home).unwrap();
            let global_ign = fake_home.join("global-ignore");
            fs::write(&global_ign, "target/\n").unwrap();
            fs::write(
                fake_home.join(".gitconfig"),
                format!("[core]\n\texcludesFile = {}\n", global_ign.display()),
            )
            .unwrap();
            let wrap_git = Path::new(&support::keep_dir()).join("home-git");
            fs::write(
                &wrap_git,
                format!(
                    "#!/bin/sh\nexport HOME='{}'\nexec '{}' \"$@\"\n",
                    fake_home.display(),
                    common::git_path()
                ),
            )
            .unwrap();
            fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();

            let t = setup(Some(wrap_git.display().to_string()), true);
            fs::create_dir_all(Path::new(&t.dir).join("target")).unwrap();
            fs::write(Path::new(&t.dir).join("target/out"), "build").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "global ignore cache: {res}");
            assert!(!Path::new(&t.dir).exists());

            let spaced_ign = fake_home.join("global-ignore ");
            fs::write(&spaced_ign, "target/\n").unwrap();
            let too_long = fake_home.join("too-long");
            fs::write(&too_long, "#\n".repeat(200_000)).unwrap();
            let config = fake_home.join(".gitconfig");
            let excludes = |path: &str| format!("[core]\n\texcludesFile = \"{path}\"\n");
            for (content, kept_failed, add_ignored) in [
                (excludes("/dev/null"), false, false),
                (
                    excludes(&fake_home.join("absent").display().to_string()),
                    false,
                    false,
                ),
                (excludes(&spaced_ign.display().to_string()), false, true),
                (excludes(&too_long.display().to_string()), true, false),
                (excludes(&fake_home.display().to_string()), true, false),
                ("[core\n".to_string(), true, false),
            ] {
                fs::write(&config, &content).unwrap();
                let tc = setup(Some(wrap_git.display().to_string()), true);
                if add_ignored {
                    fs::create_dir_all(Path::new(&tc.dir).join("target")).unwrap();
                    fs::write(Path::new(&tc.dir).join("target/out"), "build").unwrap();
                }
                let rc = tc.resolve(json!({ "id": "t1" })).await.unwrap();
                if kept_failed {
                    assert!(
                        rc["kept"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("cleanup failed: ")),
                        "unreadable global ignore must fail closed ({content}): {rc}"
                    );
                    assert!(Path::new(&tc.dir).is_dir(), "{content}");
                } else {
                    assert_eq!(rc["kept"], Value::Null, "{content}: {rc}");
                    assert!(!Path::new(&tc.dir).exists(), "{content}");
                }
            }

            let t2 = setup(None, true);
            fs::write(Path::new(&t2.repo).join(".git/info/exclude"), "target/\n").unwrap();
            fs::create_dir_all(Path::new(&t2.dir).join("target")).unwrap();
            fs::write(Path::new(&t2.dir).join("target/out"), "build").unwrap();
            let res2 = t2.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res2["kept"], Value::Null, "info/exclude cache: {res2}");
            assert!(!Path::new(&t2.dir).exists());

            let t3 = setup(None, true);
            let ext = Path::new(&support::keep_dir()).join("ext-exclude");
            fs::write(&ext, "*.tmp\n").unwrap();
            let info_ex = Path::new(&t3.repo).join(".git/info/exclude");
            let _ = fs::remove_file(&info_ex);
            std::os::unix::fs::symlink(&ext, &info_ex).unwrap();
            let res3 = t3.resolve(json!({ "id": "t1" })).await.unwrap();
            assert!(
                res3["kept"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("cleanup failed: ")),
                "symlinked info/exclude must fail closed: {res3}"
            );
            assert!(Path::new(&t3.dir).is_dir());
        }

        for dirty in [false, true] {
            let root = fs::canonicalize(support::keep_dir()).unwrap();
            let repo = root.join("repo");
            let remote = root.join("origin.git");
            let project_dir = root.join("project");
            fs::create_dir_all(project_dir.join("threads")).unwrap();
            let dir = project_dir.join("threads/t1");
            assert!(
                Command::new(common::git_path())
                    .args([
                        "init",
                        "--quiet",
                        "--object-format=sha256",
                        "-b",
                        "main",
                        repo.to_str().unwrap(),
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            fs::write(repo.join("one"), "one\n").unwrap();
            fs::write(repo.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
            git(repo.to_str().unwrap(), &["add", "."]);
            git(repo.to_str().unwrap(), &["commit", "--quiet", "-m", "init"]);
            assert!(
                Command::new(common::git_path())
                    .args([
                        "init",
                        "--quiet",
                        "--bare",
                        "--object-format=sha256",
                        "-b",
                        "main",
                        remote.to_str().unwrap(),
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            git(
                repo.to_str().unwrap(),
                &["remote", "add", "origin", remote.to_str().unwrap()],
            );
            git(
                repo.to_str().unwrap(),
                &["push", "--quiet", "origin", "HEAD:main"],
            );
            git(
                repo.to_str().unwrap(),
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    BRANCH,
                    dir.to_str().unwrap(),
                    "main",
                ],
            );
            commit_lfs_file(dir.to_str().unwrap(), "blob.bin", b"sha256-lfs-body", false);
            git(
                dir.to_str().unwrap(),
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            if dirty {
                fs::write(dir.join("blob.bin"), b"sha256-lfs-EDIT").unwrap();
            }
            fs::write(format!("{}.handoff.md", dir.display()), "done\n").unwrap();
            let env = setup_with(
                vec![project_with(|spec| {
                    spec.dir = project_dir.display().to_string();
                    spec.repos = vec![repo.display().to_string()];
                })],
                |_| {},
            );
            env.storage
                .record_thread(&NewThread {
                    id: "t1".into(),
                    project: "p1".into(),
                    slug: "login".into(),
                    repo: Some(repo.display().to_string()),
                    dir: dir.display().to_string(),
                    task: "t".into(),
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
                .prepare_thread("t1", Some((BRANCH, "main")))
                .unwrap();
            env.storage
                .set_thread_state("t1", ThreadState::Working, &ThreadFields::default())
                .unwrap();
            let res = env
                .threads
                .resolve(Some(&json!({ "id": "t1" })))
                .await
                .unwrap()
                .to_value();
            if dirty {
                assert_eq!(res["kept"], "worktree kept: uncommitted changes", "{res}");
                assert!(dir.is_dir());
            } else {
                assert_eq!(res["kept"], Value::Null, "{res}");
                assert!(!dir.exists());
            }
        }
    });
}

#[test]
fn cleanup_handles_submodules_clean_and_dirty_without_running_commands() {
    run(async {
        let markers = Path::new(&support::keep_dir()).join("markers");
        fs::create_dir_all(&markers).unwrap();
        let make_sub_repo = |name: &str, lfs: bool| {
            let sub_origin = Path::new(&support::keep_dir()).join(name);
            fs::create_dir_all(&sub_origin).unwrap();
            git(
                sub_origin.to_str().unwrap(),
                &["init", "--quiet", "-b", "main"],
            );
            fs::write(sub_origin.join("s.txt"), "sub\n").unwrap();
            if lfs {
                fs::write(
                    sub_origin.join(".gitattributes"),
                    "*.bin filter=lfs -text\n",
                )
                .unwrap();
                git(sub_origin.to_str().unwrap(), &["add", "."]);
                git(
                    sub_origin.to_str().unwrap(),
                    &["commit", "--quiet", "-m", "sub"],
                );
                let ptr = lfs_pointer(b"sub-lfs-data");
                fs::write(sub_origin.join("sub.bin"), &ptr).unwrap();
                git(sub_origin.to_str().unwrap(), &["add", "sub.bin"]);
                git(
                    sub_origin.to_str().unwrap(),
                    &["commit", "--quiet", "-m", "sub lfs"],
                );
            } else {
                fs::write(sub_origin.join(".gitattributes"), "*.txt filter=subc\n").unwrap();
                git(sub_origin.to_str().unwrap(), &["add", "."]);
                git(
                    sub_origin.to_str().unwrap(),
                    &["commit", "--quiet", "-m", "sub"],
                );
            }
            sub_origin
        };

        {
            let t = setup(None, true);
            let sub_origin = make_sub_repo("sub-clean", false);
            git(
                &t.dir,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_origin.to_str().unwrap(),
                    "sub",
                ],
            );
            git(&t.dir, &["commit", "--quiet", "-m", "add sub"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let sub_dir = Path::new(&t.dir).join("sub");
            git(
                sub_dir.to_str().unwrap(),
                &[
                    "config",
                    "filter.subc.clean",
                    &format!(
                        "sh -c 'touch {} && cat'",
                        markers.join("sub-clean").display()
                    ),
                ],
            );
            assert!(
                Command::new("touch")
                    .args([
                        "-t",
                        "203001010000",
                        sub_dir.join("s.txt").to_str().unwrap()
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], "worktree kept: contains a submodule", "{res}");
            assert!(Path::new(&t.dir).is_dir());
        }

        for case in ["modified", "untracked", "moved-head"] {
            let t = setup(None, true);
            let sub_origin = make_sub_repo(&format!("sub-{case}"), false);
            git(
                &t.dir,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_origin.to_str().unwrap(),
                    "sub",
                ],
            );
            git(&t.dir, &["commit", "--quiet", "-m", "add sub"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let sub_dir = Path::new(&t.dir).join("sub");
            match case {
                "modified" => fs::write(sub_dir.join("s.txt"), "edited\n").unwrap(),
                "untracked" => fs::write(sub_dir.join("draft.txt"), "untracked\n").unwrap(),
                "moved-head" => {
                    fs::write(sub_dir.join("extra.txt"), "committed\n").unwrap();
                    git(sub_dir.to_str().unwrap(), &["add", "extra.txt"]);
                    git(
                        sub_dir.to_str().unwrap(),
                        &["commit", "--quiet", "-m", "sub commit"],
                    );
                }
                _ => unreachable!(),
            }
            git(
                sub_dir.to_str().unwrap(),
                &[
                    "config",
                    "filter.subc.clean",
                    &format!(
                        "sh -c 'touch {} && cat'",
                        markers.join(format!("sub-{case}")).display()
                    ),
                ],
            );
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: uncommitted changes",
                "dirty submodule {case}: {res}"
            );
            assert!(Path::new(&t.dir).is_dir());
        }

        {
            let t = setup(None, true);
            let sub_origin = make_sub_repo("sub-lfs", true);
            git(
                &t.dir,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_origin.to_str().unwrap(),
                    "sub",
                ],
            );
            git(&t.dir, &["commit", "--quiet", "-m", "add sub lfs"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let sub_dir = Path::new(&t.dir).join("sub");
            let sub_common = git(
                sub_dir.to_str().unwrap(),
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            );
            let sub_hex = lfs_hex(b"sub-lfs-data");
            let sub_obj = Path::new(sub_common.trim())
                .join("lfs/objects")
                .join(&sub_hex[..2])
                .join(&sub_hex[2..4])
                .join(&sub_hex);
            fs::create_dir_all(sub_obj.parent().unwrap()).unwrap();
            fs::write(&sub_obj, b"sub-lfs-data").unwrap();
            fs::write(sub_dir.join("sub.bin"), b"sub-lfs-data").unwrap();
            assert!(
                Command::new("touch")
                    .args([
                        "-t",
                        "203001010000",
                        sub_dir.join("sub.bin").to_str().unwrap()
                    ])
                    .status()
                    .unwrap()
                    .success()
            );
            git(
                sub_dir.to_str().unwrap(),
                &[
                    "config",
                    "filter.lfs.clean",
                    &format!("sh -c 'touch {} && cat'", markers.join("sub-lfs").display()),
                ],
            );
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], "worktree kept: contains a submodule", "{res}");
            assert!(Path::new(&t.dir).is_dir());
        }

        for case in [
            "unpushed-in-gitlink",
            "local-branch",
            "stash",
            "ignored-local",
            "assume-unchanged",
            "skip-worktree",
            "gitlink-without-gitmodules",
            "upgrade-reconcile",
        ] {
            let t = setup(None, true);
            let sub_origin = make_sub_repo(&format!("sub-keep-{case}"), false);
            git(
                &t.dir,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_origin.to_str().unwrap(),
                    "sub",
                ],
            );
            git(&t.dir, &["commit", "--quiet", "-m", "add sub"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let sub = format!("{}/sub", t.dir);
            let mut preserved_oid = String::new();
            match case {
                "unpushed-in-gitlink" => {
                    fs::write(format!("{sub}/work.txt"), "days of work\n").unwrap();
                    git(&sub, &["add", "."]);
                    git(&sub, &["commit", "--quiet", "-m", "unpushed"]);
                    preserved_oid = git(&sub, &["rev-parse", "HEAD"]);
                    git(&t.dir, &["add", "sub"]);
                    git(&t.dir, &["commit", "--quiet", "-m", "bump sub"]);
                    git(
                        &t.dir,
                        &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
                    );
                }
                "local-branch" | "upgrade-reconcile" => {
                    git(&sub, &["checkout", "--quiet", "-b", "feature"]);
                    fs::write(format!("{sub}/work.txt"), "days of work\n").unwrap();
                    git(&sub, &["add", "."]);
                    git(&sub, &["commit", "--quiet", "-m", "unpushed"]);
                    preserved_oid = git(&sub, &["rev-parse", "HEAD"]);
                    git(&sub, &["checkout", "--quiet", "main"]);
                }
                "stash" => {
                    fs::write(format!("{sub}/s.txt"), "stashed\n").unwrap();
                    git(&sub, &["stash", "--quiet"]);
                    preserved_oid = git(&sub, &["rev-parse", "refs/stash"]);
                }
                "ignored-local" => {
                    fs::write(format!("{sub}/.gitignore"), "*.local\n").unwrap();
                    git(&sub, &["add", ".gitignore"]);
                    git(&sub, &["commit", "--quiet", "-m", "ign"]);
                    git(&t.dir, &["add", "sub"]);
                    git(&t.dir, &["commit", "--quiet", "-m", "bump"]);
                    git(
                        &t.dir,
                        &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
                    );
                    fs::write(format!("{sub}/only.local"), "precious\n").unwrap();
                }
                "assume-unchanged" => {
                    git(&sub, &["update-index", "--assume-unchanged", "s.txt"]);
                    fs::write(format!("{sub}/s.txt"), "edited\n").unwrap();
                }
                "skip-worktree" => {
                    git(&sub, &["update-index", "--skip-worktree", "s.txt"]);
                    fs::write(format!("{sub}/s.txt"), "edited\n").unwrap();
                }
                "gitlink-without-gitmodules" => {
                    git(&t.dir, &["rm", "--quiet", ".gitmodules"]);
                    git(&t.dir, &["commit", "--quiet", "-m", "drop gitmodules"]);
                    git(
                        &t.dir,
                        &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
                    );
                }
                _ => unreachable!(),
            }
            if case == "upgrade-reconcile" {
                let keep = format!("{}/keep", t.dir);
                fs::write(&keep, "x").unwrap();
                let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
                fs::remove_file(&keep).unwrap();
                t.t.storage
                    .set_thread_kept(
                        "t1",
                        Some("cleanup failed: fatal: working trees containing submodules cannot be moved or removed"),
                    )
                    .unwrap();
                t.t.storage.kept_retry("t1", 3, None).unwrap();
                let first = (t.t.restart)(&|_| {});
                drop(first);
                let again = (t.t.restart)(&|_| {});
                for _ in 0..4 {
                    again.sweep().await.unwrap();
                }
                assert_eq!(
                    t.t.thread("t1").kept.as_deref(),
                    Some("worktree kept: contains a submodule")
                );
            } else {
                let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
                assert_eq!(
                    res["kept"], "worktree kept: contains a submodule",
                    "case {case}: {res}"
                );
            }
            assert!(Path::new(&t.dir).is_dir(), "case {case} deleted worktree");
            if !preserved_oid.is_empty() {
                assert!(
                    Command::new(common::git_path())
                        .args(["-C", &sub, "cat-file", "-e", preserved_oid.trim()])
                        .status()
                        .unwrap()
                        .success(),
                    "case {case} lost commit {preserved_oid}"
                );
            }
        }

        // Empty .gitmodules with a repository clean filter must not execute the
        // filter during final removal.
        {
            let t = setup(None, true);
            fs::write(format!("{}/.gitmodules", t.dir), "").unwrap();
            fs::write(format!("{}/.gitattributes", t.dir), "two filter=cmod\n").unwrap();
            git(&t.dir, &["add", ".gitmodules", ".gitattributes"]);
            git(&t.dir, &["commit", "--quiet", "-m", "empty gitmodules"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(
                &t.repo,
                &[
                    "config",
                    "filter.cmod.clean",
                    &format!(
                        "sh -c 'touch {} && cat'",
                        markers.join("empty-gitmodules-filter").display()
                    ),
                ],
            );
            assert!(
                Command::new("touch")
                    .args(["-t", "203001010000", &format!("{}/two", t.dir)])
                    .status()
                    .unwrap()
                    .success()
            );
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "{res}");
            assert!(!Path::new(&t.dir).exists());
        }

        // A file written right after the pre-move status check (including when
        // .gitmodules is present) must be caught on the moved directory and restored.
        for with_gitmodules in [false, true] {
            let count = Path::new(&support::keep_dir()).join("status-count");
            let wrap = Path::new(&support::keep_dir()).join("late-write-git");
            let dir_marker = Path::new(&support::keep_dir()).join("late-dir");
            fs::write(
                &wrap,
                format!(
                    "#!/bin/sh\n'{}' \"$@\"\nrc=$?\ncase \"$*\" in *\" status \"*\"--porcelain\"*) n=$(cat '{}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{}'; if [ \"$n\" -eq 2 ]; then d=$(cat '{}'); echo late > \"$d/late.txt\"; fi;; esac\nexit $rc\n",
                    common::git_path(),
                    count.display(),
                    count.display(),
                    dir_marker.display(),
                ),
            )
            .unwrap();
            fs::set_permissions(&wrap, fs::Permissions::from_mode(0o755)).unwrap();
            let t = setup(Some(wrap.display().to_string()), true);
            fs::write(&dir_marker, &t.dir).unwrap();
            if with_gitmodules {
                fs::write(format!("{}/.gitmodules", t.dir), "").unwrap();
                git(&t.dir, &["add", ".gitmodules"]);
                git(&t.dir, &["commit", "--quiet", "-m", "empty gitmodules"]);
                git(
                    &t.dir,
                    &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
                );
            }
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: worktree changed during cleanup",
                "late write with_gitmodules={with_gitmodules}: {res}"
            );
            assert!(
                Path::new(&t.dir).join("late.txt").exists(),
                "late write lost (with_gitmodules={with_gitmodules})"
            );
        }

        // A nested repository inside a disposable cache path must not be deleted.
        {
            let t = setup(None, true);
            fs::write(format!("{}/.gitignore", t.dir), "target/\n").unwrap();
            git(&t.dir, &["add", ".gitignore"]);
            git(&t.dir, &["commit", "--quiet", "-m", "ign target"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let nested = format!("{}/target", t.dir);
            fs::create_dir_all(&nested).unwrap();
            git(&nested, &["init", "--quiet", "-b", "main"]);
            fs::write(format!("{nested}/work.txt"), "nested repo\n").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert!(
                res["kept"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("worktree kept: ")),
                "nested git repo inside target/ must be kept: {res}"
            );
            assert!(Path::new(&nested).join("work.txt").exists());
        }

        let fired: Vec<_> = fs::read_dir(&markers)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(fired.is_empty(), "submodule command ran: {fired:?}");
    });
}

#[test]
fn cleanup_honors_effective_excludes_ignorecase_and_repo_settings() {
    run(async {
        let touch_dirty = |path: &Path| {
            assert!(
                Command::new("touch")
                    .args(["-t", "203001010000", path.to_str().unwrap()])
                    .status()
                    .unwrap()
                    .success()
            );
        };

        // 1. Local core.excludesFile overrides global ignore (target/keep.rs must stay uncommitted).
        {
            let fake_home = Path::new(&support::keep_dir()).join("home-local");
            fs::create_dir_all(&fake_home).unwrap();
            let global_ign = fake_home.join("global-ignore");
            fs::write(&global_ign, "target/\n").unwrap();
            fs::write(
                fake_home.join(".gitconfig"),
                format!("[core]\n\texcludesFile = {}\n", global_ign.display()),
            )
            .unwrap();
            let wrap = Path::new(&support::keep_dir()).join("git-local-excl");
            fs::write(
                &wrap,
                format!(
                    "#!/bin/sh\nexport HOME='{}'\nunset XDG_CONFIG_HOME\nexec '{}' \"$@\"\n",
                    fake_home.display(),
                    common::git_path()
                ),
            )
            .unwrap();
            fs::set_permissions(&wrap, fs::Permissions::from_mode(0o755)).unwrap();

            let t = setup(Some(wrap.display().to_string()), true);
            let own = format!("{}/.git/own-ignore", t.repo);
            fs::write(&own, "*.tmp\n").unwrap();
            git(&t.repo, &["config", "core.excludesFile", &own]);
            fs::create_dir_all(format!("{}/target", t.dir)).unwrap();
            fs::write(format!("{}/target/keep.rs", t.dir), "precious\n").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: uncommitted changes",
                "local excludesFile override: {res}"
            );
            assert!(Path::new(&t.dir).join("target/keep.rs").exists());
        }

        // 2. Global [include] sets core.excludesFile, overriding earlier excludesFile.
        {
            let fake_home = Path::new(&support::keep_dir()).join("home-inc");
            fs::create_dir_all(&fake_home).unwrap();
            let old_ign = fake_home.join("old-ignore");
            fs::write(&old_ign, "target/\n").unwrap();
            let inc_ign = fake_home.join("inc-ignore");
            fs::write(&inc_ign, "*.tmp\n").unwrap();
            let inc_cfg = fake_home.join("inc.gitconfig");
            fs::write(
                &inc_cfg,
                format!("[core]\n\texcludesFile = {}\n", inc_ign.display()),
            )
            .unwrap();
            fs::write(
                fake_home.join(".gitconfig"),
                format!(
                    "[core]\n\texcludesFile = {}\n[include]\n\tpath = {}\n",
                    old_ign.display(),
                    inc_cfg.display()
                ),
            )
            .unwrap();
            let wrap = Path::new(&support::keep_dir()).join("git-inc-excl");
            fs::write(
                &wrap,
                format!(
                    "#!/bin/sh\nexport HOME='{}'\nunset XDG_CONFIG_HOME\nexec '{}' \"$@\"\n",
                    fake_home.display(),
                    common::git_path()
                ),
            )
            .unwrap();
            fs::set_permissions(&wrap, fs::Permissions::from_mode(0o755)).unwrap();

            let t = setup(Some(wrap.display().to_string()), true);
            fs::create_dir_all(format!("{}/target", t.dir)).unwrap();
            fs::write(format!("{}/target/keep.rs", t.dir), "precious\n").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: uncommitted changes",
                "included global excludesFile: {res}"
            );
            assert!(Path::new(&t.dir).join("target/keep.rs").exists());
        }

        // 3. core.ignoreCase = true with case-insensitive negation in .gitignore.
        {
            let t = setup(None, true);
            git(&t.repo, &["config", "core.ignoreCase", "true"]);
            fs::write(
                format!("{}/.gitignore", t.dir),
                "/target/*\n!/TARGET/keep.rs\n",
            )
            .unwrap();
            git(&t.dir, &["add", ".gitignore"]);
            git(&t.dir, &["commit", "--quiet", "-m", "ignore"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            fs::create_dir_all(format!("{}/target", t.dir)).unwrap();
            fs::write(format!("{}/target/keep.rs", t.dir), "precious\n").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: uncommitted changes",
                "core.ignoreCase negation: {res}"
            );
            assert!(Path::new(&t.dir).join("target/keep.rs").exists());
        }

        // 4. Bare [core] autocrlf key (valueless = true).
        {
            let t = setup(None, true);
            fs::write(format!("{}/text.txt", t.dir), "a\nb\n").unwrap();
            git(&t.dir, &["add", "text.txt"]);
            git(&t.dir, &["commit", "--quiet", "-m", "lf"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let cfg_path = format!("{}/.git/config", t.repo);
            let mut cfg = fs::read_to_string(&cfg_path).unwrap();
            cfg.push_str("\n[core]\n\tautocrlf\n");
            fs::write(&cfg_path, cfg).unwrap();
            fs::remove_file(format!("{}/text.txt", t.dir)).unwrap();
            git(&t.dir, &["checkout", "--", "text.txt"]);
            assert_eq!(
                fs::read(format!("{}/text.txt", t.dir)).unwrap(),
                b"a\r\nb\r\n"
            );
            touch_dirty(&Path::new(&t.dir).join("text.txt"));
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "bare autocrlf: {res}");
            assert!(!Path::new(&t.dir).exists());
        }

        // 5. core.attributesFile (effective) with eol=crlf.
        {
            let t = setup(None, true);
            fs::write(format!("{}/text.txt", t.dir), "a\nb\n").unwrap();
            git(&t.dir, &["add", "text.txt"]);
            git(&t.dir, &["commit", "--quiet", "-m", "lf"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            let attrs = format!("{}/.git/own-attrs", t.repo);
            fs::write(&attrs, "*.txt text eol=crlf\n").unwrap();
            git(&t.repo, &["config", "core.attributesFile", &attrs]);
            fs::remove_file(format!("{}/text.txt", t.dir)).unwrap();
            git(&t.dir, &["checkout", "--", "text.txt"]);
            assert_eq!(
                fs::read(format!("{}/text.txt", t.dir)).unwrap(),
                b"a\r\nb\r\n"
            );
            touch_dirty(&Path::new(&t.dir).join("text.txt"));
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(res["kept"], Value::Null, "effective attributesFile: {res}");
            assert!(!Path::new(&t.dir).exists());
        }

        // 6. core.symlinks = false: clean link-as-file removed, edited link-as-file kept.
        for edited in [false, true] {
            let t = setup(None, true);
            std::os::unix::fs::symlink("two", Path::new(&t.dir).join("link")).unwrap();
            git(&t.dir, &["add", "link"]);
            git(&t.dir, &["commit", "--quiet", "-m", "link"]);
            git(
                &t.dir,
                &["push", "--quiet", "origin", &format!("HEAD:{BRANCH}")],
            );
            git(&t.repo, &["config", "core.symlinks", "false"]);
            fs::remove_file(Path::new(&t.dir).join("link")).unwrap();
            fs::write(
                Path::new(&t.dir).join("link"),
                if edited { "other" } else { "two" },
            )
            .unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            if edited {
                assert_eq!(
                    res["kept"], "worktree kept: uncommitted changes",
                    "symlinks=false edited: {res}"
                );
                assert!(Path::new(&t.dir).is_dir());
            } else {
                assert_eq!(res["kept"], Value::Null, "symlinks=false clean: {res}");
                assert!(!Path::new(&t.dir).exists());
            }
        }
    });
}

#[test]
fn cleanup_blocks_ls_remote_and_branch_hooks_from_repo_config() {
    run(async {
        let markers = Path::new(&support::keep_dir()).join("m3-markers");
        fs::create_dir_all(&markers).unwrap();

        for case in [
            "ext-url",
            "uploadpack",
            "sshcommand",
            "credential-helper",
            "ref-hook-default",
            "ref-hook-path",
        ] {
            let t = setup(None, true);
            let marker = markers.join(case);
            let touch_cmd = format!("touch {}", marker.display());
            match case {
                "ext-url" => {
                    let s = markers.join("ext.sh");
                    fs::write(&s, format!("#!/bin/sh\n{touch_cmd}\nexit 1\n")).unwrap();
                    fs::set_permissions(&s, fs::Permissions::from_mode(0o755)).unwrap();
                    git(&t.repo, &["config", "protocol.ext.allow", "always"]);
                    git(
                        &t.repo,
                        &[
                            "config",
                            "remote.origin.url",
                            &format!("ext::{}", s.display()),
                        ],
                    );
                    let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
                    assert!(
                        res["kept"]
                            .as_str()
                            .is_some_and(|s| s.contains("cannot verify origin")),
                        "ext:: must fail closed: {res}"
                    );
                }
                "uploadpack" => {
                    git(
                        &t.repo,
                        &[
                            "config",
                            "remote.origin.uploadpack",
                            &format!("sh -c '{touch_cmd}; exec git-upload-pack \"$@\"' --"),
                        ],
                    );
                    let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
                    assert_eq!(
                        res["kept"],
                        Value::Null,
                        "uploadpack ignored cleanly: {res}"
                    );
                    assert!(!Path::new(&t.dir).exists());
                }
                "sshcommand" => {
                    git(
                        &t.repo,
                        &[
                            "config",
                            "core.sshCommand",
                            &format!("sh -c '{touch_cmd}; exit 1'"),
                        ],
                    );
                    git(
                        &t.repo,
                        &["config", "remote.origin.url", "ssh://invalid.invalid/x.git"],
                    );
                    let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
                }
                "credential-helper" => {
                    git(
                        &t.repo,
                        &[
                            "config",
                            "credential.helper",
                            &format!("!{touch_cmd}; exit 1"),
                        ],
                    );
                    git(
                        &t.repo,
                        &[
                            "config",
                            "remote.origin.url",
                            "http://user@127.0.0.1:1/x.git",
                        ],
                    );
                    let _ = t.resolve(json!({ "id": "t1" })).await.unwrap();
                }
                "ref-hook-default" | "ref-hook-path" => {
                    let hooks_dir = if case == "ref-hook-default" {
                        format!("{}/.git/hooks", t.repo)
                    } else {
                        let custom = format!("{}/.git/custom-hooks", t.repo);
                        git(&t.repo, &["config", "core.hooksPath", &custom]);
                        custom
                    };
                    fs::create_dir_all(&hooks_dir).unwrap();
                    let hook = format!("{hooks_dir}/reference-transaction");
                    fs::write(&hook, format!("#!/bin/sh\n{touch_cmd}\n")).unwrap();
                    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
                    t.merged();
                    t.t.threads.pr_sweep().await.unwrap();
                    assert_eq!(t.t.thread("t1").kept, None, "{case}");
                    assert!(!Path::new(&t.dir).exists(), "{case}");
                }
                _ => unreachable!(),
            }
            assert!(!marker.exists(), "repo command ran for cleanup case {case}");
        }
    });
}

#[test]
fn cleanup_removes_uninitialized_submodule_matching_git_and_keeps_populated() {
    run(async {
        let make_sub_origin = |name: &str| {
            let sub_origin = Path::new(&support::keep_dir()).join(name);
            fs::create_dir_all(&sub_origin).unwrap();
            git(
                sub_origin.to_str().unwrap(),
                &["init", "--quiet", "-b", "main"],
            );
            fs::write(sub_origin.join("s.txt"), "sub\n").unwrap();
            git(sub_origin.to_str().unwrap(), &["add", "."]);
            git(
                sub_origin.to_str().unwrap(),
                &["commit", "--quiet", "-m", "sub"],
            );
            sub_origin
        };

        let setup_uninit_sub = |name: &str| {
            let t = setup(None, true);
            let sub_origin = make_sub_origin(name);
            git(
                &t.repo,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_origin.to_str().unwrap(),
                    "sub",
                ],
            );
            git(&t.repo, &["commit", "--quiet", "-m", "add sub on main"]);
            git(&t.repo, &["push", "--quiet", "origin", "HEAD:main"]);
            git(&t.repo, &["worktree", "remove", "--force", &t.dir]);
            git(&t.repo, &["branch", "-D", BRANCH]);
            git(
                &t.repo,
                &["worktree", "add", "--quiet", "-b", BRANCH, &t.dir, "main"],
            );
            git(
                &t.dir,
                &[
                    "push",
                    "--quiet",
                    "--force",
                    "origin",
                    &format!("HEAD:{BRANCH}"),
                ],
            );
            t
        };

        // M5 comparison: old `git worktree remove` removes an uninitialized submodule
        // worktree, and Fleet's new cleanup must match it.
        {
            let t = setup_uninit_sub("uninit-compare");
            let baseline_dir = format!("{}-baseline", t.dir);
            git(
                &t.repo,
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    "fleet/baseline-uninit",
                    &baseline_dir,
                    "main",
                ],
            );
            let old_ok = Command::new(common::git_path())
                .args(["-C", &t.repo, "worktree", "remove", &baseline_dir])
                .status()
                .unwrap()
                .success();
            assert!(
                old_ok,
                "baseline git worktree remove should remove uninit submodule"
            );
            assert!(!Path::new(&baseline_dir).exists());

            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"],
                Value::Null,
                "uninit submodule must be cleaned: {res}"
            );
            assert!(!Path::new(&t.dir).exists());
        }

        // Uninitialized submodule with --discard (even with unpushed commit) is also removed.
        {
            let t = setup_uninit_sub("uninit-discard");
            git(
                &t.dir,
                &["commit", "--quiet", "--allow-empty", "-m", "unpushed"],
            );
            let first = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                first["kept"],
                "worktree kept: HEAD is not verified on origin"
            );
            let second = t
                .resolve(json!({ "id": "t1", "discard": true }))
                .await
                .unwrap();
            assert_eq!(second["kept"], Value::Null, "uninit --discard: {second}");
            assert!(!Path::new(&t.dir).exists());
        }

        // Non-empty folder at an uninitialized submodule path must still be kept.
        {
            let t = setup_uninit_sub("uninit-files");
            fs::write(format!("{}/sub/precious.txt", t.dir), "work\n").unwrap();
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: uncommitted changes",
                "non-empty uninit submodule dir must be kept: {res}"
            );
            assert!(Path::new(&t.dir).join("sub/precious.txt").exists());
        }

        // Store left behind in `<gitdir>/modules` after deinit must still be kept.
        {
            let t = setup_uninit_sub("deinit-store");
            git(
                &t.dir,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "update",
                    "--init",
                    "--quiet",
                ],
            );
            git(&t.dir, &["submodule", "deinit", "--quiet", "sub"]);
            let res = t.resolve(json!({ "id": "t1" })).await.unwrap();
            assert_eq!(
                res["kept"], "worktree kept: contains a submodule",
                "leftover modules store must keep worktree: {res}"
            );
            assert!(Path::new(&t.dir).is_dir());
        }
    });
}

#[test]
fn keeps_the_left_aside_address_when_the_worktree_folder_was_recreated() {
    run(async {
        let count = Path::new(&support::keep_dir()).join("m2-count");
        let dir_file = Path::new(&support::keep_dir()).join("m2-dir");
        let wrap = Path::new(&support::keep_dir()).join("m2-recreate-git");
        fs::write(
            &wrap,
            format!(
                r#"#!/bin/sh
case "$*" in
    *" status "*"--porcelain"*)
        n=$(cat '{count}' 2>/dev/null || echo 0)
        n=$((n+1))
        echo $n > '{count}'
        if [ "$n" -eq 3 ]; then
            d=$(cat '{dir_file}')
            for arg in "$@"; do
                case "$arg" in
                    --work-tree=*) moved="${{arg#--work-tree=}}" ;;
                esac
            done
            mkdir -p "$d/dist"
            echo rebuilt > "$d/dist/out"
            echo precious > "$moved/late.txt"
        fi
        ;;
esac
exec '{git}' "$@"
"#,
                count = count.display(),
                dir_file = dir_file.display(),
                git = common::git_path(),
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap, fs::Permissions::from_mode(0o755)).unwrap();

        let t = setup(Some(wrap.display().to_string()), true);
        fs::write(&dir_file, &t.dir).unwrap();

        // First resolve moves aside, sees the change on the moved folder, and cannot put it back
        // because a process recreated `t.dir`.
        let first = t.resolve(json!({ "id": "t1" })).await.unwrap();
        let first_kept = first["kept"].as_str().unwrap_or_default();
        assert!(
            first_kept.contains("left at ") && first_kept.contains(".removing"),
            "first kept must name .removing path: {first}"
        );
        let aside = fs::read_dir(format!("{}/threads", t.project_dir))
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("t1.") && n.ends_with(".removing"))
            })
            .expect(".removing folder must exist");
        assert!(aside.join("late.txt").exists());

        // Later retries and restarts must keep showing the .removing address instead of
        // replacing it with "not a git repository".
        let expected = format!("worktree kept: worktree left at {}", aside.display());
        let retry = t.resolve(json!({ "id": "t1" })).await.unwrap();
        assert_eq!(
            retry["kept"], expected,
            "retry must preserve aside path: {retry}"
        );

        let again = (t.t.restart)(&|_| {});
        for _ in 0..3 {
            again.sweep().await.unwrap();
        }
        assert_eq!(
            t.t.thread("t1").kept.as_deref(),
            Some(expected.as_str()),
            "restart sweep must preserve aside path"
        );
        assert!(aside.join("late.txt").exists());

        // Once the recreated folder is cleared, the aside worktree is restored and its work kept.
        fs::remove_dir_all(&t.dir).unwrap();
        let restored = t.resolve(json!({ "id": "t1" })).await.unwrap();
        assert_eq!(
            restored["kept"], "worktree kept: uncommitted changes",
            "{restored}"
        );
        assert!(Path::new(&t.dir).join("late.txt").exists());
        assert!(!aside.exists());
    });
}

/// A git that runs `script` before it reads the moved worktree, with `$dir` the
/// folder of the worktree, `$moved` where it is now and `$real` the real git.
fn git_once_moved(script: &str) -> (String, String) {
    let control = support::keep_dir();
    let binary = format!("{control}/git");
    let dir_file = format!("{control}/dir");
    fs::write(
        &binary,
        format!(
            r#"#!/bin/sh
real='{git}'
case "$*" in
    *" status "*"--porcelain"*)
        for arg in "$@"; do
            case "$arg" in
                --work-tree=*.removing)
                    (
                        unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY
                        moved="${{arg#--work-tree=}}"
                        dir=$(cat '{dir_file}')
                        {script}
                        touch '{control}/ran'
                    ) >&2
                    ;;
            esac
        done
        ;;
esac
exec "$real" "$@"
"#,
            git = common::git_path(),
        ),
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    (binary, control)
}

#[test]
fn keeps_a_worktree_whose_head_moved_while_it_was_moved_aside() {
    run(async {
        let (binary, control) = git_once_moved(
            r#"gitdir=$(sed 's/^gitdir: //' "$moved/.git")
            late=$("$real" --git-dir="$gitdir" -c user.name=t -c user.email=t@example.test commit-tree -p HEAD -m late 'HEAD^{tree}')
            "$real" --git-dir="$gitdir" update-ref --no-deref HEAD "$late""#,
        );
        let t = setup(Some(binary), true);
        fs::write(format!("{control}/dir"), &t.dir).unwrap();
        git(&t.dir, &["checkout", "--quiet", "--detach"]);
        let result = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert!(Path::new(&format!("{control}/ran")).exists());
        assert_eq!(
            result["kept"],
            "worktree kept: worktree changed during cleanup"
        );
        assert_eq!(git(&t.dir, &["log", "-1", "--format=%s"]), "late");
        assert_eq!(git(&t.dir, &["rev-parse", "HEAD^"]), t.head);
    });
}

#[test]
fn keeps_an_ignored_plan_edited_while_the_worktree_was_moved_aside() {
    run(async {
        for path in ["PLAN.md", "docs/plan/20261119-early.md"] {
            let (binary, control) = git_once_moved(&format!("printf 'late' > \"$moved/{path}\""));
            let t = setup(Some(binary), true);
            fs::write(format!("{control}/dir"), &t.dir).unwrap();
            exclude(&t, "/PLAN.md\n/docs/plan/\n");
            fs::write(format!("{}/PLAN.md", t.dir), "plan").unwrap();
            plan(&t.dir, "20261119-early.md", "early");
            let result = t.resolve(json!({"id":"t1"})).await.unwrap();
            assert!(Path::new(&format!("{control}/ran")).exists());
            assert_eq!(
                result["kept"], "worktree kept: worktree changed during cleanup",
                "{path}"
            );
            assert_eq!(
                fs::read_to_string(format!("{}/{path}", t.dir)).unwrap(),
                "late"
            );
        }
    });
}

#[test]
fn keeps_both_folders_when_the_worktree_comes_back_during_cleanup() {
    run(async {
        let (binary, control) =
            git_once_moved(r#"cp -R "$moved" "$dir"; printf 'new' > "$dir/out.log""#);
        let t = setup(Some(binary), true);
        fs::write(format!("{control}/dir"), &t.dir).unwrap();
        exclude(&t, "*.log\n");
        let result = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert!(Path::new(&format!("{control}/ran")).exists());
        let kept = result["kept"].as_str().unwrap_or_default();
        let aside = kept
            .split_once("; left at ")
            .and_then(|(_, rest)| rest.split_once(": "))
            .map(|(aside, _)| aside)
            .unwrap_or_else(|| panic!("names the folder left aside: {result}"));
        assert_eq!(
            fs::read_to_string(format!("{}/out.log", t.dir)).unwrap(),
            "new"
        );
        assert_eq!(fs::read_to_string(format!("{aside}/two")).unwrap(), "two");
    });
}

#[test]
fn verifies_head_on_the_url_origin_fetches_from() {
    run(async {
        let t = setup(None, true);
        let other = format!("{}/../other.git", t.repo);
        git(&t.repo, &["init", "--quiet", "--bare", &other]);
        git(&t.repo, &["config", "remote.origin.url", &other]);
        git(
            &t.repo,
            &["config", "--add", "remote.origin.url", &t.remote],
        );
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            "worktree kept: HEAD is not verified on origin"
        );
        git(
            &t.repo,
            &["config", "--replace-all", "remote.origin.url", &t.remote],
        );
        git(&t.repo, &["config", "--add", "remote.origin.url", &other]);
        git(&t.repo, &["config", "--add", "remote.origin.url", ""]);
        assert!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"]
                .as_str()
                .is_some_and(|kept| kept.contains("cannot verify origin"))
        );
        git(
            &t.repo,
            &[
                "config",
                "--unset",
                "--fixed-value",
                "remote.origin.url",
                "",
            ],
        );
        assert_eq!(
            t.resolve(json!({"id":"t1"})).await.unwrap()["kept"],
            Value::Null
        );
        assert!(!Path::new(&t.dir).exists());
    });
}

#[test]
fn leaves_an_empty_folder_that_came_back_during_cleanup_to_its_owner() {
    run(async {
        let (binary, control) = git_once_moved(r#"mkdir "$dir""#);
        let t = setup(Some(binary), true);
        fs::write(format!("{control}/dir"), &t.dir).unwrap();
        let result = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert!(Path::new(&format!("{control}/ran")).exists());
        assert!(
            result["kept"]
                .as_str()
                .is_some_and(|kept| kept.contains("; left at ") && kept.contains(".removing")),
            "{result}"
        );
        assert_eq!(entries(&t.dir), Vec::<String>::new());
        fs::remove_dir(&t.dir).unwrap();
        fs::write(
            format!("{control}/git"),
            format!("#!/bin/sh\nexec '{}' \"$@\"\n", common::git_path()),
        )
        .unwrap();
        let again = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert_eq!(again["kept"], Value::Null, "{again}");
    });
}

#[test]
fn tries_again_when_the_head_of_the_moved_worktree_cannot_be_read() {
    run(async {
        let t = setup(
            Some(failing_git("/worktrees/t1 rev-parse --verify HEAD")),
            true,
        );
        let result = t.resolve(json!({"id":"t1"})).await.unwrap();
        assert!(
            result["kept"].as_str().is_some_and(
                |kept| kept.contains("broke") && !kept.contains("changed during cleanup")
            ),
            "{result}"
        );
        assert!(Path::new(&format!("{}/two", t.dir)).exists());
    });
}
