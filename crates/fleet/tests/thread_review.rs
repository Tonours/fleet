mod common;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::gh::fake_gh;
use common::support::run;
use fleet::daemon::socket::CallError;
use fleet::daemon::threads::{ThreadError, ThreadStartResult};
use fleet::peer::caller::Caller;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use support::{Env, as_session, git, owner, params, project_with, repos, setup_with};

struct Rig {
    env: Env,
    repo: support::Repos,
    sha: String,
    project_dir: String,
}

fn view(gh: &common::gh::FakeGh, state: &str, fork: bool, sha: &str) {
    gh.set(&json!({ "routes": [{
        "argv": ["pr", "view"],
        "stdout": json!({
            "headRefName": "fix-7",
            "state": state,
            "isCrossRepository": fork,
            "headRefOid": sha,
            "url": "https://github.com/o/r/pull/7",
        }).to_string(),
    }] }));
}

fn rig(state: &str, fork: bool) -> (Rig, common::gh::FakeGh) {
    rig_with(state, fork, common::git_path())
}

fn rig_with(state: &str, fork: bool, git_binary: &str) -> (Rig, common::gh::FakeGh) {
    let repo = repos();
    git(&repo.seed, &["checkout", "--quiet", "-b", "fix-7"]);
    fs::write(Path::new(&repo.seed).join("seven"), "7").expect("write");
    git(&repo.seed, &["add", "seven"]);
    git(&repo.seed, &["commit", "--quiet", "-m", "seven"]);
    git(&repo.seed, &["push", "--quiet", "origin", "fix-7"]);
    git(
        &repo.seed,
        &["push", "--quiet", "origin", "HEAD:refs/pull/7/head"],
    );
    let sha = git(&repo.seed, &["rev-parse", "HEAD"]);
    let gh = fake_gh();
    view(&gh, state, fork, &sha);
    let project_dir = support::keep_dir();
    let spec = project_with(|spec| {
        spec.dir = project_dir.clone();
        spec.repos = vec![repo.clone.clone()];
    });
    let binary = gh.binary.to_string_lossy().into_owned();
    let env = setup_with(vec![spec], |deps| {
        deps.gh = Some(binary);
        deps.git = git_binary.into();
    });
    (
        Rig {
            env,
            repo,
            sha,
            project_dir,
        },
        gh,
    )
}

fn review(slug: &str) -> Value {
    params(&[
        ("slug", json!(slug)),
        ("discussion", json!(true)),
        ("pr", json!(7)),
    ])
}

async fn begin(
    env: &Env,
    caller: &Caller,
    value: &Value,
) -> Result<ThreadStartResult, ThreadError> {
    env.threads.start(caller, Some(value)).await
}

async fn refused(env: &Env, value: &Value) -> String {
    match begin(env, &owner(), value).await {
        Ok(_) => "started".to_string(),
        Err(ThreadError::Failed(error)) => format!("ThreadFailed: {error}"),
        Err(ThreadError::Call(CallError::Range(error))) => format!("RangeError: {error}"),
        Err(ThreadError::Call(error)) => format!("Error: {}", error.message()),
    }
}

fn discussions(project_dir: &str) -> Vec<String> {
    fs::read_dir(format!("{project_dir}/discussions"))
        .map(|entries| {
            entries
                .map(|entry| entry.expect("entry").path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn git_ok(cwd: &str, args: &[&str]) -> bool {
    Command::new(common::git_path())
        .args(["-C", cwd])
        .args(args)
        .output()
        .expect("run git")
        .status
        .success()
}

// it: checks the PR head out detached in the discussion, push disabled, with no branch and no PR recorded
#[test]
fn checks_the_prs_head_out_detached_in_the_discussion_with_no_branch_no_pr_and_no_push() {
    run(async {
        let (rig, gh) = rig("OPEN", false);
        let started = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("start");
        let record = rig.env.thread(&started.thread);
        let clone = format!("{}/repo", record.dir);
        assert_eq!(git(&clone, &["rev-parse", "HEAD"]), rig.sha);
        assert!(!git_ok(&clone, &["symbolic-ref", "--quiet", "HEAD"]));
        assert_eq!(
            fs::read_to_string(format!("{clone}/seven")).expect("file"),
            "7"
        );
        assert_eq!(
            git(&clone, &["remote", "get-url", "origin"]),
            rig.repo.origin
        );
        assert_eq!(
            git(&clone, &["remote", "get-url", "--push", "origin"]),
            "no-push"
        );
        assert!(!git_ok(&clone, &["push", "origin", "HEAD:refs/heads/nope"]));
        assert_eq!(record.branch, None);
        assert_eq!(record.pr, None);
        assert_eq!(record.repo, None);
        assert_eq!(
            record.task,
            format!(
                "Fix the login.\n\nPR #7 (https://github.com/o/r/pull/7) is checked out, detached at {}, in `{}/repo`: read and run it there; never commit in it, and post on GitHub only if your task says so.",
                rig.sha, record.dir
            )
        );
        let calls = gh.calls();
        let argv = calls.last().expect("a gh call")["argv"].clone();
        assert_eq!(
            [&argv[0], &argv[1], &argv[2]],
            [&json!("pr"), &json!("view"), &json!("7")]
        );
    });
}

// it: refuses a closed PR and a fork, and a bare number in a project with several repos, before any folder
#[test]
fn refuses_a_closed_pr_a_fork_a_bare_number_in_several_repos_and_a_worker() {
    run(async {
        let (rig, gh) = rig("CLOSED", false);
        assert_eq!(
            refused(&rig.env, &review("a")).await,
            "Error: PR #7 is not open"
        );
        view(&gh, "OPEN", true, &rig.sha);
        assert_eq!(
            refused(&rig.env, &review("a")).await,
            "Error: PR #7 comes from a fork"
        );
        assert!(discussions(&rig.project_dir).is_empty());

        let (other, _gh) = rig_with_two_repos();
        assert_eq!(
            refused(&other.env, &review("a")).await,
            "RangeError: --pr 7 needs a PR URL in a project with several repos"
        );
        let url = params(&[
            ("slug", json!("a")),
            ("discussion", json!(true)),
            ("pr", json!(7)),
            ("prRepo", json!("o/c")),
        ]);
        assert_eq!(
            refused(&other.env, &url).await,
            "RangeError: no repo of project p1 has origin o/c"
        );
        assert!(discussions(&other.project_dir).is_empty());

        let norepo = setup_with(vec![project_with(|_| {})], |deps| {
            deps.gh = Some("gh".into());
        });
        assert_eq!(
            refused(&norepo, &review("a")).await,
            "RangeError: --pr needs a repo"
        );

        let (rig, _gh) = self::rig("OPEN", false);
        begin(&rig.env, &owner(), &params(&[("slug", json!("coord"))]))
            .await
            .expect("coordinator");
        let worker = begin(&rig.env, &as_session("s1"), &review("w")).await;
        assert!(matches!(
            worker,
            Err(ThreadError::Call(CallError::Refused(ref text)))
                if text == "thread start refused: a thread starts no discussion"
        ));
    });
}

fn rig_with_two_repos() -> (Rig, common::gh::FakeGh) {
    let (a, b) = (repos(), repos());
    git(
        &a.clone,
        &["remote", "set-url", "origin", "https://github.com/o/a"],
    );
    git(
        &b.clone,
        &["remote", "set-url", "origin", "https://github.com/o/b"],
    );
    let gh = fake_gh();
    let project_dir = support::keep_dir();
    let spec = project_with(|spec| {
        spec.dir = project_dir.clone();
        spec.repos = vec![a.clone.clone(), b.clone.clone()];
    });
    let binary = gh.binary.to_string_lossy().into_owned();
    let env = setup_with(vec![spec], |deps| deps.gh = Some(binary));
    (
        Rig {
            env,
            repo: a,
            sha: String::new(),
            project_dir,
        },
        gh,
    )
}

// it: leaves a live thread on the PR's branch untouched and does not wait for it
#[test]
fn leaves_a_live_thread_on_the_prs_branch_untouched() {
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let on_pr = params(&[("slug", json!("pr-7")), ("pr", json!(7))]);
        let thread = begin(&rig.env, &owner(), &on_pr).await.expect("pr thread");
        let held = rig.env.thread(&thread.thread);
        assert_eq!(held.branch.as_deref(), Some("fix-7"));
        let review = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("review");
        let clone = format!("{}/repo", rig.env.thread(&review.thread).dir);
        assert_eq!(git(&clone, &["rev-parse", "HEAD"]), rig.sha);
        assert_eq!(
            git(&held.dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "fix-7"
        );
        assert_eq!(
            rig.env.thread(&thread.thread).branch.as_deref(),
            Some("fix-7")
        );
    });
}

// it: fails the discussion with the git error and leaves no repo folder when the fetch fails
#[test]
fn fails_the_discussion_and_leaves_no_repo_folder_when_the_fetch_fails() {
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        git(&rig.repo.origin, &["update-ref", "-d", "refs/pull/7/head"]);
        let text = refused(&rig.env, &review("look")).await;
        assert!(text.contains(" failed: cannot check out PR #7: "), "{text}");
        let found = discussions(&rig.project_dir);
        assert_eq!(found.len(), 1);
        assert!(!Path::new(&format!("{}/repo", found[0])).exists());
    });
}

#[cfg(target_os = "linux")]
#[test]
fn a_failed_start_keeps_a_folder_something_is_mounted_in() {
    const TEST: &str = "a_failed_start_keeps_a_folder_something_is_mounted_in";
    const MOUNT: &str = "mount -t tmpfs none \"$at\" && : > \"$at/kept\"";
    if !common::support::in_mount_namespace(module_path!(), TEST, &[]) {
        return;
    }
    let script = |path: &Path, body: &str| {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).expect("script");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("mode");
    };
    run(async {
        let tools = support::keep_dir();
        let wrapper = Path::new(&tools).join("git");
        script(
            &wrapper,
            &format!(
                "case \"$*\" in *' pull/7/head') at=\"$2/data\"; mkdir \"$at\" && {MOUNT};; esac\nexec {git} \"$@\"",
                git = common::git_path()
            ),
        );
        let (rig, _gh) = rig_with("OPEN", false, &wrapper.to_string_lossy());
        git(&rig.repo.origin, &["update-ref", "-d", "refs/pull/7/head"]);
        let text = refused(&rig.env, &review("look")).await;
        let clone = format!("{}/repo", discussions(&rig.project_dir)[0]);
        let kept = format!("PR #7 ({clone} is kept: something is mounted in it): ");
        assert!(text.contains(&kept), "{text}");

        let hidden = Path::new(&rig.repo.clone).join(".git");
        fs::write(hidden.join("info/exclude"), "data\n").expect("exclude");
        script(
            &hidden.join("hooks/post-checkout"),
            &format!("at=\"$PWD/data\"; mkdir \"$at\" && {MOUNT}\nexit 1"),
        );
        refused(&rig.env, &params(&[("slug", json!("work"))])).await;
        let worktrees = git(&rig.repo.clone, &["worktree", "list", "--porcelain"]);
        let worktree = worktrees
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .nth(1)
            .expect("the worktree stays listed");
        let log = rig.env.log.borrow().join("\n");
        let line = format!("the worktree of a failed start: something is mounted in {worktree}");
        assert!(log.contains(&line), "{log}");

        for folder in [clone.as_str(), worktree] {
            let data = Path::new(folder).join("data");
            assert!(data.join("kept").is_file(), "{folder}");
            let unmounted = Command::new("umount").arg(data).status().expect("umount");
            assert!(unmounted.success());
        }
    });
}

// it: fails the discussion when the PR moved between its read and the fetch
#[test]
fn fails_the_discussion_when_the_pr_moved_between_its_read_and_the_fetch() {
    run(async {
        let (rig, gh) = rig("OPEN", false);
        let read = git(&rig.repo.seed, &["rev-parse", "HEAD~1"]);
        view(&gh, "OPEN", false, &read);
        let text = refused(&rig.env, &review("look")).await;
        assert!(
            text.contains(&format!(
                "cannot check out PR #7: the PR moved to {} after it was read",
                rig.sha
            )),
            "{text}"
        );
        let found = discussions(&rig.project_dir);
        assert!(!Path::new(&format!("{}/repo", found[0])).exists());
    });
}

// it: removes the review checkout when the discussion resolves, keeps the rest of its folder and an agent's own repo folder
#[test]
fn removes_the_review_checkout_on_resolve_and_keeps_the_rest() {
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let started = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("start");
        let dir = rig.env.thread(&started.thread).dir;
        fs::write(format!("{dir}/notes.md"), "n").expect("notes");
        let own = begin(
            &rig.env,
            &owner(),
            &params(&[("slug", json!("own")), ("discussion", json!(true))]),
        )
        .await
        .expect("own");
        let own_dir = rig.env.thread(&own.thread).dir;
        let own_repo = format!("{own_dir}/repo");
        fs::create_dir(&own_repo).expect("own repo");
        git(&own_repo, &["init", "-q"]);
        git(&own_repo, &["remote", "add", "origin", &rig.repo.origin]);
        git(
            &own_repo,
            &["remote", "set-url", "--push", "origin", "no-push"],
        );
        git(&own_repo, &["config", "fleet.review", &started.thread]);
        for id in [&started.thread, &own.thread] {
            rig.env
                .threads
                .resolve(Some(&json!({ "id": id, "noReport": true })))
                .await
                .expect("resolve");
        }
        assert!(!Path::new(&format!("{dir}/repo")).exists());
        assert!(Path::new(&format!("{dir}/notes.md")).exists());
        assert!(Path::new(&format!("{own_dir}/repo")).exists());
    });
}

// it: refuses a discussion on a PR URL whose origin two repos share, without suggesting --repo
#[test]
fn refuses_a_discussion_on_an_origin_shared_by_two_repos_without_suggesting_repo() {
    run(async {
        let (a, b) = (repos(), repos());
        for repo in [&a, &b] {
            git(
                &repo.clone,
                &["remote", "set-url", "origin", "https://github.com/o/a"],
            );
        }
        let gh = fake_gh();
        let project_dir = support::keep_dir();
        let spec = project_with(|spec| {
            spec.dir = project_dir.clone();
            spec.repos = vec![a.clone.clone(), b.clone.clone()];
        });
        let binary = gh.binary.to_string_lossy().into_owned();
        let env = setup_with(vec![spec], |deps| deps.gh = Some(binary));
        let calls = [a.clone.clone(), b.clone.clone()];
        let url = params(&[
            ("slug", json!("a")),
            ("discussion", json!(true)),
            ("pr", json!(7)),
            ("prRepo", json!("o/a")),
        ]);
        assert_eq!(
            refused(&env, &url).await,
            format!(
                "RangeError: repos {}, {} of project p1 share origin o/a: a discussion cannot choose between them",
                calls[0], calls[1]
            )
        );
        assert!(discussions(&project_dir).is_empty());
    });
}

struct Writable(String);

impl Drop for Writable {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

// it: records a review checkout it cannot remove as kept and clears it on a retry once the folder is writable
#[test]
fn keeps_a_review_checkout_it_cannot_remove_and_clears_it_on_retry() {
    let uid = Command::new("id").arg("-u").output().expect("id");
    if String::from_utf8_lossy(&uid.stdout).trim() == "0" {
        return;
    }
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let started = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("start");
        let dir = rig.env.thread(&started.thread).dir;
        let resolve = json!({ "id": started.thread, "noReport": true });
        {
            let _writable = Writable(dir.clone());
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).expect("chmod");
            rig.env
                .threads
                .resolve(Some(&resolve))
                .await
                .expect("resolve");
            let kept = rig.env.thread(&started.thread).kept.expect("kept");
            assert!(kept.starts_with("review checkout kept: "), "{kept}");
            assert!(fleet::daemon::threads::transient_kept(&kept));
            assert!(git_ok(
                &format!("{dir}/repo"),
                &["config", "--get", "fleet.review"]
            ));
            assert!(Path::new(&format!("{dir}/repo/.git")).exists());
        }
        rig.env
            .threads
            .resolve(Some(&resolve))
            .await
            .expect("retry");
        assert_eq!(rig.env.thread(&started.thread).kept, None);
        assert!(!Path::new(&format!("{dir}/repo")).exists());
    });
}

#[test]
fn keeps_a_review_checkout_whose_marker_cannot_be_read() {
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let started = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("start");
        let dir = rig.env.thread(&started.thread).dir;
        fs::write(format!("{dir}/repo/.git/config"), "[[[").expect("break config");
        rig.env
            .threads
            .resolve(Some(&json!({ "id": started.thread, "noReport": true })))
            .await
            .expect("resolve");
        let kept = rig.env.thread(&started.thread).kept.expect("kept");
        assert!(kept.starts_with("review checkout kept: "), "{kept}");
        assert!(Path::new(&format!("{dir}/repo")).exists());
    });
}

#[test]
fn leaves_a_plain_folder_named_repo_in_a_discussion_alone() {
    let uid = Command::new("id").arg("-u").output().expect("id");
    if String::from_utf8_lossy(&uid.stdout).trim() == "0" {
        return;
    }
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let started = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("start");
        let dir = rig.env.thread(&started.thread).dir;
        fs::remove_dir_all(format!("{dir}/repo/.git")).expect("drop .git");
        let _writable = Writable(format!("{dir}/repo"));
        fs::set_permissions(format!("{dir}/repo"), fs::Permissions::from_mode(0o000))
            .expect("chmod");
        rig.env
            .threads
            .resolve(Some(&json!({ "id": started.thread, "noReport": true })))
            .await
            .expect("resolve");
        let kept = rig.env.thread(&started.thread).kept;
        assert!(
            !kept
                .as_deref()
                .is_some_and(|kept| kept.starts_with("review checkout kept: ")),
            "{kept:?}"
        );
        assert!(Path::new(&format!("{dir}/repo")).exists());
    });
}

// it: lets a review discussion run its checkout, and keeps the plain discussion text unchanged
#[test]
fn lets_a_review_discussion_run_its_checkout_in_its_handoff() {
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let started = begin(&rig.env, &owner(), &review("look"))
            .await
            .expect("start");
        let thread = rig.env.thread(&started.thread);
        let handoff = fleet::daemon::threads::thread_handoff(
            &fleet::daemon::threads::Placed::from(&thread),
            "i",
            &json!({}),
            &json!({}),
            "",
        );
        assert!(
            handoff.contains("You may run the checkout in `repo/`"),
            "{handoff}"
        );
        assert!(!handoff.contains("write files only in this folder and in your report."));
        assert!(handoff.contains(" (a folder; the PR's checkout is in `repo/`)."));
        assert!(!handoff.contains("no repository"));
    });
}

// it: gives a plain discussion the plain handoff even when its task quotes the review phrase
#[test]
fn keeps_the_plain_handoff_for_a_plain_discussion_quoting_the_review_phrase() {
    run(async {
        let (rig, _gh) = rig("OPEN", false);
        let started = begin(
            &rig.env,
            &owner(),
            &params(&[
                ("slug", json!("plain")),
                ("discussion", json!(true)),
                (
                    "task",
                    json!("PR #7 (x) is checked out, detached at abc, in `repo`"),
                ),
            ]),
        )
        .await
        .expect("start");
        let thread = rig.env.thread(&started.thread);
        assert!(thread.task.contains("is checked out, detached at"));
        let handoff = fleet::daemon::threads::thread_handoff(
            &fleet::daemon::threads::Placed::from(&thread),
            "i",
            &json!({}),
            &json!({}),
            "",
        );
        assert!(
            handoff.contains("write files only in this folder and in your report."),
            "{handoff}"
        );
        assert!(!handoff.contains("You may run the checkout in `repo/`"));
        assert!(handoff.contains(" (a folder, no repository)."));
    });
}
