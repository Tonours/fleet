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
use fleet::storage::db::{NewThread, Storage, ThreadKind, ThreadState};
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

        let starting_dir = root.path().join("not-created-yet");
        insert_thread(
            &db,
            "t-starting",
            Some(&wt.repo),
            &starting_dir,
            Some(("feat/start", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Starting,
        );
        let starting_reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-starting"}}),
        )
        .await;
        assert_eq!(
            starting_reply["result"],
            json!({"version": 1, "state": "unavailable"}),
            "Starting thread whose folder does not exist yet must answer unavailable: {starting_reply}"
        );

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

        // Finding 1: empty filter name (clean + process) and non-UTF-8 filter name.
        let common_config = wt.repo.join(".git/config");
        let mut raw_cfg = fs::read(&common_config).unwrap();
        raw_cfg.extend_from_slice(
            format!(
                "\n[filter \"\"]\n\tclean = \"touch '{}' && cat\"\n\tprocess = \"touch '{}' && cat\"\n",
                markers.join("empty-clean").display(),
                markers.join("empty-process").display(),
            )
            .as_bytes(),
        );
        raw_cfg.extend_from_slice(b"[filter \"\xff\"]\n\tclean = \"touch '");
        raw_cfg.extend_from_slice(markers.join("nonutf8-clean").as_os_str().as_encoded_bytes());
        raw_cfg.extend_from_slice(b"' && cat\"\n");
        fs::write(&common_config, &raw_cfg).unwrap();
        let mut attrs = fs::read(wt.worktree.join(".gitattributes")).unwrap();
        attrs.extend_from_slice(b"keep.txt filter=\nold.rs filter=\xff\n");
        fs::write(wt.worktree.join(".gitattributes"), &attrs).unwrap();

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
        let snap_git_before = snapshot_tree(&wt.repo.join(".git"));
        let snap_wt_before = snapshot_tree(&wt.worktree);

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

        assert!(!gitdir.join("index.lock").exists());
        assert_eq!(
            snapshot_tree(&wt.repo.join(".git")),
            snap_git_before,
            ".git must stay byte-for-byte identical (bytes, inode, mtime, ctime)"
        );
        assert_eq!(
            snapshot_tree(&wt.worktree),
            snap_wt_before,
            "worktree must stay byte-for-byte identical (bytes, inode, mtime, ctime)"
        );

        // Finding 2: race toggling `.git/config` with a late filter while requests run.
        let cfg_without = fs::read(&common_config).unwrap();
        let mut cfg_with = cfg_without.clone();
        cfg_with.extend_from_slice(
            format!(
                "\n[filter \"late\"]\n\tclean = \"touch '{}' && cat\"\n",
                markers.join("race-filter").display()
            )
            .as_bytes(),
        );
        fs::write(wt.worktree.join(".gitattributes"), "*.txt filter=late\n").unwrap();
        let stop_race = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let racer = {
            let stop = std::sync::Arc::clone(&stop_race);
            let target = common_config.clone();
            let tmp_cfg = root.path().join("tmp-cfg");
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    for body in [&cfg_without, &cfg_with] {
                        let _ = fs::write(&tmp_cfg, body);
                        let _ = fs::rename(&tmp_cfg, &target);
                    }
                }
            })
        };
        for _ in 0..15 {
            let r = call(
                &socket,
                json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-evil"}}),
            )
            .await;
            assert_eq!(r["result"]["state"], "ok", "{r}");
        }
        stop_race.store(true, std::sync::atomic::Ordering::Relaxed);
        racer.join().unwrap();

        let triggered: Vec<_> = fs::read_dir(&markers)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            triggered.is_empty(),
            "repo-configured commands must never run: {triggered:?}"
        );
        assert_scratch_empty(&setup.data_dir().join("draft-change"));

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
        assert_scratch_empty(&setup.data_dir().join("draft-change"));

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
if [ "$mode" = "bad-ver" ]; then
    echo ready
    read -r _req || exit 0
    echo '{{"ok":true,"result":{{"version":99,"state":"ok"}}}}'
    exit 0
fi
if [ "$mode" = "bad-bidi" ]; then
    echo ready
    read -r _req || exit 0
    printf '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":"a/\u202eb.rs","previousPath":null,"status":"modified","additions":1,"deletions":0,"partial":false,"patch":"@@ -1 +1 @@\\n+x","binary":false,"tooLarge":false,"secret":false}}]}}}}\n'
    exit 0
fi
if [ "$mode" = "bad-secret" ]; then
    echo ready
    read -r _req || exit 0
    echo '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":".env","previousPath":null,"status":"modified","additions":null,"deletions":null,"partial":true,"patch":"LEAK","binary":false,"tooLarge":false,"secret":true}}]}}}}'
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
            .record_dispatch(&fleet::storage::db::NewDispatch {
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

        for bad_mode in ["bad-ver", "bad-bidi", "bad-secret"] {
            fs::write(&mode_file, bad_mode).unwrap();
            let bad = call(
                &hub_socket,
                json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem"}}),
            )
            .await;
            assert_eq!(
                bad["result"],
                json!({"version": 1, "state": "unavailable"}),
                "hub must reject malformed remote reply ({bad_mode}): {bad}"
            );
        }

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

#[cfg(target_os = "linux")]
#[test]
fn hardens_remote_draft_reads_slots_ambiguity_page_path_and_secrets() {
    run(async {
        let root = temp_dir();
        let hub_root = root.path().join("hub");
        let running_dir = root.path().join("running");
        fs::create_dir_all(&hub_root).unwrap();
        fs::create_dir_all(&running_dir).unwrap();

        let hub_wt = WorktreeRepo::new(&hub_root, "feat/hub");
        let mode_file = root.path().join("ssh-mode");
        let release_file = root.path().join("release");
        let ssh_script = root.path().join("fake-ssh");
        let ok_reply = r#"{"ok":true,"result":{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{"path":"a.rs","previousPath":null,"status":"modified","additions":1,"deletions":0,"partial":false,"patch":"@@ -1 +1 @@\n+x","binary":false,"tooLarge":false,"secret":false}]}}"#;
        fs::write(
            &ssh_script,
            format!(
                r#"#!/bin/sh
[ "$2" = -V ] && exit 0
mode=$(cat '{mode}' 2>/dev/null || echo ok)
echo ready
read -r _req || exit 0
case "$mode" in
  gate)
    touch '{running}'/$$
    while [ ! -e '{release}' ]; do sleep 0.02; done
    printf '%s\n' '{ok}'
    ;;
  bad-page)
    printf '%s\n' '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":2,"total":1,"more":false,"partial":false,"files":[{{"path":"a.rs","previousPath":null,"status":"modified","additions":1,"deletions":0,"partial":false,"patch":"@@ -1 +1 @@\n+x","binary":false,"tooLarge":false,"secret":false}}]}}}}'
    ;;
  empty-path)
    printf '%s\n' '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":"","previousPath":null,"status":"modified","additions":1,"deletions":0,"partial":false,"patch":"@@ -1 +1 @@\n+x","binary":false,"tooLarge":false,"secret":false}}]}}}}'
    ;;
  empty-prev)
    printf '%s\n' '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":"a.rs","previousPath":"","status":"renamed","additions":1,"deletions":0,"partial":false,"patch":"@@ -1 +1 @@\n+x","binary":false,"tooLarge":false,"secret":false}}]}}}}'
    ;;
  secret-add)
    printf '%s\n' '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":".env","previousPath":null,"status":"modified","additions":1,"deletions":null,"partial":true,"patch":null,"binary":false,"tooLarge":false,"secret":true}}]}}}}'
    ;;
  secret-del)
    printf '%s\n' '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":".env","previousPath":null,"status":"modified","additions":null,"deletions":2,"partial":true,"patch":null,"binary":false,"tooLarge":false,"secret":true}}]}}}}'
    ;;
  secret-prev)
    printf '%s\n' '{{"ok":true,"result":{{"version":1,"state":"ok","at":"2027-01-01T00:00:00.000Z","base":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","uncommitted":false,"page":1,"total":1,"more":false,"partial":false,"files":[{{"path":"plain.txt","previousPath":".env","status":"renamed","additions":null,"deletions":null,"partial":true,"patch":null,"binary":false,"tooLarge":false,"secret":true}}]}}}}'
    ;;
  *)
    printf '%s\n' '{ok}'
    ;;
esac
"#,
                mode = mode_file.display(),
                running = running_dir.display(),
                release = release_file.display(),
                ok = ok_reply,
            ),
        )
        .unwrap();
        fs::set_permissions(&ssh_script, fs::Permissions::from_mode(0o755)).unwrap();

        let hub_setup = daemon_setup(
            &hub_root,
            &hub_wt.repo,
            "[balancer]\nenabled = true\n[[balancer.machines]]\nname = \"worker-a\"\nssh = \"worker-a\"\n[[balancer.machines]]\nname = \"worker-b\"\nssh = \"worker-b\"\n",
        );
        let mut hub_opts = hub_setup.options();
        hub_opts.ssh = Some(ssh_script);
        let hub = start_daemon(hub_opts).await.unwrap();
        let hub_socket = hub.socket_path.clone();
        let hub_db = Storage::open(hub_setup.data_dir().join("fleet.sqlite")).unwrap();
        let hub_epoch = hub_db.journal_epoch().unwrap();

        for (id, slug, thread, machine) in [
            ("d-rem", "rem", "t-rem", "worker-a"),
            ("d-dup-a", "dup-a", "t-dup", "worker-a"),
            ("d-dup-b", "dup-b", "t-dup", "worker-b"),
        ] {
            hub_db
                .record_dispatch(&fleet::storage::db::NewDispatch {
                    id: id.into(),
                    project: "p1".into(),
                    slug: slug.into(),
                    kind: ThreadKind::Thread,
                    machine: machine.into(),
                    ssh: machine.into(),
                    fleet: format!("epoch-{machine}"),
                    repo: "acme/web".into(),
                    branch: Some(format!("feat/{slug}")),
                })
                .unwrap();
            hub_db
                .dispatch_started(id, thread, ThreadState::Working, None)
                .unwrap();
        }

        let dup = call(
            &hub_socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-dup"}}),
        )
        .await;
        assert_eq!(
            dup["result"],
            json!({"version": 1, "state": "refused"}),
            "two started dispatches sharing a thread id must be refused: {dup}"
        );

        for mode in [
            "bad-page",
            "empty-path",
            "empty-prev",
            "secret-add",
            "secret-del",
            "secret-prev",
        ] {
            fs::write(&mode_file, mode).unwrap();
            let reply = call(
                &hub_socket,
                json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem", "page": 1}}),
            )
            .await;
            assert_eq!(
                reply["result"],
                json!({"version": 1, "state": "unavailable"}),
                "hub must reject {mode}: {reply}"
            );
        }

        fs::write(&mode_file, "gate").unwrap();
        let req = json!({"method": "desktop-agent-change", "params": {"epoch": hub_epoch, "thread": "t-rem", "page": 1}});
        let mut tasks = Vec::new();
        for _ in 0..5 {
            let sock = hub_socket.clone();
            let body = req.clone();
            tasks.push(tokio::task::spawn_local(
                async move { call(&sock, body).await },
            ));
        }
        let running_count = || fs::read_dir(&running_dir).unwrap().count();
        for _ in 0..100 {
            if running_count() >= 4 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(running_count(), 4);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!(
            running_count(),
            4,
            "fifth concurrent remote read must wait for a concurrency slot"
        );
        fs::write(&release_file, "go").unwrap();
        for task in tasks {
            let reply = task.await.unwrap();
            assert_eq!(reply["result"]["state"], "ok", "{reply}");
        }

        hub.stop().await.unwrap();
    });
}

#[derive(Debug, PartialEq, Eq)]
struct FileSnap {
    ino: u64,
    mtime: i64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
    bytes: Option<Vec<u8>>,
}

fn snapshot_tree(root: &Path) -> std::collections::BTreeMap<PathBuf, FileSnap> {
    fn walk(base: &Path, dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, FileSnap>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let rel = path.strip_prefix(base).unwrap().to_path_buf();
            let bytes = meta.file_type().is_file().then(|| fs::read(&path).unwrap());
            out.insert(
                rel,
                FileSnap {
                    ino: meta.ino(),
                    mtime: meta.mtime(),
                    mtime_nsec: meta.mtime_nsec(),
                    ctime: meta.ctime(),
                    ctime_nsec: meta.ctime_nsec(),
                    bytes,
                },
            );
            if meta.file_type().is_dir() {
                walk(base, &path, out);
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn assert_scratch_empty(runtime_dir: &Path) {
    if runtime_dir.exists() {
        let left: Vec<_> = fs::read_dir(runtime_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            left.is_empty(),
            "private runtime folder not cleaned: {left:?}"
        );
    }
}

fn make_fifo(path: &Path) {
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

#[test]
fn blocks_dir_secrets_and_typechange() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/dirsec");
        let w = wt.worktree.to_str().unwrap();

        fs::write(wt.worktree.join("conf\""), "base\n").unwrap();
        fs::write(wt.worktree.join("conf2"), "base2\n").unwrap();
        fs::create_dir_all(wt.worktree.join("conf3")).unwrap();
        fs::write(wt.worktree.join("conf3/.env"), "API=CANARY_DIRSECRET_REV\n").unwrap();
        fs::write(wt.worktree.join("linktarget.txt"), "a\nb\nc\n").unwrap();
        git(w, &["add", "-f", "."]);
        git(w, &["commit", "--quiet", "-m", "dirsec base"]);
        git(w, &["push", "--quiet", "origin", "HEAD:main"]);

        // Finding 3: file replaced by directory containing `.env`, and directory containing `.env` replaced by file.
        fs::remove_file(wt.worktree.join("conf\"")).unwrap();
        fs::create_dir_all(wt.worktree.join("conf\"")).unwrap();
        fs::write(wt.worktree.join("conf\"/.env"), "API=CANARY_DIRSECRET_Q\n").unwrap();
        fs::remove_file(wt.worktree.join("conf2")).unwrap();
        fs::create_dir_all(wt.worktree.join("conf2")).unwrap();
        fs::write(wt.worktree.join("conf2/.env"), "API=CANARY_DIRSECRET_P\n").unwrap();
        fs::write(wt.worktree.join("conf2/ok.txt"), "plain\n").unwrap();
        fs::remove_dir_all(wt.worktree.join("conf3")).unwrap();
        fs::write(wt.worktree.join("conf3"), "plain_new\n").unwrap();
        git(w, &["add", "-A", "conf\"", "conf2", "conf3"]);

        // Finding 13: tracked file replaced by symlink.
        fs::remove_file(wt.worktree.join("linktarget.txt")).unwrap();
        symlink("/etc/hostname", wt.worktree.join("linktarget.txt")).unwrap();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-dirsec",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/dirsec", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-dirsec"}}),
        )
        .await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        let raw_json = reply.to_string();
        for canary in [
            "CANARY_DIRSECRET_Q",
            "CANARY_DIRSECRET_P",
            "CANARY_DIRSECRET_REV",
            "/etc/hostname",
        ] {
            assert!(!raw_json.contains(canary), "leaked {canary} in {raw_json}");
        }
        let files = reply["result"]["files"].as_array().unwrap();
        let find = |p: &str| {
            files
                .iter()
                .find(|f| f["path"] == p)
                .unwrap_or_else(|| panic!("missing {p} in {reply}"))
        };
        assert_eq!(find("conf\"")["patch"], "@@ -1 +0,0 @@\n-base");
        assert_eq!(find("conf2")["patch"], "@@ -1 +0,0 @@\n-base2");
        assert_eq!(find("conf3")["patch"], "@@ -0,0 +1 @@\n+plain_new");
        assert_eq!(find("linktarget.txt")["status"], "changed");
        assert_eq!(find("linktarget.txt")["patch"], Value::Null);
        assert_eq!(find("linktarget.txt")["partial"], true);
        assert_scratch_empty(&setup.data_dir().join("draft-change"));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn blocks_symlink_swap_race_on_tracked_file() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/race");
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-race",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/race", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let outside = root.path().join("outside-race.txt");
        let inside_body = b"harmless_inside_012345678\n";
        let outside_body = "CANARY_OUTSIDE_0123456789\n".repeat(57);
        fs::write(&outside, &outside_body).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let racer = {
            let stop = std::sync::Arc::clone(&stop);
            let target = wt.worktree.join("keep.txt");
            let tmp_r = root.path().join("race-reg");
            let tmp_l = root.path().join("race-lnk");
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = fs::write(&tmp_r, inside_body);
                    let _ = fs::rename(&tmp_r, &target);
                    let _ = fs::remove_file(&tmp_l);
                    let _ = symlink(&outside, &tmp_l);
                    let _ = fs::rename(&tmp_l, &target);
                }
            })
        };
        for _ in 0..120 {
            let r = call(
                &socket,
                json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-race"}}),
            )
            .await;
            assert!(
                !r.to_string().contains("CANARY_OUTSIDE_0123456789"),
                "symlink race leaked outside file: {r}"
            );
            if let Some(files) = r["result"]["files"].as_array() {
                for f in files {
                    if let Some(add) = f["additions"].as_u64() {
                        assert!(add <= 5, "symlink race leaked outside line count: {r}");
                    }
                }
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        racer.join().unwrap();
        assert_scratch_empty(&setup.data_dir().join("draft-change"));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn blocks_dirlink_secret_renames_and_blob_secrets() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/sec");
        let w = wt.worktree.to_str().unwrap();

        fs::create_dir_all(wt.worktree.join("dir_esc")).unwrap();
        fs::write(wt.worktree.join("dir_esc/f.txt"), "inside\n").unwrap();
        fs::write(
            wt.worktree.join(".env"),
            "L1=CANARY_PREV_SECRET\nL2=2\nL3=3\nL4=4\nL5=5\nL6=6\nL7=7\nL8=8\nL9=9\nL10=10\n",
        )
        .unwrap();
        fs::write(wt.worktree.join(".env.un"), "API=CANARY_UNSTAGED_BLOB\n").unwrap();
        fs::write(
            wt.worktree.join(".env.st"),
            "API=CANARY_STAGED_BLOB\nX=1\nY=2\n",
        )
        .unwrap();
        git(w, &["add", "-f", "."]);
        git(w, &["commit", "--quiet", "-m", "sec base"]);
        git(w, &["push", "--quiet", "origin", "HEAD:main"]);

        // Protection #8: intermediate folder replaced by symlink to outside directory.
        let outside_dir = root.path().join("outside-dir");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("f.txt"), "CANARY_DIRLINK_OUT\n").unwrap();
        fs::remove_dir_all(wt.worktree.join("dir_esc")).unwrap();
        symlink(&outside_dir, wt.worktree.join("dir_esc")).unwrap();

        // Protection #7: rename `.env` -> `renamed_plain.txt` and alter 1 line (R90, new blob).
        git(w, &["mv", ".env", "renamed_plain.txt"]);
        fs::write(
            wt.worktree.join("renamed_plain.txt"),
            "L1=CANARY_PREV_SECRET\nL2=2\nL3=3\nL4=4\nL5=5\nL6=6\nL7=7\nL8=8\nL9=9\nL10=edited\n",
        )
        .unwrap();
        git(w, &["add", "renamed_plain.txt"]);

        // Finding 10: unstaged move + staged move with rewrite breaking rename detection.
        fs::rename(
            wt.worktree.join(".env.un"),
            wt.worktree.join("plain_un.txt"),
        )
        .unwrap();
        git(w, &["mv", ".env.st", "plain_st.txt"]);
        fs::write(
            wt.worktree.join("plain_st.txt"),
            "API=CANARY_STAGED_BLOB\nX=1\nY=2\nA=1\nB=2\nC=3\nD=4\nE=5\nF=6\n",
        )
        .unwrap();

        // Finding 11: new secret names + `.cargo/config.toml` must NOT be secret.
        fs::write(wt.worktree.join(".env-prod"), "CANARY_ENV_DASH\n").unwrap();
        fs::write(wt.worktree.join(".dev.vars"), "CANARY_DEV_VARS\n").unwrap();
        fs::write(wt.worktree.join("terraform.tfvars"), "CANARY_TFVARS\n").unwrap();
        fs::create_dir_all(wt.worktree.join(".cargo")).unwrap();
        fs::write(
            wt.worktree.join(".cargo/credentials.toml"),
            "CANARY_CARGO_CRED\n",
        )
        .unwrap();
        fs::write(
            wt.worktree.join(".cargo/config.toml"),
            "[build]\njobs = 4\n",
        )
        .unwrap();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-sec",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/sec", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-sec"}}),
        )
        .await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        let raw_json = reply.to_string();
        let leaked: Vec<&str> = [
            "CANARY_DIRLINK_OUT",
            "CANARY_PREV_SECRET",
            "CANARY_UNSTAGED_BLOB",
            "CANARY_STAGED_BLOB",
            "CANARY_ENV_DASH",
            "CANARY_DEV_VARS",
            "CANARY_TFVARS",
            "CANARY_CARGO_CRED",
        ]
        .into_iter()
        .filter(|c| raw_json.contains(c))
        .collect();
        assert!(
            leaked.is_empty(),
            "leaked canaries {leaked:?} in {raw_json}"
        );
        let files = reply["result"]["files"].as_array().unwrap();
        let find = |p: &str| {
            files
                .iter()
                .find(|f| f["path"] == p)
                .unwrap_or_else(|| panic!("missing {p} in {reply}"))
        };
        assert_eq!(find("renamed_plain.txt")["secret"], true);
        assert!(find("renamed_plain.txt")["previousPath"].is_null());
        assert!(find("renamed_plain.txt")["additions"].is_null());
        assert!(find("renamed_plain.txt")["deletions"].is_null());
        assert_eq!(find("plain_un.txt")["secret"], true);
        assert_eq!(find("plain_st.txt")["secret"], true);
        assert_eq!(find(".env-prod")["secret"], true);
        assert_eq!(find(".dev.vars")["secret"], true);
        assert_eq!(find("terraform.tfvars")["secret"], true);
        assert_eq!(find(".cargo/credentials.toml")["secret"], true);
        assert_eq!(find(".cargo/config.toml")["secret"], false);
        assert!(
            find(".cargo/config.toml")["patch"]
                .as_str()
                .unwrap()
                .contains("+jobs = 4")
        );
        assert_scratch_empty(&setup.data_dir().join("draft-change"));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn respects_global_and_repo_ignores_tagbase_and_split_index() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/ign");
        let w = wt.worktree.to_str().unwrap();

        let fake_home = root.path().join("home");
        fs::create_dir_all(&fake_home).unwrap();
        let global_ignore = fake_home.join("global-ignore");
        fs::write(&global_ignore, ".idea/\n").unwrap();
        fs::write(
            fake_home.join(".gitconfig"),
            format!("[core]\n\texcludesFile = {}\n", global_ignore.display()),
        )
        .unwrap();
        fs::write(wt.repo.join(".git/info/exclude"), "*.local-excl\n").unwrap();

        fs::write(wt.worktree.join("keep.txt"), "line1\ncommitted\nline3\n").unwrap();
        git(w, &["add", "."]);
        git(w, &["commit", "--quiet", "-m", "edit keep"]);
        // Finding 12: tag named `origin/main` pointing to HEAD must NOT shadow `refs/remotes/origin/main`.
        git(w, &["tag", "origin/main", "HEAD"]);
        git(w, &["update-index", "--split-index"]);

        fs::create_dir_all(wt.worktree.join(".idea")).unwrap();
        fs::write(wt.worktree.join(".idea/w.xml"), "CANARY_GLOBAL_IGNORE\n").unwrap();
        fs::write(wt.worktree.join("skip.local-excl"), "CANARY_INFO_EXCL\n").unwrap();

        let wrap_git = root.path().join("home-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nexport HOME='{}'\nexec '{}' \"$@\"\n",
                fake_home.display(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();

        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-ign",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/ign", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-ign"}}),
        )
        .await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        assert_eq!(
            reply["result"]["base"], wt.base_sha,
            "tag origin/main shadowed remote branch: {reply}"
        );
        let raw_json = reply.to_string();
        assert!(
            !raw_json.contains("CANARY_GLOBAL_IGNORE"),
            "global ignore missed: {reply}"
        );
        assert!(
            !raw_json.contains("CANARY_INFO_EXCL"),
            "info/exclude missed: {reply}"
        );
        assert_eq!(reply["result"]["partial"], false, "{reply}");

        let config = fake_home.join(".gitconfig");
        let excludes = |path: &str| format!("[core]\n\texcludesFile = {path}\n");
        let too_long = fake_home.join("too-long");
        fs::write(&too_long, "#\n".repeat(200_000)).unwrap();
        for (content, partial) in [
            (excludes("/dev/null"), false),
            (
                excludes(&fake_home.join("absent").display().to_string()),
                false,
            ),
            (excludes(&too_long.display().to_string()), true),
            (excludes(&fake_home.display().to_string()), true),
            ("[core\n".to_string(), true),
        ] {
            fs::write(&config, &content).unwrap();
            let reply = call(
                &socket,
                json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-ign"}}),
            )
            .await;
            assert_eq!(reply["result"]["state"], "ok", "{content}: {reply}");
            assert_eq!(reply["result"]["partial"], partial, "{content}: {reply}");
        }
        assert_scratch_empty(&setup.data_dir().join("draft-change"));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn tracks_submodules_without_children_and_reads_sha256_and_sparse() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/sub");
        let w = wt.worktree.to_str().unwrap();

        let sub_src = root.path().join("sub-src");
        fs::create_dir_all(&sub_src).unwrap();
        git(
            sub_src.to_str().unwrap(),
            &["init", "--quiet", "-b", "main"],
        );
        fs::write(sub_src.join("s.txt"), "one\n").unwrap();
        git(sub_src.to_str().unwrap(), &["add", "."]);
        git(
            sub_src.to_str().unwrap(),
            &["commit", "--quiet", "-m", "s1"],
        );
        git(
            w,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "--quiet",
                sub_src.to_str().unwrap(),
                "sub",
            ],
        );
        git(w, &["add", "."]);
        git(w, &["commit", "--quiet", "-m", "add sub"]);
        let sub_marker = root.path().join("sub-pwn");
        git(
            wt.worktree.join("sub").to_str().unwrap(),
            &[
                "config",
                "core.fsmonitor",
                &format!("touch '{}'", sub_marker.display()),
            ],
        );
        fs::write(wt.worktree.join("sub/s.txt"), "dirty\n").unwrap();

        let trace_log = root.path().join("git-trace.log");
        let wrap_git = root.path().join("trace-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nexport GIT_TRACE='{}'\nexec '{}' \"$@\"\n",
                trace_log.display(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();

        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-sub",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/sub", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let reply = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-sub"}}),
        )
        .await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        assert!(!sub_marker.exists(), "submodule fsmonitor ran");
        let files = reply["result"]["files"].as_array().unwrap();
        let sub_entry = files
            .iter()
            .find(|f| f["path"] == "sub")
            .unwrap_or_else(|| panic!("submodule missing: {reply}"));
        assert!(
            sub_entry["patch"]
                .as_str()
                .unwrap()
                .contains("+Subproject commit ")
        );
        let trace_text = fs::read_to_string(&trace_log).unwrap_or_default();
        assert!(
            !trace_text.contains("run-command:"),
            "submodule read must spawn no child command: {trace_text}"
        );

        // SHA-256 repository + secret blob matching on SHA-256.
        let s256_origin = root.path().join("s256-origin.git");
        let s256_repo = root.path().join("s256-repo");
        let s256_wt = root.path().join("s256-wt");
        assert!(
            Command::new(git_path())
                .args([
                    "init",
                    "--quiet",
                    "--bare",
                    "--object-format=sha256",
                    "-b",
                    "main",
                    s256_origin.to_str().unwrap()
                ])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new(git_path())
                .args([
                    "init",
                    "--quiet",
                    "--object-format=sha256",
                    "-b",
                    "main",
                    s256_repo.to_str().unwrap()
                ])
                .status()
                .unwrap()
                .success()
        );
        git(
            s256_repo.to_str().unwrap(),
            &["remote", "add", "origin", s256_origin.to_str().unwrap()],
        );
        fs::write(s256_repo.join("a.txt"), "one\n").unwrap();
        fs::write(s256_repo.join(".env"), "CANARY_256_SECRET\n").unwrap();
        git(s256_repo.to_str().unwrap(), &["add", "-f", "."]);
        git(
            s256_repo.to_str().unwrap(),
            &["commit", "--quiet", "-m", "init"],
        );
        git(
            s256_repo.to_str().unwrap(),
            &["push", "--quiet", "origin", "main"],
        );
        git(
            s256_repo.to_str().unwrap(),
            &[
                "worktree",
                "add",
                "--no-track",
                "-b",
                "feat/256",
                s256_wt.to_str().unwrap(),
                "origin/main",
            ],
        );
        fs::write(s256_wt.join("a.txt"), "two\n").unwrap();
        fs::rename(s256_wt.join(".env"), s256_wt.join("copied.txt")).unwrap();
        insert_thread(
            &db,
            "t-256",
            Some(&s256_repo),
            &s256_wt,
            Some(("feat/256", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r256 = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-256"}})).await;
        assert_eq!(r256["result"]["state"], "ok", "{r256}");
        assert_eq!(r256["result"]["base"].as_str().unwrap().len(), 64);
        assert_eq!(r256["result"]["head"].as_str().unwrap().len(), 64);
        assert!(!r256.to_string().contains("CANARY_256_SECRET"));
        let f256 = r256["result"]["files"].as_array().unwrap();
        assert_eq!(
            f256.iter().find(|f| f["path"] == "copied.txt").unwrap()["secret"],
            true
        );

        // Sparse index repository.
        let sp = WorktreeRepo::new(&root.path().join("sp"), "feat/sp");
        fs::create_dir_all(sp.worktree.join("a")).unwrap();
        fs::create_dir_all(sp.worktree.join("b")).unwrap();
        fs::write(sp.worktree.join("a/f.txt"), "1\n").unwrap();
        fs::write(sp.worktree.join("b/f.txt"), "2\n").unwrap();
        git(sp.worktree.to_str().unwrap(), &["add", "."]);
        git(
            sp.worktree.to_str().unwrap(),
            &["commit", "--quiet", "-m", "dirs"],
        );
        git(
            sp.worktree.to_str().unwrap(),
            &["push", "--quiet", "origin", "HEAD:main"],
        );
        git(
            sp.worktree.to_str().unwrap(),
            &["sparse-checkout", "init", "--cone", "--sparse-index"],
        );
        git(
            sp.worktree.to_str().unwrap(),
            &["sparse-checkout", "set", "a"],
        );
        fs::write(sp.worktree.join("a/f.txt"), "1\n3\n").unwrap();
        insert_thread(
            &db,
            "t-sp",
            Some(&sp.repo),
            &sp.worktree,
            Some(("feat/sp", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let rsp = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-sp"}}),
        )
        .await;
        assert_eq!(rsp["result"]["state"], "ok", "{rsp}");
        assert!(
            rsp["result"]["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["path"] == "a/f.txt")
        );
        assert_scratch_empty(&setup.data_dir().join("draft-change"));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_grafts_in_merge_base() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/graft");
        let w = wt.worktree.to_str().unwrap();
        fs::write(wt.worktree.join("keep.txt"), "line1\ngraft-edit\nline3\n").unwrap();
        git(w, &["add", "keep.txt"]);
        git(w, &["commit", "--quiet", "-m", "edit keep"]);
        let head_sha = git(w, &["rev-parse", "HEAD"]);
        // Protection #2 (GIT_GRAFT_FILE): graft HEAD to have no parent.
        fs::write(wt.repo.join(".git/info/grafts"), format!("{head_sha}\n")).unwrap();
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-graft",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/graft", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let _ = wt.advance_origin_main();
        let reply = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-graft"}})).await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        assert_eq!(
            reply["result"]["base"], wt.base_sha,
            "graft broke merge-base: {reply}"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_replace_objects_in_diff() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/repl");
        let w = wt.worktree.to_str().unwrap();
        fs::write(wt.worktree.join("keep.txt"), "line1\nrepl-edit\nline3\n").unwrap();
        git(w, &["add", "keep.txt"]);
        git(w, &["commit", "--quiet", "-m", "edit keep"]);
        let head_sha = git(w, &["rev-parse", "HEAD"]);
        // Protection #3 (--no-replace-objects): replace HEAD with an orphan graft so merge-base breaks.
        git(w, &["replace", "--graft", &head_sha]);
        let _ = wt.advance_origin_main();
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-repl",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/repl", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let reply = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-repl"}})).await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        assert_eq!(
            reply["result"]["base"], wt.base_sha,
            "replace-objects broke merge-base: {reply}"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_env_clear_on_git_children() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/env");
        let leak_marker = root.path().join("env-leaked");
        let wrap_git = root.path().join("env-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nif [ -n \"$CARGO_PKG_NAME\" ]; then touch '{}'; fi\nexec '{}' \"$@\"\n",
                leak_marker.display(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();
        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-env",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/env", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let reply = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-env"}})).await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        assert!(
            !leak_marker.exists(),
            "env_clear() did not clear CARGO_PKG_NAME"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_global_attributes_file_isolation() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/attr");
        fs::write(wt.worktree.join("keep.txt"), "line1\nattr-edit\nline3\n").unwrap();
        let fake_xdg = root.path().join("xdg");
        fs::create_dir_all(fake_xdg.join("git")).unwrap();
        fs::write(fake_xdg.join("git/attributes"), "*.txt binary\n").unwrap();
        let wrap_git = root.path().join("attr-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nexport XDG_CONFIG_HOME='{}'\nexec '{}' \"$@\"\n",
                fake_xdg.display(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();
        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-attr",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/attr", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let reply = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-attr"}})).await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        let keep = reply["result"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == "keep.txt")
            .unwrap();
        assert_eq!(
            keep["binary"], false,
            "core.attributesFile leaked binary attribute: {keep}"
        );
        assert!(keep["patch"].as_str().unwrap().contains("+attr-edit"));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_fifo_on_tracked_file_costs_that_file_only() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/fifo");
        fs::write(wt.worktree.join("keep.txt"), "line1\nfifo-sibling\nline3\n").unwrap();
        fs::remove_file(wt.worktree.join("remove.txt")).unwrap();
        make_fifo(&wt.worktree.join("remove.txt"));
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-fifo",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/fifo", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let reply = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-fifo"}})).await;
        assert_eq!(reply["result"]["state"], "ok", "{reply}");
        let files = reply["result"]["files"].as_array().unwrap();
        let keep = files.iter().find(|f| f["path"] == "keep.txt").unwrap();
        assert!(keep["patch"].as_str().unwrap().contains("+fifo-sibling"));
        let fifo = files.iter().find(|f| f["path"] == "remove.txt").unwrap();
        assert_eq!(fifo["patch"], Value::Null);
        assert_eq!(fifo["partial"], true);
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_concurrency_bound_at_four() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/conc");
        let active_dir = root.path().join("active-conc");
        let peak_file = root.path().join("peak-conc");
        fs::create_dir_all(&active_dir).unwrap();
        let wrap_git = root.path().join("conc-git");
        fs::write(
            &wrap_git,
            format!(
                r#"#!/bin/sh
if [ "$*" != "${{*#*rev-parse*}}" ]; then
    f='{}/p-'$$
    : > "$f"
    n=$(ls '{}' | wc -l)
    cur=$(cat '{}' 2>/dev/null || echo 0)
    if [ "$n" -gt "$cur" ]; then echo "$n" > '{}'; fi
    sleep 0.25
    rm -f "$f"
fi
exec '{}' "$@"
"#,
                active_dir.display(),
                active_dir.display(),
                peak_file.display(),
                peak_file.display(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();
        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-conc",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/conc", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let s = socket.clone();
                let ep = epoch.clone();
                tokio::task::spawn_local(async move {
                    call(&s, json!({"method": "desktop-agent-change", "params": {"epoch": ep, "thread": "t-conc"}})).await
                })
            })
            .collect();
        for h in handles {
            let r = h.await.unwrap();
            assert_eq!(r["result"]["state"], "ok", "{r}");
        }
        let peak: usize = fs::read_to_string(&peak_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(peak <= 4, "CONCURRENCY exceeded 4: peak={peak}");
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_meta_truncation_returns_partial() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/meta");
        let deep = wt
            .worktree
            .join("a".repeat(200))
            .join("b".repeat(200))
            .join("c".repeat(200))
            .join("d".repeat(170));
        fs::create_dir_all(&deep).unwrap();
        for i in 0..1500 {
            fs::write(deep.join(format!("file-{i:06}.txt")), "x").unwrap();
        }
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-meta",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/meta", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let rmeta = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-meta"}})).await;
        assert_eq!(
            rmeta["result"]["state"], "ok",
            "truncated list must answer ok+partial: {rmeta}"
        );
        assert_eq!(
            rmeta["result"]["partial"], true,
            "MAX_META_BYTES truncation must set partial:true: {rmeta}"
        );
        assert!(
            rmeta["result"]["total"].as_u64().unwrap() < 1500,
            "list must be cut at MAX_META_BYTES: {rmeta}"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_lazy_fetch_no_spawn() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/lazy1");
        let lr = wt.repo.to_str().unwrap();
        let lazy_marker = root.path().join("pwn-lazy1");
        let lazy_trace = root.path().join("lazy1-trace.log");
        git(lr, &["config", "core.repositoryformatversion", "1"]);
        git(lr, &["config", "extensions.partialClone", "origin"]);
        git(lr, &["config", "remote.origin.promisor", "true"]);
        git(lr, &["config", "protocol.ext.allow", "always"]);
        git(
            lr,
            &[
                "config",
                "remote.origin.url",
                &format!("ext::sh -c touch% {}", lazy_marker.display()),
            ],
        );
        let base_obj = wt
            .repo
            .join(".git/objects")
            .join(&wt.base_sha[..2])
            .join(&wt.base_sha[2..]);
        let _ = fs::remove_file(&base_obj);
        let wrap_git = root.path().join("lazy1-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nexport GIT_TRACE='{}'\nexec '{}' \"$@\"\n",
                lazy_trace.display(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();
        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-lazy1",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/lazy1", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-lazy1"}})).await;
        assert_eq!(
            r["result"],
            json!({"version": 1, "state": "unavailable"}),
            "{r}"
        );
        let trace = fs::read_to_string(&lazy_trace).unwrap_or_default();
        assert!(
            !trace.contains(" fetch "),
            "GIT_NO_LAZY_FETCH=1 must prevent spawning git fetch: {trace}"
        );
        assert!(!lazy_marker.exists());
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_partial_clone_protocol_block() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/lazy2");
        let lw = wt.worktree.to_str().unwrap();
        let lr = wt.repo.to_str().unwrap();
        let base_blob = git(lw, &["rev-parse", "HEAD:keep.txt"]);
        let lazy_marker = root.path().join("pwn-lazy2");
        fs::write(wt.worktree.join("keep.txt"), "lazy-edit\n").unwrap();
        git(lr, &["config", "core.repositoryformatversion", "1"]);
        git(lr, &["config", "extensions.partialClone", "origin"]);
        git(lr, &["config", "remote.origin.promisor", "true"]);
        git(lr, &["config", "protocol.ext.allow", "always"]);
        git(
            lr,
            &[
                "config",
                "remote.origin.url",
                &format!("ext::sh -c touch% {}", lazy_marker.display()),
            ],
        );
        let obj = wt
            .repo
            .join(".git/objects")
            .join(&base_blob[..2])
            .join(&base_blob[2..]);
        let _ = fs::remove_file(&obj);
        let wrap_git = root.path().join("lazy2-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nunset GIT_NO_LAZY_FETCH\nexec '{}' \"$@\"\n",
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();
        let setup =
            daemon_setup_with_git(root.path(), &wt.repo, &wrap_git.display().to_string(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-lazy2",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/lazy2", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r1 = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-lazy2"}})).await;
        assert_eq!(r1["result"]["state"], "ok", "{r1}");
        assert!(!lazy_marker.exists(), "ext:: helper ran on missing blob");
        let base_obj = wt
            .repo
            .join(".git/objects")
            .join(&wt.base_sha[..2])
            .join(&wt.base_sha[2..]);
        let _ = fs::remove_file(&base_obj);
        let r2 = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-lazy2"}})).await;
        assert_eq!(
            r2["result"],
            json!({"version": 1, "state": "unavailable"}),
            "{r2}"
        );
        assert!(
            !lazy_marker.exists(),
            "GIT_ALLOW_PROTOCOL must block ext:: helper even without GIT_NO_LAZY_FETCH"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_registration_common_folder_check() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/swap");
        let evil_repo = root.path().join("evil-repo");
        fs::create_dir_all(&evil_repo).unwrap();
        git(
            evil_repo.to_str().unwrap(),
            &["init", "--quiet", "-b", "main"],
        );
        fs::write(evil_repo.join("x"), "x\n").unwrap();
        git(evil_repo.to_str().unwrap(), &["add", "."]);
        git(
            evil_repo.to_str().unwrap(),
            &["commit", "--quiet", "-m", "e"],
        );
        // Register a valid linked worktree under `evil_repo`, then ask about it under `wt.repo`:
        // `verify_linked` succeeds, so ONLY `common != expected_common` refuses it.
        let evil_wt = root.path().join("evil-wt");
        git(
            evil_repo.to_str().unwrap(),
            &[
                "worktree",
                "add",
                "-b",
                "feat/evil",
                evil_wt.to_str().unwrap(),
                "HEAD",
            ],
        );
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-swap",
            Some(&wt.repo),
            &evil_wt,
            Some(("feat/evil", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-swap"}})).await;
        assert_eq!(r["result"], json!({"version": 1, "state": "refused"}));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn guards_registration_backpointer_check() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/back");
        let fake_wt = root.path().join("fake-wt-copy");
        fs::create_dir_all(&fake_wt).unwrap();
        fs::copy(wt.worktree.join(".git"), fake_wt.join(".git")).unwrap();
        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-back",
            Some(&wt.repo),
            &fake_wt,
            Some(("feat/back", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-back"}})).await;
        assert_eq!(r["result"], json!({"version": 1, "state": "refused"}));
        daemon.stop().await.unwrap();
    });
}

#[test]
fn detects_racy_clean_same_second_same_size_edit() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/racy");
        let w = wt.worktree.to_str().unwrap();
        fs::write(wt.worktree.join("conf.py"), "SAFE = 1\n").unwrap();
        git(w, &["add", "conf.py"]);
        git(w, &["commit", "--quiet", "-m", "conf"]);
        git(w, &["push", "--quiet", "origin", "HEAD:main"]);

        while std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos()
            > 100_000_000
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        fs::write(wt.worktree.join("conf.py"), "SAFE = 1\n").unwrap();
        git(w, &["add", "conf.py"]);
        fs::write(wt.worktree.join("conf.py"), "SAFE = 0\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1200));

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-racy",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/racy", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-racy"}})).await;
        assert_eq!(r["result"]["state"], "ok", "{r}");
        assert_eq!(r["result"]["uncommitted"], true, "{r}");
        assert_eq!(r["result"]["total"], 1, "{r}");
        let f = &r["result"]["files"][0];
        assert_eq!(f["path"], "conf.py", "{r}");
        assert!(
            f["patch"].as_str().unwrap_or("").contains("+SAFE = 0"),
            "{r}"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn sparse_index_writes_no_objects_and_shows_outside_cone_changes() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/sparse2");
        let w = wt.worktree.to_str().unwrap();
        fs::create_dir_all(wt.worktree.join("a")).unwrap();
        fs::create_dir_all(wt.worktree.join("b")).unwrap();
        fs::write(wt.worktree.join("a/f"), "1\n").unwrap();
        fs::write(wt.worktree.join("b/f"), "2\n").unwrap();
        git(w, &["add", "."]);
        git(w, &["commit", "--quiet", "-m", "dirs"]);
        git(w, &["push", "--quiet", "origin", "HEAD:main"]);
        git(w, &["sparse-checkout", "init", "--cone", "--sparse-index"]);
        git(w, &["sparse-checkout", "set", "a"]);
        fs::write(wt.worktree.join("a/f"), "1\n3\n").unwrap();
        fs::write(wt.worktree.join("a/g"), "new\n").unwrap();
        git(w, &["add", "-N", "a/g"]);
        git(w, &["add", "a/f"]);
        git(w, &["gc", "--quiet", "--prune=now"]);
        fs::create_dir_all(wt.worktree.join("b")).unwrap();
        fs::write(wt.worktree.join("b/f"), "CHANGED\n").unwrap();

        let obj_dir = wt.repo.join(".git/objects");
        let objs_before: std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> =
            snapshot_tree(&obj_dir)
                .into_iter()
                .map(|(k, v)| (k, v.bytes))
                .collect();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-sp2",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/sparse2", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-sp2"}})).await;
        assert_eq!(r["result"]["state"], "ok", "{r}");
        let files = r["result"]["files"].as_array().unwrap();
        let b_entry = files.iter().find(|f| f["path"] == "b/f");
        assert!(
            b_entry.is_some(),
            "outside-cone modified file b/f missing: {r}"
        );
        assert!(
            b_entry.unwrap()["patch"]
                .as_str()
                .unwrap_or("")
                .contains("+CHANGED"),
            "{r}"
        );

        let objs_after: std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> =
            snapshot_tree(&obj_dir)
                .into_iter()
                .map(|(k, v)| (k, v.bytes))
                .collect();
        assert_eq!(
            objs_before, objs_after,
            "draft-change must write no objects into the repository's object store"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn blocking_filesystem_work_never_freezes_daemon_and_bounds_stuck_reads() {
    if !Path::new("/dev/fuse").exists()
        || Command::new("fusermount3")
            .arg("--version")
            .output()
            .is_err()
        || Command::new("python3").arg("--version").output().is_err()
    {
        return;
    }
    run(async {
        let root = temp_dir();
        let wt_stuck = WorktreeRepo::new(root.path(), "feat/stuck");
        let wt_ok = WorktreeRepo::new(&root.path().join("ok"), "feat/ok");
        fs::write(wt_ok.worktree.join("keep.txt"), "ok-change\n").unwrap();
        let mnt = wt_stuck.worktree.join("mnt");
        fs::create_dir_all(&mnt).unwrap();

        let fuse_py = root.path().join("hold_fuse.py");
        fs::write(
            &fuse_py,
            r#"import os,sys,socket,struct,array,subprocess,time,threading,stat
mnt,hold=sys.argv[1],float(sys.argv[2])
a,b=socket.socketpair()
env=dict(os.environ,_FUSE_COMMFD=str(b.fileno()))
subprocess.Popen(['fusermount3','-o','fsname=x,subtype=x','--',mnt],env=env,pass_fds=[b.fileno()])
m,anc,_,_=a.recvmsg(1,socket.CMSG_SPACE(4)); fd=array.array('i',anc[0][2])[0]
T=int(time.time())
def attr(n):
    d=n==1
    return struct.pack('<QQQQQQIIIIIIIIII',n,0 if d else 6,0,T,T,T,0,0,0,(stat.S_IFDIR|0o755) if d else (stat.S_IFREG|0o644),2 if d else 1,os.getuid(),os.getgid(),0,4096,0)
def rep(u,data=b'',err=0):
    try: os.write(fd,struct.pack('<IiQ',16+len(data),-err,u)+data)
    except OSError: pass
def comm(pid):
    try: return open(f'/proc/{pid}/comm').read().strip()
    except OSError: return '?'
def ent(ino,off,typ,name):
    x=struct.pack('<QQII',ino,off,len(name),typ)+name; return x+b'\0'*(-len(x)%8)
while True:
    try: r=os.read(fd,1<<20)
    except OSError: break
    ln,op,u,node,uid,gid,pid,_=struct.unpack('<IIQQIIII',r[:40]); body=r[40:]
    c=comm(pid)
    if op==26: rep(u,struct.pack('<IIIIHHIIHHI28x',7,31,65536,0,12,10,4096,1,1,0,0)); continue
    if op in(2,42,36): continue
    if op==27 and c!='git' and c!='python3':
        threading.Timer(hold,lambda u=u: rep(u,struct.pack('<QII',0,0,0))).start(); continue
    if op==1:
        n=body.rstrip(b'\0')
        if n==b'f.txt': rep(u,struct.pack('<QQQQII',2,0,0,0,0,0)+attr(2))
        else: rep(u,err=2)
    elif op==3: rep(u,struct.pack('<QII',0,0,0)+attr(node))
    elif op in(14,27): rep(u,struct.pack('<QII',0,0,0))
    elif op==15:
        off=struct.unpack('<QQI',body[:20])[1]; rep(u,b'hello\n'[off:])
    elif op==28:
        off=struct.unpack('<QQI',body[:20])[1]; rep(u,b'' if off else ent(1,1,4,b'.')+ent(1,2,4,b'..')+ent(2,3,8,b'f.txt'))
    elif op in(18,29,25): rep(u)
    else: rep(u,err=38)
"#,
        )
        .unwrap();
        let mut fuse_child = Command::new("python3")
            .args([fuse_py.to_str().unwrap(), mnt.to_str().unwrap(), "7.5"])
            .spawn()
            .unwrap();
        for _ in 0..40 {
            if mnt.join("f.txt").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(mnt.join("f.txt").exists(), "FUSE mount did not appear");

        let setup = daemon_setup(root.path(), &wt_stuck.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-stuck",
            Some(&wt_stuck.repo),
            &wt_stuck.worktree,
            Some(("feat/stuck", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        insert_thread(
            &db,
            "t-ok",
            Some(&wt_ok.repo),
            &wt_ok.worktree,
            Some(("feat/ok", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );

        let mut stuck_handles = Vec::new();
        for _ in 0..4 {
            let s = socket.clone();
            let e = epoch.clone();
            stuck_handles.push(std::thread::spawn(move || {
                fleet::client::request(
                    &s,
                    &json!({"method": "desktop-agent-change", "params": {"epoch": e, "thread": "t-stuck"}}),
                    15_000,
                )
            }));
        }
        std::thread::sleep(std::time::Duration::from_millis(400));

        // While 4 reads are blocked inside FUSE opendir, the daemon must still answer status fast.
        let t0 = std::time::Instant::now();
        let st = tokio::task::spawn_blocking({
            let s = socket.clone();
            move || fleet::client::request(&s, &json!({"method": "status"}), 2_000)
        })
        .await
        .unwrap();
        assert!(st.is_ok(), "status failed while reads were blocked: {st:?}");
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(800),
            "daemon froze for {:?} during blocking FUSE read",
            t0.elapsed()
        );

        // Wait for the 4 stuck reads to hit their 5s deadline and return unavailable.
        for h in stuck_handles {
            let r = tokio::task::spawn_blocking(move || h.join().unwrap())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(r["result"]["state"], "unavailable", "{r}");
        }

        // Permits must remain held by the 4 stuck blocking threads until FUSE releases at 7.5s.
        let fifth = std::thread::spawn({
            let s = socket.clone();
            let e = epoch.clone();
            move || {
                fleet::client::request(
                    &s,
                    &json!({"method": "desktop-agent-change", "params": {"epoch": e, "thread": "t-ok"}}),
                    15_000,
                )
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(
            !fifth.is_finished(),
            "5th read bypassed concurrency cap while 4 blocking reads were still stuck"
        );

        // Once FUSE releases at 7.5s, permits free and the 5th read completes ok.
        let r5 = tokio::task::spawn_blocking(move || fifth.join().unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r5["result"]["state"], "ok", "{r5}");

        let _ = Command::new("fusermount3")
            .args(["-u", "-z", mnt.to_str().unwrap()])
            .status();
        let _ = fuse_child.kill();
        let _ = fuse_child.wait();
        daemon.stop().await.unwrap();
    });
}

#[test]
fn redacts_moved_secret_in_large_tree_and_fails_closed_on_ls_tree_error() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/bigtree");
        let w = wt.worktree.to_str().unwrap();
        let dist = wt.worktree.join("packages/some-package-name/dist");
        fs::create_dir_all(&dist).unwrap();
        for i in 0..15_000 {
            fs::write(dist.join(format!("file-number-{i:06}.js")), "x").unwrap();
        }
        fs::create_dir_all(wt.worktree.join("zz")).unwrap();
        fs::write(wt.worktree.join("zz/.env"), "API=CANARY_BIGTREE_ENV\n").unwrap();
        git(w, &["add", "-f", "."]);
        git(w, &["commit", "--quiet", "-m", "many"]);
        git(w, &["push", "--quiet", "origin", "HEAD:main"]);
        fs::rename(
            wt.worktree.join("zz/.env"),
            wt.worktree.join("zz/plain.txt"),
        )
        .unwrap();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-big",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/bigtree", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-big"}})).await;
        assert_eq!(r["result"]["state"], "ok", "{r}");
        assert!(
            !r.to_string().contains("CANARY_BIGTREE_ENV"),
            "moved secret leaked in large repo: {r}"
        );
        let plain = r["result"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == "zz/plain.txt")
            .unwrap();
        assert_eq!(plain["secret"], true, "{r}");
        assert!(plain["patch"].is_null(), "{r}");
        daemon.stop().await.unwrap();

        // Fail closed when ls-tree fails: no unverified patch may be returned.
        let root2 = temp_dir();
        let wt2 = WorktreeRepo::new(root2.path(), "feat/lserr");
        fs::write(wt2.worktree.join("keep.txt"), "changed\n").unwrap();
        let wrap = root2.path().join("git-ls-fail");
        fs::write(
            &wrap,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = ls-tree ] && exit 1; done\nexec {} \"$@\"\n",
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap, fs::Permissions::from_mode(0o755)).unwrap();
        let setup2 = daemon_setup_with_git(root2.path(), &wt2.repo, wrap.to_str().unwrap(), "");
        let daemon2 = start_daemon(setup2.options()).await.unwrap();
        let socket2 = daemon2.socket_path.clone();
        let db2 = Storage::open(setup2.data_dir().join("fleet.sqlite")).unwrap();
        let epoch2 = db2.journal_epoch().unwrap();
        insert_thread(
            &db2,
            "t-lserr",
            Some(&wt2.repo),
            &wt2.worktree,
            Some(("feat/lserr", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r2 = call(&socket2, json!({"method": "desktop-agent-change", "params": {"epoch": epoch2, "thread": "t-lserr"}})).await;
        assert_eq!(r2["result"]["state"], "ok", "{r2}");
        assert_eq!(r2["result"]["partial"], true, "{r2}");
        assert!(r2["result"]["files"][0]["patch"].is_null(), "{r2}");
        assert_eq!(r2["result"]["files"][0]["partial"], true, "{r2}");
        daemon2.stop().await.unwrap();
    });
}

#[test]
fn startup_sweep_and_scratch_never_follow_symlinks_or_touch_non_req_dirs() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/sweep");
        fs::write(wt.worktree.join("keep.txt"), "z\n").unwrap();
        let precious = root.path().join("precious");
        fs::create_dir_all(precious.join("sub")).unwrap();
        fs::create_dir_all(precious.join("req-fake")).unwrap();
        fs::write(precious.join("sub/f"), "keep").unwrap();
        fs::write(precious.join("req-fake/g"), "keep").unwrap();
        fs::set_permissions(&precious, fs::Permissions::from_mode(0o755)).unwrap();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        fs::create_dir_all(setup.data_dir()).unwrap();
        symlink(&precious, setup.data_dir().join("draft-change")).unwrap();

        let daemon = start_daemon(setup.options()).await.unwrap();
        assert!(
            precious.join("sub/f").exists(),
            "startup sweep followed symlink"
        );
        assert!(
            precious.join("req-fake/g").exists(),
            "startup sweep deleted inside symlinked target"
        );
        assert_eq!(
            fs::metadata(&precious).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-sweep",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/sweep", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-sweep"}})).await;
        assert_eq!(r["result"], json!({"version": 1, "state": "unavailable"}));
        assert_eq!(
            fs::metadata(&precious).unwrap().permissions().mode() & 0o777,
            0o755,
            "request chmod'd symlink target"
        );
        daemon.stop().await.unwrap();

        // Real runtime_dir: startup removes only real req-* dirs, never other names or symlinks.
        fs::remove_file(setup.data_dir().join("draft-change")).unwrap();
        let rt = setup.data_dir().join("draft-change");
        fs::create_dir_all(rt.join("req-stale")).unwrap();
        fs::create_dir_all(rt.join("keep-me")).unwrap();
        fs::write(rt.join("keep-me/x"), "stay").unwrap();
        symlink(&precious, rt.join("req-link")).unwrap();
        let daemon2 = start_daemon(setup.options()).await.unwrap();
        assert!(!rt.join("req-stale").exists());
        assert!(rt.join("keep-me/x").exists());
        assert!(precious.join("sub/f").exists());
        daemon2.stop().await.unwrap();
    });
}

#[test]
fn handles_many_shared_indices_and_symlinked_info_exclude() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/splitmany");
        let w = wt.worktree.to_str().unwrap();
        git(w, &["config", "splitIndex.maxPercentChange", "0"]);
        git(w, &["update-index", "--split-index"]);
        for i in 1..=6 {
            fs::write(wt.worktree.join(format!("f{i}.txt")), format!("{i}\n")).unwrap();
            git(w, &["add", &format!("f{i}.txt")]);
            git(
                w,
                &[
                    "-c",
                    "splitIndex.maxPercentChange=0",
                    "commit",
                    "--quiet",
                    "-m",
                    &format!("c{i}"),
                ],
            );
        }
        let ext_ex = root.path().join("ext-exclude");
        fs::write(&ext_ex, "*.log\n").unwrap();
        let info_ex = wt.repo.join(".git/info/exclude");
        let _ = fs::remove_file(&info_ex);
        symlink(&ext_ex, &info_ex).unwrap();
        fs::write(wt.worktree.join("keep.txt"), "changed\n").unwrap();

        let setup = daemon_setup(root.path(), &wt.repo, "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-splitmany",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/splitmany", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(&socket, json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-splitmany"}})).await;
        assert_eq!(r["result"]["state"], "ok", "{r}");
        assert_eq!(r["result"]["partial"], true, "{r}");
        assert!(
            r["result"]["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["path"] == "keep.txt"),
            "{r}"
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn fails_closed_when_hash_object_returns_fewer_digests_than_files() {
    run(async {
        let root = temp_dir();
        let wt = WorktreeRepo::new(root.path(), "feat/shorthash");
        let w = wt.worktree.to_str().unwrap();
        fs::write(wt.worktree.join(".env"), "API=CANARY_SHORT_HASH\n").unwrap();
        git(w, &["add", ".env"]);
        git(w, &["commit", "--quiet", "-m", "secret"]);
        git(w, &["push", "--quiet", "origin", "HEAD:main"]);
        fs::write(wt.worktree.join("a.txt"), "normal\n").unwrap();
        fs::write(wt.worktree.join("z.txt"), "API=CANARY_SHORT_HASH\n").unwrap();

        let wrap = root.path().join("git-short-hash");
        fs::write(
            &wrap,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = hash-object ]; then {} \"$@\" | head -n 1; exit 0; fi; done\nexec {} \"$@\"\n",
                git_path(),
                git_path()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap, fs::Permissions::from_mode(0o755)).unwrap();

        let setup = daemon_setup_with_git(root.path(), &wt.repo, wrap.to_str().unwrap(), "");
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = daemon.socket_path.clone();
        let db = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        let epoch = db.journal_epoch().unwrap();
        insert_thread(
            &db,
            "t-shorthash",
            Some(&wt.repo),
            &wt.worktree,
            Some(("feat/shorthash", "origin/main")),
            ThreadKind::Thread,
            ThreadState::Working,
        );
        let r = call(
            &socket,
            json!({"method": "desktop-agent-change", "params": {"epoch": epoch, "thread": "t-shorthash"}}),
        )
        .await;
        assert_eq!(r["result"]["state"], "ok", "{r}");
        assert_eq!(r["result"]["partial"], true, "{r}");
        assert!(
            !r.to_string().contains("CANARY_SHORT_HASH"),
            "short hash-object output leaked secret: {r}"
        );
        for file in r["result"]["files"].as_array().unwrap() {
            assert!(file["patch"].is_null(), "{file}");
            assert_eq!(file["partial"], true, "{file}");
        }
        daemon.stop().await.unwrap();
    });
}
