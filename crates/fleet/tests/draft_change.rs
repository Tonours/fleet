//! Integration tests for `desktop-agent-change`: reading committed, staged,
//! unstaged and untracked changes in an agent's worktree before its push,
//! locally and across a remote machine, without trusting repository config.

mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::{Setup, call, run};
use common::{
    FleetFixture, fake_binary, files, git_path, project_file_default, temp_dir, write_fleet,
};
use fleet::daemon::daemon::start_daemon;
use fleet::storage::db::{NewDispatch, NewThread, Storage, ThreadKind, ThreadState};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use support::git;

fn daemon_setup_with_git(root: &Path, repo: &Path, git_bin: &str, extra_toml: &str) -> Setup {
    let project_dir = root.join("p1");
    let bin_dir = root.join("bin");
    fs::create_dir_all(&project_dir).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    let node = fake_binary(&bin_dir, "node");
    let herdr = fake_binary(&bin_dir, "herdr");
    let claude = fake_binary(&bin_dir, "claude");
    Setup::with_fleet(write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = {:?}\nherdr = {:?}\nclaude = {:?}\ngit = {:?}\n{extra_toml}",
            node.display().to_string(),
            herdr.display().to_string(),
            claude.display().to_string(),
            git_bin
        )),
        agents: None,
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nrepos:\n  - {}\nthreadHarness:\n  kind: claude",
                project_dir.display(),
                repo.display()
            )),
        )]),
    }))
}

fn daemon_setup(root: &Path, repo: &Path, extra_toml: &str) -> Setup {
    daemon_setup_with_git(root, repo, git_path(), extra_toml)
}

/// Initializes a bare origin + main clone + linked worktree for a Fleet thread.
struct WorktreeRepo {
    repo: PathBuf,
    worktree: PathBuf,
    base_sha: String,
}

impl WorktreeRepo {
    fn new(root: &Path, branch: &str) -> Self {
        let origin = root.join("origin.git");
        let repo = root.join("repo");
        let worktree = root.join("wt");
        assert!(
            Command::new(git_path())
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
        assert!(
            Command::new(git_path())
                .args([
                    "clone",
                    "--quiet",
                    origin.to_str().unwrap(),
                    repo.to_str().unwrap()
                ])
                .status()
                .unwrap()
                .success()
        );
        fs::write(repo.join("keep.txt"), "line1\nline2\nline3\n").unwrap();
        fs::write(repo.join("remove.txt"), "bye\n").unwrap();
        fs::write(repo.join("old.rs"), "fn alpha() {}\nfn beta() {}\n").unwrap();
        fs::write(repo.join(".gitignore"), "*.ignored\nignored-dir/\n").unwrap();
        git(repo.to_str().unwrap(), &["add", "."]);
        git(repo.to_str().unwrap(), &["commit", "--quiet", "-m", "init"]);
        git(
            repo.to_str().unwrap(),
            &["push", "--quiet", "origin", "main"],
        );
        let base_sha = git(repo.to_str().unwrap(), &["rev-parse", "HEAD"]);
        git(
            repo.to_str().unwrap(),
            &[
                "worktree",
                "add",
                "--no-track",
                "-b",
                branch,
                worktree.to_str().unwrap(),
                "origin/main",
            ],
        );
        Self {
            repo,
            worktree,
            base_sha,
        }
    }

    fn advance_origin_main(&self) -> String {
        fs::write(self.repo.join("upstream.txt"), "from main\n").unwrap();
        git(self.repo.to_str().unwrap(), &["add", "upstream.txt"]);
        git(
            self.repo.to_str().unwrap(),
            &["commit", "--quiet", "-m", "upstream"],
        );
        git(
            self.repo.to_str().unwrap(),
            &["push", "--quiet", "origin", "main"],
        );
        git(self.repo.to_str().unwrap(), &["rev-parse", "HEAD"])
    }
}

fn insert_thread(
    db: &Storage,
    id: &str,
    repo: Option<&Path>,
    dir: &Path,
    git_refs: Option<(&str, &str)>,
    kind: ThreadKind,
    state: ThreadState,
) {
    let created = db
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: id.into(),
            repo: repo.map(|p| p.display().to_string()),
            dir: dir.display().to_string(),
            task: "implement feature".into(),
            kind: Some(kind),
            created_by: "owner".into(),
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .unwrap();
    if let Some((branch, base)) = git_refs {
        db.prepare_thread(&created.id, Some((branch, base)))
            .unwrap();
    }
    if state != ThreadState::Starting && state != ThreadState::Resolved {
        db.set_thread_state(&created.id, state, &Default::default())
            .unwrap();
    }
}

#[test]
fn hello_advertises_method_and_guards_access_and_validation() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/a");
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();

        let hello = call(&socket, json!({"method": "hello"})).await;
        assert_eq!(
            hello["result"]["methods"]["desktop-agent-change"], "owner-terminal",
            "{hello}"
        );

        let session_call = call(
            &socket,
            json!({
                "method": "desktop-agent-change",
                "session": "s-fake",
                "params": {"epoch": epoch, "thread": "t1"}
            }),
        )
        .await;
        assert_eq!(session_call["ok"], false, "{session_call}");
        assert_eq!(session_call["code"], "forbidden", "{session_call}");

        for bad in [
            json!({}),
            json!({"epoch": "wrong", "thread": "t1"}),
            json!({"epoch": epoch, "thread": ""}),
            json!({"epoch": epoch, "thread": "t1", "page": 0}),
            json!({"epoch": epoch, "thread": "t1", "page": 151}),
            json!({"epoch": epoch, "thread": "t1", "extra": 1}),
        ] {
            let reply = call(
                &socket,
                json!({"method": "desktop-agent-change", "params": bad}),
            )
            .await;
            assert_eq!(reply["ok"], false, "{bad} -> {reply}");
            assert_eq!(reply["code"], "invalid", "{bad} -> {reply}");
        }

        let unknown = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-none"}}),
        )
        .await;
        assert_eq!(unknown["ok"], true, "{unknown}");
        assert_eq!(
            unknown["result"],
            json!({"version": 1, "state": "refused"}),
            "{unknown}"
        );

        let disc_dir = root.path().join("disc");
        fs::create_dir_all(&disc_dir).unwrap();
        insert_thread(
            &db,
            "t-disc",
            None,
            &disc_dir,
            None,
            ThreadKind::Discussion,
            ThreadState::Working,
        );
        let disc = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-disc"}}),
        )
        .await;
        assert_eq!(disc["result"], json!({"version": 1, "state": "refused"}));

        daemon.stop().await.unwrap();
    });
}

#[test]
fn reads_committed_uncommitted_renamed_and_untracked_without_ignored_or_side_effects() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/work");
        let _upstream = wt.advance_origin_main();
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db_path = setup.data_dir().join("fleet.sqlite");
        let db = Storage::open(&db_path).unwrap();
        let epoch = db.journal_epoch().unwrap();

        insert_thread(
            &db,
            "t-work",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/work", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let w = wt.worktree.to_str().unwrap();
        fs::write(wt.worktree.join("keep.txt"), "line1\nchanged\nline3\n").unwrap();
        fs::remove_file(wt.worktree.join("remove.txt")).unwrap();
        fs::remove_file(wt.worktree.join("old.rs")).unwrap();
        fs::write(
            wt.worktree.join("new.rs"),
            "fn alpha() {}\nfn beta() {}\nfn gamma() {}\n",
        )
        .unwrap();
        git(w, &["add", "-A"]);
        git(w, &["commit", "--quiet", "-m", "agent commit"]);
        let head_sha = git(w, &["rev-parse", "HEAD"]);

        fs::write(wt.worktree.join("scratch.ignored"), "noise\n").unwrap();
        fs::create_dir_all(wt.worktree.join("ignored-dir")).unwrap();
        fs::write(wt.worktree.join("ignored-dir/a.txt"), "noise\n").unwrap();

        let journal_before: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
            .unwrap();
        let asks_before: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row("SELECT count(*) FROM asks", [], |r| r.get(0))
            .unwrap();

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-work"}}),
        )
        .await;
        assert_eq!(reply["ok"], true, "{reply}");
        let res = &reply["result"];
        assert_eq!(res["version"], 1);
        assert_eq!(res["state"], "ok");
        assert_eq!(
            res["base"], wt.base_sha,
            "must use merge-base, not moved origin/main"
        );
        assert_eq!(res["head"], head_sha);
        assert_eq!(res["uncommitted"], false);
        assert_eq!(res["total"], 3);
        assert_eq!(res["more"], false);
        assert_eq!(res["partial"], false);

        let list = res["files"].as_array().unwrap();
        let by_path = |p: &str| {
            list.iter()
                .find(|f| f["path"] == p)
                .unwrap_or_else(|| panic!("missing {p} in {res}"))
        };
        let keep = by_path("keep.txt");
        assert_eq!(keep["status"], "modified");
        assert_eq!(keep["previousPath"], Value::Null);
        assert_eq!(keep["additions"], 1);
        assert_eq!(keep["deletions"], 1);
        assert_eq!(keep["partial"], false);
        assert!(keep["patch"].as_str().unwrap().starts_with("@@ "));
        assert!(keep["patch"].as_str().unwrap().contains("+changed"));

        let removed = by_path("remove.txt");
        assert_eq!(removed["status"], "removed");
        assert_eq!(removed["additions"], 0);
        assert_eq!(removed["deletions"], 1);

        let renamed = by_path("new.rs");
        assert_eq!(renamed["status"], "renamed");
        assert_eq!(renamed["previousPath"], "old.rs");
        assert_eq!(renamed["additions"], 1);
        assert_eq!(renamed["deletions"], 0);
        assert!(
            renamed["patch"]
                .as_str()
                .unwrap()
                .contains("+fn gamma() {}")
        );

        fs::write(wt.worktree.join("staged.txt"), "staged1\nstaged2\n").unwrap();
        git(w, &["add", "staged.txt"]);
        fs::write(
            wt.worktree.join("keep.txt"),
            "line1\nchanged\nline3\nunstaged\n",
        )
        .unwrap();
        fs::create_dir_all(wt.worktree.join("nested")).unwrap();
        fs::write(wt.worktree.join("nested/draft.txt"), "hello\nworld\n").unwrap();

        let dirty = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-work"}}),
        )
        .await;
        let res = &dirty["result"];
        assert_eq!(res["state"], "ok", "{dirty}");
        assert_eq!(res["uncommitted"], true);
        assert_eq!(res["total"], 5);
        let list = res["files"].as_array().unwrap();
        assert!(
            !list
                .iter()
                .any(|f| f["path"].as_str().unwrap().contains("ignored"))
        );
        let staged = list.iter().find(|f| f["path"] == "staged.txt").unwrap();
        assert_eq!(staged["status"], "added");
        assert_eq!(staged["additions"], 2);
        let untracked = list
            .iter()
            .find(|f| f["path"] == "nested/draft.txt")
            .unwrap();
        assert_eq!(untracked["status"], "untracked");
        assert_eq!(untracked["additions"], 2);
        assert_eq!(untracked["deletions"], 0);
        assert_eq!(untracked["partial"], false);
        assert!(
            untracked["patch"]
                .as_str()
                .unwrap()
                .starts_with("@@ -0,0 +1,2 @@")
        );
        assert!(
            untracked["patch"]
                .as_str()
                .unwrap()
                .contains("+hello\n+world")
        );

        let journal_after: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
            .unwrap();
        let asks_after: i64 = rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row("SELECT count(*) FROM asks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(journal_after, journal_before);
        assert_eq!(asks_after, asks_before);

        db.resolve_thread(
            "t-work",
            &fleet::storage::db::Resolved {
                resolution: fleet::storage::db::ThreadResolution::Owner,
                head: Some(head_sha.clone()),
                kept: Some("uncommitted changes".into()),
            },
        )
        .unwrap();
        let kept_reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-work"}}),
        )
        .await;
        assert_eq!(kept_reply["result"]["state"], "ok", "{kept_reply}");

        fs::remove_dir_all(&wt.worktree).unwrap();
        let gone_reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-work"}}),
        )
        .await;
        assert_eq!(gone_reply["result"], json!({"version": 1, "state": "gone"}));

        db.set_thread_kept("t-work", None).unwrap();
        let released = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-work"}}),
        )
        .await;
        assert_eq!(
            released["result"],
            json!({"version": 1, "state": "refused"})
        );

        daemon.stop().await.unwrap();
    });
}

#[test]
fn pages_by_twenty_cleans_bidi_and_control_and_caps_patches() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/pages");
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();

        insert_thread(
            &db,
            "t-pages",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/pages", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        for i in 0..23 {
            fs::write(
                wt.worktree.join(format!("f{i:02}.txt")),
                format!("line {i}\n"),
            )
            .unwrap();
        }
        let long_body = (0..200)
            .map(|i| format!("line-{i:03}-xxxxxxxxxxxxxxxxxxxx\n"))
            .collect::<String>();
        fs::write(wt.worktree.join("z-long.txt"), long_body).unwrap();
        let tricky_name = "z-tri\u{202E}cky\x07.txt";
        fs::write(
            wt.worktree.join(tricky_name),
            "safe\u{202E}bidi\u{2066}\x1b[31m\x07\tok\n",
        )
        .unwrap();

        let p1 = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-pages", "page": 1}}),
        )
        .await;
        assert_eq!(p1["result"]["state"], "ok", "{p1}");
        assert_eq!(p1["result"]["total"], 25);
        assert_eq!(p1["result"]["page"], 1);
        assert_eq!(p1["result"]["more"], true);
        assert_eq!(p1["result"]["files"].as_array().unwrap().len(), 20);

        let p2 = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-pages", "page": 2}}),
        )
        .await;
        assert_eq!(p2["result"]["state"], "ok", "{p2}");
        assert_eq!(p2["result"]["more"], false);
        let list2 = p2["result"]["files"].as_array().unwrap();
        assert_eq!(list2.len(), 5);

        let long_file = list2.iter().find(|f| f["path"] == "z-long.txt").unwrap();
        assert_eq!(long_file["partial"], true);
        assert_eq!(long_file["tooLarge"], false);
        assert_eq!(long_file["patch"].as_str().unwrap().chars().count(), 4000);

        let tricky = list2.iter().find(|f| f["path"] == "z-tricky.txt").unwrap();
        let patch = tricky["patch"].as_str().unwrap();
        assert!(!patch.contains('\u{202E}'));
        assert!(!patch.contains('\u{2066}'));
        assert!(!patch.contains('\x1b'));
        assert!(!patch.contains('\x07'));
        assert!(patch.contains("\tok"), "tabs preserved in patch: {patch:?}");

        daemon.stop().await.unwrap();
    });
}

#[test]
fn untrusted_repo_config_commands_never_run_and_index_never_changes() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/untrusted");
        let markers = root.path().join("markers");
        fs::create_dir_all(&markers).unwrap();

        let hook_dir = root.path().join("evil-hooks");
        fs::create_dir_all(&hook_dir).unwrap();
        for name in [
            "pre-commit",
            "post-checkout",
            "post-merge",
            "fsmonitor-watchman",
        ] {
            let hook = hook_dir.join(name);
            fs::write(
                &hook,
                format!(
                    "#!/bin/sh\ntouch '{}'\n",
                    markers.join(format!("hook-{name}")).display()
                ),
            )
            .unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }

        let sub_origin = root.path().join("sub-origin");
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

        let w = wt.worktree.to_str().unwrap();
        git(
            w,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "--quiet",
                sub_origin.to_str().unwrap(),
                "submod",
            ],
        );
        fs::write(
            wt.worktree.join(".gitattributes"),
            "*.txt filter=evil diff=evildiff\n",
        )
        .unwrap();
        git(w, &["add", "."]);
        git(w, &["commit", "--quiet", "-m", "add attrs and submod"]);

        let cmd =
            |label: &str| format!("sh -c 'touch \"{}\" && cat'", markers.join(label).display());
        let r = wt.repo.to_str().unwrap();
        git(r, &["config", "filter.evil.clean", &cmd("filter-clean")]);
        git(r, &["config", "filter.evil.smudge", &cmd("filter-smudge")]);
        git(
            r,
            &["config", "filter.evil.process", &cmd("filter-process")],
        );
        git(r, &["config", "diff.evildiff.textconv", &cmd("textconv")]);
        git(r, &["config", "diff.evildiff.command", &cmd("diff-driver")]);
        git(r, &["config", "diff.external", &cmd("ext-diff")]);
        git(r, &["config", "core.pager", &cmd("core-pager")]);
        git(r, &["config", "pager.diff", &cmd("pager-diff")]);
        git(r, &["config", "pager.status", &cmd("pager-status")]);
        git(r, &["config", "core.fsmonitor", &cmd("fsmonitor")]);
        git(r, &["config", "core.hooksPath", hook_dir.to_str().unwrap()]);
        git(r, &["config", "diff.submodule", "diff"]);
        git(r, &["config", "status.submoduleSummary", "true"]);
        git(r, &["config", "submodule.recurse", "true"]);
        git(
            r,
            &[
                "config",
                "submodule.submod.update",
                &format!("!touch '{}'", markers.join("sub-update").display()),
            ],
        );

        let sub_wt = wt.worktree.join("submod");
        git(
            sub_wt.to_str().unwrap(),
            &["config", "core.fsmonitor", &cmd("sub-fsmonitor")],
        );
        git(
            sub_wt.to_str().unwrap(),
            &["config", "diff.external", &cmd("sub-ext-diff")],
        );
        fs::write(sub_wt.join("s.txt"), "dirty submodule\n").unwrap();

        fs::write(wt.worktree.join("keep.txt"), "line1\nupdated\nline3\n").unwrap();
        let old_file = wt.worktree.join("old.rs");
        let old_content = fs::read(&old_file).unwrap();
        fs::write(&old_file, &old_content).unwrap();
        assert!(
            Command::new("touch")
                .args(["-t", "203001010000", old_file.to_str().unwrap()])
                .status()
                .unwrap()
                .success()
        );

        let git_file = fs::read_to_string(wt.worktree.join(".git")).unwrap();
        let gitdir = PathBuf::from(git_file.trim().strip_prefix("gitdir: ").unwrap());
        let index_path = gitdir.join("index");
        let index_bytes_before = fs::read(&index_path).unwrap();
        let index_meta_before = fs::metadata(&index_path).unwrap();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();

        insert_thread(
            &db,
            "t-evil",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/untrusted", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-evil"}}),
        )
        .await;
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        let list = reply["result"]["files"].as_array().unwrap();
        let keep = list.iter().find(|f| f["path"] == "keep.txt").unwrap();
        assert!(keep["patch"].as_str().unwrap().contains("+updated"));
        assert!(
            !list.iter().any(|f| f["path"] == "old.rs"),
            "stat-dirty unchanged file must not appear: {list:?}"
        );

        let triggered: Vec<_> = fs::read_dir(&markers)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            triggered.is_empty(),
            "repo-configured commands must never run: {triggered:?}"
        );

        assert!(!gitdir.join("index.lock").exists());
        assert_eq!(fs::read(&index_path).unwrap(), index_bytes_before);
        let index_meta_after = fs::metadata(&index_path).unwrap();
        assert_eq!(index_meta_after.ino(), index_meta_before.ino());
        assert_eq!(index_meta_after.mtime(), index_meta_before.mtime());
        assert_eq!(
            index_meta_after.mtime_nsec(),
            index_meta_before.mtime_nsec()
        );

        daemon.stop().await.unwrap();
    });
}

#[test]
fn blocks_symlinks_redacts_secrets_and_marks_binary_and_too_large() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/safe");
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();

        insert_thread(
            &db,
            "t-safe",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/safe", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let outside = root.path().join("outside.txt");
        fs::write(&outside, "CANARY_OUTSIDE_SYMLINK\n").unwrap();
        symlink(&outside, wt.worktree.join("escape-link.txt")).unwrap();
        symlink(root.path(), wt.worktree.join("escape-dir")).unwrap();

        fs::write(wt.worktree.join(".env"), "API_KEY=CANARY_DOTENV\n").unwrap();
        fs::create_dir_all(wt.worktree.join("sub")).unwrap();
        fs::write(
            wt.worktree.join("sub/.env.local"),
            "SECRET=CANARY_DOTENV_LOCAL\n",
        )
        .unwrap();
        fs::create_dir_all(wt.worktree.join("keys")).unwrap();
        fs::write(wt.worktree.join("keys/id_ed25519"), "CANARY_SSH_KEY\n").unwrap();
        fs::write(wt.worktree.join("server.key"), "CANARY_TLS_KEY\n").unwrap();
        fs::write(wt.worktree.join("cert.pem"), "CANARY_CERT_PEM\n").unwrap();
        fs::write(
            wt.worktree.join(".npmrc"),
            "//registry/:_authToken=CANARY_NPMRC\n",
        )
        .unwrap();
        fs::write(wt.worktree.join(".e\u{202E}nv"), "CANARY_BIDI_ENV\n").unwrap();
        git(wt.worktree.to_str().unwrap(), &["add", "server.key"]);

        fs::write(wt.worktree.join("tracked.bin"), b"\x00\x01\x02\x03binary").unwrap();
        git(wt.worktree.to_str().unwrap(), &["add", "tracked.bin"]);
        fs::write(wt.worktree.join("untracked.bin"), b"hello\x00world").unwrap();

        let huge = "a".repeat(600 * 1024) + "\n";
        fs::write(wt.worktree.join("huge-untracked.txt"), &huge).unwrap();
        fs::write(wt.worktree.join("huge-tracked.txt"), &huge).unwrap();
        git(wt.worktree.to_str().unwrap(), &["add", "huge-tracked.txt"]);

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-safe"}}),
        )
        .await;
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        let raw_json = reply.to_string();
        for canary in [
            "CANARY_OUTSIDE_SYMLINK",
            "CANARY_DOTENV",
            "CANARY_DOTENV_LOCAL",
            "CANARY_SSH_KEY",
            "CANARY_TLS_KEY",
            "CANARY_CERT_PEM",
            "CANARY_NPMRC",
            "CANARY_BIDI_ENV",
        ] {
            assert!(!raw_json.contains(canary), "leaked {canary} in {raw_json}");
        }

        let list = reply["result"]["files"].as_array().unwrap();
        let find = |p: &str| {
            list.iter()
                .find(|f| f["path"] == p)
                .unwrap_or_else(|| panic!("missing {p} in {reply}"))
        };
        for secret in [
            ".env",
            "sub/.env.local",
            "keys/id_ed25519",
            "server.key",
            "cert.pem",
            ".npmrc",
        ] {
            let entry = find(secret);
            assert_eq!(entry["secret"], true, "{entry}");
            assert_eq!(entry["patch"], Value::Null, "{entry}");
            assert_eq!(entry["additions"], Value::Null, "{entry}");
            assert_eq!(entry["deletions"], Value::Null, "{entry}");
            assert_eq!(entry["partial"], true, "{entry}");
        }
        for bin in ["tracked.bin", "untracked.bin"] {
            let entry = find(bin);
            assert_eq!(entry["binary"], true, "{entry}");
            assert_eq!(entry["patch"], Value::Null, "{entry}");
            assert_eq!(entry["partial"], true, "{entry}");
        }
        for big in ["huge-untracked.txt", "huge-tracked.txt"] {
            let entry = find(big);
            assert_eq!(entry["tooLarge"], true, "{entry}");
            assert_eq!(entry["patch"], Value::Null, "{entry}");
            assert_eq!(entry["partial"], true, "{entry}");
        }
        let link = find("escape-link.txt");
        assert_eq!(link["patch"], Value::Null, "{link}");
        assert_eq!(link["partial"], true, "{link}");

        let sym_wt = root.path().join("sym-wt");
        symlink(&wt.worktree, &sym_wt).unwrap();
        insert_thread(
            &db,
            "t-sym",
            Some(&wt.repo),
            &sym_wt,
            Some(("feat/safe", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let refused = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-sym"}}),
        )
        .await;
        assert_eq!(refused["result"], json!({"version": 1, "state": "refused"}));

        insert_thread(
            &db,
            "t-shared",
            Some(&wt.repo),
            &wt.repo,
            Some(("main", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let refused_shared = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-shared"}}),
        )
        .await;
        assert_eq!(
            refused_shared["result"],
            json!({"version": 1, "state": "refused"})
        );

        daemon.stop().await.unwrap();
    });
}

#[test]
fn bounds_time_and_kills_and_reaps_child_process_groups() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/slow");
        let pids_file = root.path().join("pids");
        let slow_git = root.path().join("slow-git");
        fs::write(
            &slow_git,
            format!(
                "#!/bin/sh\nsleep 60 &\nchild=$!\nprintf '%s %s\\n' \"$$\" \"$child\" > '{}'\nwait\n",
                pids_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&slow_git, fs::Permissions::from_mode(0o755)).unwrap();

        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &slow_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();

        insert_thread(
            &db,
            "t-slow",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/slow", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let reply = tokio::task::spawn_blocking({
            let socket = socket.clone();
            let epoch = epoch.clone();
            move || {
                fleet::client::request(
                    &socket,
                    &json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-slow"}}),
                    15_000,
                )
                .unwrap()
            }
        })
        .await
        .unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            reply["result"],
            json!({"version": 1, "state": "unavailable"}),
            "{reply}"
        );

        let pids_text = fs::read_to_string(&pids_file).unwrap();
        for pid_str in pids_text.split_whitespace() {
            let pid: i32 = pid_str.parse().unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while fleet::peer::native::kill(pid, 0).is_ok() && std::time::Instant::now() < deadline
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            assert!(
                fleet::peer::native::kill(pid, 0).is_err(),
                "process {pid} survived timeout"
            );
        }

        daemon.stop().await.unwrap();
    });
}

#[cfg(target_os = "linux")]
#[test]
fn forwards_to_remote_machine_and_handles_gone_unavailable_older_and_refused() {
    run(async {
        let root = temp_dir();
        let worker_root = root.path().join("worker");
        let hub_root = root.path().join("hub");
        fs::create_dir_all(&worker_root).unwrap();
        fs::create_dir_all(&hub_root).unwrap();

        let worker_wt = WorktreeRepo::new(&worker_root, "feat/remote");
        let hub_wt = WorktreeRepo::new(&hub_root, "feat/hub");

        let worker_setup = daemon_setup(&worker_root, &worker_wt.repo, "");
        let worker = start_daemon(worker_setup.options()).await.unwrap();
        let worker_socket = worker.socket_path.clone();
        let worker_db = Storage::open(worker_setup.data_dir().join("fleet.sqlite")).unwrap();
        let worker_epoch = worker_db.journal_epoch().unwrap();

        let worker_thread = worker_db
            .record_dispatched_thread(
                &NewThread {
                    id: "t-rem".into(),
                    project: "p1".into(),
                    slug: "rem".into(),
                    repo: Some(worker_wt.repo.display().to_string()),
                    dir: worker_wt.worktree.display().to_string(),
                    task: "remote work".into(),
                    kind: Some(ThreadKind::Thread),
                    created_by: "owner".into(),
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                },
                "d-rem",
            )
            .unwrap();
        worker_db
            .prepare_thread(&worker_thread.id, Some(("feat/remote", "origin/main")))
            .unwrap();
        worker_db
            .set_thread_state(&worker_thread.id, ThreadState::Working, &Default::default())
            .unwrap();

        insert_thread(
            &worker_db,
            "t-other",
            Some(&worker_wt.repo),
            &worker_wt.worktree,
            Some(("feat/remote", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        fs::write(
            worker_wt.worktree.join("keep.txt"),
            "line1\nremote-edit\nline3\n",
        )
        .unwrap();
        fs::write(worker_wt.worktree.join("remote-new.txt"), "from worker\n").unwrap();

        let mode_file = root.path().join("ssh-mode");
        let ssh_script = root.path().join("fake-ssh");
        fs::write(
            &ssh_script,
            format!(
                r#"#!/bin/sh
[ "$2" = -V ] && exit 0
mode=$(cat '{}' 2>/dev/null || echo ok)
if [ "$mode" = "down" ]; then
    echo "Connection refused" >&2
    exit 255
fi
if [ "$mode" = "old" ]; then
    echo ready
    read -r _req || exit 0
    echo '{{"ok":false,"code":"error","error":"machine-call does not run desktop-agent-change"}}'
    exit 0
fi
FLEET_SOCKET='{}' exec '{}' machine serve
"#,
                mode_file.display(),
                worker_socket.display(),
                env!("CARGO_BIN_EXE_fleet"),
            ),
        )
        .unwrap();
        fs::set_permissions(&ssh_script, fs::Permissions::from_mode(0o755)).unwrap();

        let hub_setup = daemon_setup(
            &hub_root,
            &hub_wt.repo,
            "[balancer]\nenabled = true\n[[balancer.machines]]\nname = \"worker\"\nssh = \"worker\"\n",
        );
        let mut hub_opts = hub_setup.options();
        hub_opts.ssh = Some(ssh_script.clone());
        let hub = start_daemon(hub_opts).await.unwrap();
        let hub_socket = hub.socket_path.clone();
        let hub_db = Storage::open(hub_setup.data_dir().join("fleet.sqlite")).unwrap();
        let hub_epoch = hub_db.journal_epoch().unwrap();

        hub_db
            .record_dispatch(&NewDispatch {
                id: "d-rem".into(),
                project: "p1".into(),
                slug: "rem".into(),
                kind: ThreadKind::Thread,
                machine: "worker".into(),
                ssh: "worker".into(),
                fleet: worker_epoch.clone(),
                repo: "acme/web".into(),
                branch: Some("feat/remote".into()),
            })
            .unwrap();
        hub_db
            .dispatch_started("d-rem", "t-rem", ThreadState::Working, None)
            .unwrap();

        let reply = call(
            &hub_socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem"}}),
        )
        .await;
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        assert_eq!(reply["result"]["uncommitted"], true);
        let list = reply["result"]["files"].as_array().unwrap();
        assert!(
            list.iter().any(|f| f["path"] == "keep.txt"
                && f["patch"].as_str().unwrap().contains("+remote-edit"))
        );
        assert!(
            list.iter()
                .any(|f| f["path"] == "remote-new.txt" && f["status"] == "untracked")
        );

        let cross = call(
            &worker_socket,
            json!({
                "method": "machine-call",
                "params": {
                    "fleet": worker_epoch,
                    "dispatch": "d-rem",
                    "method": "desktop-agent-change",
                    "params": {"epoch": worker_epoch, "thread": "t-other"}
                }
            }),
        )
        .await;
        assert_eq!(cross["ok"], false, "{cross}");
        assert_eq!(cross["code"], "refused", "{cross}");

        fs::write(&mode_file, "down").unwrap();
        let down = call(
            &hub_socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem"}}),
        )
        .await;
        assert_eq!(
            down["result"],
            json!({"version": 1, "state": "unavailable"})
        );

        fs::write(&mode_file, "old").unwrap();
        let older = call(
            &hub_socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem"}}),
        )
        .await;
        assert_eq!(
            older["result"],
            json!({"version": 1, "state": "unavailable"})
        );

        fs::write(&mode_file, "ok").unwrap();
        fs::remove_dir_all(&worker_wt.worktree).unwrap();
        let gone = call(
            &hub_socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem"}}),
        )
        .await;
        assert_eq!(gone["result"], json!({"version": 1, "state": "gone"}));

        hub_db.close_dispatch("d-rem").unwrap();
        let closed = call(
            &hub_socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem"}}),
        )
        .await;
        assert_eq!(closed["result"], json!({"version": 1, "state": "refused"}));

        hub.stop().await.unwrap();
        worker.stop().await.unwrap();
    });
}
