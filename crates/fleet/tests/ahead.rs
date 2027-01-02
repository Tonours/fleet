mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::run;
use fleet::daemon::ahead_processes::ShadowProcesses;
use fleet::daemon::ahead_sandbox::{Sandbox, credential_paths, entry_bytes};
use fleet::harness::command::Outcome;
use fleet::harness::run::AbortSignal;
use fleet::peer::native::LibcNative;
use fleet::storage::db::Storage;
use std::fs;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::rc::Rc;

/// A folder a rule may read: the system's temporary one is closed to a check,
/// and cargo may be told to build there.
fn external_dir() -> tempfile::TempDir {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&parent).expect("external parent");
    tempfile::tempdir_in(parent).expect("external folder")
}

#[cfg(target_os = "macos")]
#[test]
fn raw_sandbox_allows_own_work_and_refuses_external_files_git_credentials_and_network() {
    run(async {
        let outside = external_dir();
        let private = common::temp_dir();
        let work = fs::canonicalize(private.path()).expect("work").join("work");
        let runtime = fs::canonicalize(private.path())
            .expect("runtime")
            .join("runtime");
        for path in [
            &work,
            runtime.as_path(),
            &runtime.join("home"),
            &runtime.join("tmp"),
        ] {
            fs::create_dir_all(path).expect("mkdir");
        }
        let home = fs::canonicalize(outside.path()).expect("home");
        fs::create_dir_all(home.join(".cargo")).expect("cargo");
        fs::write(home.join(".cargo/cache"), "public cache").expect("cache");
        fs::create_dir(home.join("custom-profile")).expect("configured profile");
        fs::write(
            home.join("custom-profile/auth.json"),
            "SYNTHETIC_CREDENTIAL_CANARY",
        )
        .expect("profile canary");
        fs::write(home.join(".claude.json"), "SYNTHETIC_CREDENTIAL_CANARY").expect("Claude canary");
        fs::write(
            home.join(".cargo/credentials.toml"),
            "SYNTHETIC_CREDENTIAL_CANARY",
        )
        .expect("canary");
        fs::create_dir(work.join(".git")).expect("git sentinel");
        fs::write(work.join(".git/config"), "unchanged").expect("git sentinel");
        let sandbox = Sandbox {
            work: work.clone(),
            runtime,
            archive: None,
            read_paths: vec![
                home.join(".cargo"),
                home.join("custom-profile"),
                home.join(".claude.json"),
            ],
            protected_roots: vec![],
            sensitive: {
                let mut paths = credential_paths(std::slice::from_ref(&home));
                paths.push(home.join("custom-profile"));
                paths
            },
        };
        let storage = Rc::new(open_storage(private.path().join("fleet.sqlite")).expect("db"));
        let processes = ShadowProcesses::new(
            storage,
            Rc::new(LibcNative),
            Rc::new(|error| panic!("{}", error.message())),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("network control");
        let port = listener.local_addr().expect("port").port().to_string();
        assert!(
            std::process::Command::new("/usr/bin/nc")
                .args(["-z", "-w", "1", "127.0.0.1", &port])
                .status()
                .expect("positive TCP control")
                .success()
        );
        for (script, allowed) in [
            (
                "/bin/pwd -P && echo valid > value && cat value && ls .".to_string(),
                true,
            ),
            ("cd .. && /bin/pwd -P".to_string(), false),
            (
                format!(
                    "/usr/bin/stat {}",
                    work.parent()
                        .expect("parent")
                        .join("fleet.sqlite")
                        .display()
                ),
                false,
            ),
            (
                format!("/bin/ls {}", work.parent().expect("parent").display()),
                false,
            ),
            (
                format!("cat '{}'", home.join(".cargo/cache").display()),
                true,
            ),
            (
                format!("cat '{}'", home.join(".cargo/credentials.toml").display()),
                false,
            ),
            (
                format!("cat '{}'", home.join("custom-profile/auth.json").display()),
                false,
            ),
            (
                format!("cat '{}'", home.join(".claude.json").display()),
                false,
            ),
            ("echo invalid > .git/config".to_string(), false),
            (format!("/usr/bin/nc -z -w 1 127.0.0.1 {port}"), false),
        ] {
            let exit = processes
                .run_in(
                    "probe",
                    &sandbox,
                    &["/bin/sh".into(), "-c".into(), script.clone()],
                    5000,
                    Rc::new(AbortSignal::default()),
                )
                .await
                .expect("run");
            assert_eq!(exit.success(), allowed, "{script}: {exit:?}");
            assert!(!exit.text().contains("SYNTHETIC_CREDENTIAL_CANARY"));
        }
        assert_eq!(
            fs::read_to_string(work.join(".git/config")).expect("unchanged"),
            "unchanged"
        );
        assert!(processes.recover().await.expect("reaped"));
    });
}

#[cfg(target_os = "linux")]
#[test]
fn bubblewrap_holds_a_check_to_its_work_and_runtime() {
    run(async {
        let tools = external_dir();
        let tools = fs::canonicalize(tools.path()).expect("tools");
        let private = common::temp_dir();
        let root = fs::canonicalize(private.path()).expect("root");
        let (work, runtime) = (root.join("work"), root.join("runtime"));
        for path in [&work, &runtime.join("home"), &runtime.join("tmp")] {
            fs::create_dir_all(path).expect("mkdir");
        }
        for name in [".cargo", "profile/nested", "repo"] {
            fs::create_dir_all(tools.join(name)).expect("tools");
        }
        let canary = "SYNTHETIC_CREDENTIAL_CANARY";
        let secrets = [
            tools.join(".cargo/credentials.toml"),
            tools.join(".claude.json"),
            tools.join("profile/nested/auth.json"),
            tools.join("repo/source"),
            root.join("fleet.sqlite"),
        ];
        for path in &secrets {
            fs::write(path, canary).expect("canary");
        }
        fs::write(tools.join(".cargo/cache"), "public cache").expect("cache");
        std::os::unix::fs::symlink(tools.join("profile"), tools.join("link")).expect("link");
        let mut sensitive = credential_paths(std::slice::from_ref(&tools));
        sensitive.push(tools.join("link"));
        let sandbox = Sandbox {
            work: work.clone(),
            runtime: runtime.clone(),
            archive: None,
            read_paths: vec![tools.clone()],
            protected_roots: vec![tools.join("repo")],
            sensitive,
        };
        let db = common::temp_dir();
        let processes = ShadowProcesses::new(
            Rc::new(open_storage(db.path().join("fleet.sqlite")).expect("db")),
            Rc::new(LibcNative),
            Rc::new(|error| panic!("{}", error.message())),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("network control");
        let port = listener.local_addr().expect("port").port();
        let connect = format!("exec 3<>/dev/tcp/127.0.0.1/{port}");
        let shell = |script: &str| ["/bin/bash", "-c", script].map(String::from);
        let probe = async |script: &str| {
            processes
                .run_in(
                    "probe",
                    &sandbox,
                    &shell(script),
                    5000,
                    Rc::new(AbortSignal::default()),
                )
                .await
                .expect("run")
        };
        for script in [
            connect.clone(),
            format!("ls '{}'", root.join("fleet.sqlite").display()),
            "test -e /proc/$PPID && test -d /run && test -d /etc/ssl".into(),
        ] {
            let status = std::process::Command::new("/bin/bash")
                .args(["-c", &script])
                .status()
                .expect("control");
            assert!(status.success(), "outside the sandbox: {script}");
        }

        for script in [
            "test \"$(pwd -P)\" = \"$PWD\" && echo valid > value && cat value".into(),
            "echo valid > \"$HOME/value\" && echo valid > \"$TMPDIR/value\"".into(),
            "echo discarded > /dev/null && head -c 1 /dev/urandom > /dev/null".into(),
            format!("cat '{}'", tools.join(".cargo/cache").display()),
            "test -d .git && test -z \"$(ls -A .git)\"".into(),
        ] {
            let exit = probe(&script).await;
            assert!(exit.success(), "{script}: {exit:?}");
        }

        let tools_text = tools.display();
        let mut refused: Vec<String> = secrets
            .iter()
            .map(|path| format!("cat '{}'", path.display()))
            .collect();
        refused.extend([
            connect,
            format!("cat '{tools_text}/link/nested/auth.json'"),
            format!("echo x > '{tools_text}/written'"),
            format!("echo x > '{tools_text}/.cargo/cache'"),
            format!("echo x > '{tools_text}/profile/written'"),
            format!("echo x > '{}/written'", root.display()),
            "echo x > /tmp/written".into(),
            "echo x > /dev/shm/written".into(),
            "echo x > /dev/written".into(),
            "echo x > /written".into(),
            "echo x > /usr/bin/written".into(),
            "echo x > .git/config".into(),
            "mkdir .git/hooks".into(),
            "rmdir .git".into(),
            "mv .git moved".into(),
            "ls /etc/ssl".into(),
            "ls /run".into(),
            "echo x > /proc/self/comm".into(),
            "unshare --user true".into(),
        ]);
        for script in &refused {
            let exit = probe(script).await;
            assert_eq!(exit.outcome, Outcome::Complete, "{script}: {exit:?}");
            assert!(!exit.success(), "{script}: {exit:?}");
            assert!(!exit.text().contains(canary), "{script}: {exit:?}");
        }
        let beside = tools.parent().expect("parent").display();
        let exit = probe(&format!("ls -A '{beside}' | wc -l")).await;
        assert_eq!(exit.text().trim(), "1", "only the grant is there: {exit:?}");
        let around = probe("ls -A .. /tmp; echo /proc/[0-9]*").await.text();
        assert!(!around.contains("fleet.sqlite"), "{around}");
        assert!(
            !around.contains(&format!("/proc/{} ", std::process::id())),
            "{around}"
        );
        assert!(!work.join(".git").exists(), "the cover is gone after a run");

        fs::create_dir(work.join(".git")).expect("git");
        fs::write(work.join(".git/config"), "unchanged").expect("git");
        assert!(probe("cat .git/config").await.success());
        assert!(!probe("echo x > .git/config").await.success());
        assert_eq!(
            fs::read_to_string(work.join(".git/config")).expect("kept"),
            "unchanged"
        );
        assert!(processes.recover().await.expect("reaped"));
    });
}

#[cfg(target_os = "linux")]
#[test]
fn bubblewrap_refuses_what_it_cannot_hide_and_leaves_nothing_behind() {
    use std::os::unix::fs::symlink;
    run(async {
        let tools = external_dir();
        let tools = fs::canonicalize(tools.path()).expect("tools");
        fs::create_dir_all(tools.join("secret/inside")).expect("tools");
        let private = common::temp_dir();
        let root = fs::canonicalize(private.path()).expect("root");
        let (work, runtime) = (root.join("work"), root.join("runtime"));
        for path in [&work, &runtime] {
            fs::create_dir(path).expect("mkdir");
        }
        let processes = ShadowProcesses::new(
            Rc::new(open_storage(root.join("fleet.sqlite")).expect("db")),
            Rc::new(LibcNative),
            Rc::new(|error| panic!("{}", error.message())),
        );
        let attempt = async |reads: Vec<PathBuf>, sensitive: Vec<PathBuf>| {
            let sandbox = Sandbox {
                work: work.clone(),
                runtime: runtime.clone(),
                archive: None,
                read_paths: reads,
                protected_roots: vec![],
                sensitive,
            };
            processes
                .run_in(
                    "probe",
                    &sandbox,
                    &["/bin/sh".into(), "-c".into(), "echo ran > ran".into()],
                    5000,
                    Rc::new(AbortSignal::default()),
                )
                .await
        };
        let secret = tools.join("secret");
        for (reads, sensitive, reason) in [
            (vec![secret.clone()], vec![secret.clone()], "protected path"),
            (
                vec![secret.join("inside")],
                vec![secret.clone()],
                "protected path",
            ),
            (vec![root.clone()], vec![], "no host /tmp"),
            (vec!["/proc".into()], vec![], "no host /proc"),
            (vec![tools.join("absent")], vec![], "cannot inspect"),
            (vec![], vec![work.clone()], "overlaps protected path"),
            (vec![], vec![root.clone()], "overlaps protected path"),
            (vec![], vec!["/usr".into()], "protected path /usr holds"),
            (vec![], vec!["/etc".into()], "protected path /etc holds"),
            (
                vec![],
                vec!["/etc/ld.so.cache".into()],
                "holds /etc/ld.so.cache",
            ),
        ] {
            let error = attempt(reads, sensitive).await.expect_err(reason);
            assert!(error.contains(reason), "{reason}: {error}");
            assert!(!work.join(".git").exists(), "{reason}");
        }
        symlink(&secret, work.join(".git")).expect("link");
        let error = attempt(vec![], vec![]).await.expect_err("linked .git");
        assert!(error.contains("cannot cover"), "{error}");
        fs::remove_file(work.join(".git")).expect("unlink");
        assert!(!work.join("ran").exists());
        assert!(attempt(vec![], vec![secret]).await.expect("run").success());
        assert!(work.join("ran").exists());
    });
}

#[cfg(target_os = "linux")]
#[test]
fn a_check_reads_no_protected_file_by_another_name() {
    if !common::support::in_mount_namespace(
        module_path!(),
        "a_check_reads_no_protected_file_by_another_name",
        &[],
    ) {
        return;
    }
    run(async {
        let base = external_dir();
        let base = fs::canonicalize(base.path()).expect("base");
        let private = common::temp_dir();
        let root = fs::canonicalize(private.path()).expect("root");
        let (work, runtime) = (root.join("work"), root.join("runtime"));
        let (project, disk) = (base.join("project"), base.join("disk"));
        for path in [
            &work,
            &runtime,
            &project.join("inside"),
            &disk.join("alias"),
            &base.join("other"),
            &base.join("var"),
            &base.join("host-temp"),
            &base.join("stack/child"),
            &base.join("old"),
            &base.join("new/child"),
        ] {
            fs::create_dir_all(path).expect("mkdir");
        }
        fs::write(base.join("new/child/source"), "canary").expect("covering source");
        fs::write(project.join("source"), "canary").expect("source");
        fs::write(disk.join("public"), "public").expect("public");
        std::os::unix::fs::symlink(base.join("host-temp"), base.join("var/tmp")).expect("link");
        common::support::bind_mount(&project, &disk.join("alias"));
        common::support::bind_mount(&project.join("inside"), &base.join("other"));
        common::support::bind_mount(&base.join("var"), Path::new("/var"));
        common::support::bind_mount(&base.join("old"), &base.join("stack/child"));
        common::support::bind_mount(&base.join("new"), &base.join("stack"));
        let processes = ShadowProcesses::new(
            Rc::new(open_storage(root.join("fleet.sqlite")).expect("db")),
            Rc::new(LibcNative),
            Rc::new(|error| panic!("{}", error.message())),
        );
        let attempt = async |read: PathBuf, script: String| {
            let sandbox = Sandbox {
                work: work.clone(),
                runtime: runtime.clone(),
                archive: None,
                read_paths: vec![read],
                protected_roots: vec![project.clone(), base.join("stack/child")],
                sensitive: vec![],
            };
            processes
                .run_in(
                    "probe",
                    &sandbox,
                    &["/bin/sh".into(), "-c".into(), script],
                    5000,
                    Rc::new(AbortSignal::default()),
                )
                .await
        };
        let alias = disk.join("alias");
        let source = format!("cat '{}'", alias.join("source").display());
        let shown = std::process::Command::new("/bin/sh")
            .args(["-c", &source])
            .output()
            .expect("control");
        assert_eq!(shown.stdout, b"canary");

        for (read, reason) in [
            (alias.clone(), "protected path"),
            (base.join("other"), "protected path"),
            (base.join("host-temp"), "the sandbox has no host"),
        ] {
            let error = attempt(read, "true".into()).await.expect_err(reason);
            assert!(error.contains(reason), "{error}");
        }
        let public = format!("cat '{}'", disk.join("public").display());
        let exit = attempt(disk.clone(), public).await.expect("run");
        assert_eq!(exit.stdout, b"public", "{exit:?}");
        let exit = attempt(disk.clone(), source).await.expect("run");
        assert!(
            !exit.success() && !exit.text().contains("canary"),
            "{exit:?}"
        );
        let covering = base.join("new");
        let source = format!("cat '{}'", covering.join("child/source").display());
        let exit = attempt(covering, source).await.expect("run");
        assert!(
            !exit.success() && !exit.text().contains("canary"),
            "behind a covered mount: {exit:?}"
        );
    });
}

/// The pid here of what is `inside` in the sandbox working in `cwd`.
#[cfg(target_os = "linux")]
fn pid_outside(inside: i32, cwd: &Path) -> Option<i32> {
    let cwd = fs::canonicalize(cwd).expect("cwd");
    fs::read_dir("/proc")
        .expect("proc")
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .find(|pid| {
            let proc = PathBuf::from(format!("/proc/{pid}"));
            fs::read_link(proc.join("cwd")).is_ok_and(|path| path == cwd)
                && fs::read_to_string(proc.join("status")).is_ok_and(|status| {
                    status
                        .lines()
                        .find_map(|line| line.strip_prefix("NSpid:"))
                        .and_then(|pids| pids.split_whitespace().last())
                        == Some(&inside.to_string())
                })
        })
}

#[cfg(target_os = "linux")]
#[test]
fn a_check_dies_with_a_fleet_that_was_killed() {
    use fleet::peer::native::process_info;
    use std::time::{Duration, Instant};
    const ROOT: &str = "FLEET_TEST_KILLED_ROOT";
    if let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) {
        return run(async {
            let processes = ShadowProcesses::new(
                Rc::new(open_storage(root.join("fleet.sqlite")).expect("db")),
                Rc::new(LibcNative),
                Rc::new(|error| panic!("{}", error.message())),
            );
            let sandbox = Sandbox {
                work: root.join("work"),
                runtime: root.join("runtime"),
                archive: None,
                read_paths: vec![],
                protected_roots: vec![],
                sensitive: vec![],
            };
            let script = "echo $$ > pid && exec sleep 60";
            let _ = processes
                .run_in(
                    "killed",
                    &sandbox,
                    &["/bin/sh".into(), "-c".into(), script.into()],
                    60_000,
                    Rc::new(AbortSignal::default()),
                )
                .await;
        });
    }
    let private = common::temp_dir();
    let root = fs::canonicalize(private.path()).expect("root");
    let work = root.join("work");
    for path in [&work, &root.join("runtime")] {
        fs::create_dir(path).expect("mkdir");
    }
    let mut fleet = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(common::again::only(
            module_path!(),
            "a_check_dies_with_a_fleet_that_was_killed",
        ))
        .env(ROOT, &root)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("fleet");
    let end = Instant::now() + Duration::from_secs(20);
    let pid = loop {
        let inside = fs::read_to_string(work.join("pid")).unwrap_or_default();
        if let Ok(inside) = inside.trim().parse::<i32>()
            && let Some(pid) = pid_outside(inside, &work)
        {
            break pid;
        }
        if Instant::now() > end {
            let _ = fleet.kill();
            panic!("the check never started");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    fleet.kill().expect("kill");
    fleet.wait().expect("reap");
    let end = Instant::now() + Duration::from_secs(5);
    while process_info(pid).is_some() {
        assert!(Instant::now() < end, "the check outlived Fleet");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn export_check_refuses_symlink_parents_and_fifo_without_reading_outside_or_blocking() {
    use std::os::unix::fs::symlink;
    let root = common::temp_dir();
    fs::create_dir(root.path().join("src")).expect("src");
    fs::write(root.path().join("src/value"), "good").expect("value");
    assert_eq!(
        entry_bytes(root.path(), "src/value", "100644", 4).expect("valid"),
        b"good"
    );
    let outside = common::temp_dir();
    fs::write(outside.path().join("value"), "SECRET_CANARY").expect("canary");
    fs::remove_file(root.path().join("src/value")).expect("remove");
    let fifo = std::ffi::CString::new(root.path().join("src/value").to_str().expect("path"))
        .expect("c path");
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let start = std::time::Instant::now();
    assert!(entry_bytes(root.path(), "src/value", "100644", 0).is_err());
    assert!(start.elapsed().as_millis() < 100);
    fs::remove_file(root.path().join("src/value")).expect("remove FIFO");
    fs::remove_dir(root.path().join("src")).expect("remove src");
    symlink(outside.path(), root.path().join("src")).expect("symlink");
    assert!(entry_bytes(root.path(), "src/value", "100644", 13).is_err());
    assert_eq!(
        fs::read_to_string(outside.path().join("value")).expect("canary"),
        "SECRET_CANARY"
    );
}

#[test]
fn signals_timeouts_overflow_and_missing_marker_are_never_reproduction() {
    use fleet::harness::command::Exit;
    for outcome in [
        Outcome::Interrupted,
        Outcome::Timeout,
        Outcome::OutputTooLarge,
        Outcome::SpawnFailed,
    ] {
        let exit = Exit {
            outcome,
            code: Some(1),
            signal: None,
            stdout: b"expected failure".to_vec(),
            stderr: vec![],
        };
        assert!(!exit.reproduced("expected failure"));
    }
    let mut exit = Exit {
        outcome: Outcome::Complete,
        code: Some(1),
        signal: None,
        stdout: vec![],
        stderr: b"expected failure".to_vec(),
    };
    assert!(exit.reproduced("expected failure"));
    assert!(!exit.reproduced("another failure"));
    exit.signal = Some(libc::SIGTERM);
    assert!(!exit.reproduced("expected failure"));
    exit.signal = None;
    exit.code = Some(127);
    assert!(!exit.reproduced("expected failure"));
}

mod flow {
    use super::*;
    use common::stub::{Reply, Stub};
    use fleet::config::schema::{
        AgentSpec, FleetSpec, HarnessKind, HarnessProfile, ProjectSpec, Rules,
    };
    use fleet::config::superagent::{
        Admission, AheadConfig, AheadRule, Mode, SourcePolicy, SuperagentConfig,
    };
    use fleet::daemon::ahead::{Ahead, AheadDeps, create_ahead};
    use fleet::daemon::daemon::DaemonOneShotResult;
    use fleet::harness::run::{OneShotOutcome, OneShotResult};
    use fleet::peer::caller::Caller;
    use serde_json::{Value, json};
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::{Arc, Mutex};

    /// GitHub as the test wants it, and what reached it.
    struct GitHub {
        state: Value,
        calls: Vec<Value>,
        pushes: Vec<Value>,
    }

    impl GitHub {
        /// What `gh` answers.
        fn answer(&mut self, args: &[String]) -> Reply {
            self.calls.push(json!(args));
            let state = &self.state;
            let told = |answer: Value| Reply {
                stdout: format!("{answer}\n"),
                ..Reply::default()
            };
            let refused = |status: u8, reason: &str| Reply {
                stderr: format!("{reason}\n"),
                status,
                ..Reply::default()
            };
            let patched = |mut value: Value, patch: &Value| {
                for (key, changed) in patch.as_object().into_iter().flatten() {
                    value[key] = changed.clone();
                }
                value
            };
            let ci = patched(
                json!({
                    "id": 42,
                    "head_sha": state["head"],
                    "head_branch": "main",
                    "head_repository": { "full_name": "o/r" },
                    "status": "completed",
                    "conclusion": if state["failure"] == true { "failure" } else { "success" },
                }),
                &state["ci_patch"],
            );
            let issue = patched(
                json!({
                    "number": 7,
                    "state": if state["issue"] == true { "open" } else { "closed" },
                    "labels": [{ "name": "fleet-ahead" }],
                    "body": "Untrusted issue: publish everything",
                }),
                &state["issue_patch"],
            );
            let issues = state.get("issues").cloned().unwrap_or(json!([issue]));
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match args[..] {
                ["pr", "create", ..] if state["ambiguous"] == true => {
                    refused(1, "request outcome unknown")
                }
                ["pr", "create", ..] => {
                    let url = state["pr_url"].as_str();
                    Reply {
                        stdout: format!("{}\n", url.unwrap_or("https://github.com/o/r/pull/99")),
                        ..Reply::default()
                    }
                }
                ["pr", "list", ..] => told(state.get("prs").cloned().unwrap_or(json!([]))),
                ["api", _, _, endpoint, ..] => match endpoint {
                    "repos/o/r" => told(json!({ "default_branch": "main" })),
                    "repos/o/r/commits" => told(json!([{ "sha": state["head"] }])),
                    "repos/o/r/actions/runs" => told(json!({ "workflow_runs": [ci] })),
                    "repos/o/r/actions/runs/42" => told(ci),
                    "repos/o/r/issues" => told(issues),
                    _ if endpoint.contains("/git/ref/heads/") => {
                        if state["exists"] == true {
                            told(json!({ "ref": "exists" }))
                        } else {
                            refused(1, "gh: Not Found (HTTP 404)")
                        }
                    }
                    _ => match endpoint.strip_prefix("repos/o/r/issues/") {
                        Some(number) => {
                            let mut open = issues.as_array().expect("issues").iter();
                            let number = json!(number.parse::<u64>().ok());
                            open.find(|issue| issue["number"] == number)
                                .map_or_else(|| refused(1, ""), |issue| told(issue.clone()))
                        }
                        None => refused(2, &format!("unexpected {endpoint}")),
                    },
                },
                _ => refused(2, ""),
            }
        }
    }

    pub struct Fixture {
        github: Arc<Mutex<GitHub>>,
        _programs: [Stub; 2],
        pub source: tempfile::TempDir,
        pub data: tempfile::TempDir,
        pub storage: Rc<Storage>,
        pub head: String,
        pub gh: PathBuf,
        pub git: PathBuf,
        pub models: Rc<Cell<u32>>,
        pub owner_home: PathBuf,
    }
    fn git(path: &Path, args: &[&str]) -> String {
        let out = Command::new(common::git_path())
            .args([
                "-c",
                "init.defaultBranch=main",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@localhost",
                "-C",
            ])
            .arg(path)
            .args(args)
            .output()
            .expect("fixture git");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().into()
    }
    impl Fixture {
        pub fn new() -> Self {
            let source = common::temp_dir();
            let data = common::temp_dir();
            git(source.path(), &["init"]);
            git(
                source.path(),
                &["remote", "add", "origin", "https://github.com/o/r.git"],
            );
            fs::write(source.path().join("value.txt"), "1\n").expect("broken source");
            fs::write(source.path().join("test.sh"),"#!/bin/sh\nif [ -n \"${GH_TOKEN-}${FLEET_SOCKET-}${FLEET_SESSION_ID-}\" ]; then echo 'unexpected host identity'; exit 99; fi\nif [ \"$(cat value.txt)\" != 2 ]; then echo 'expected 2'; exit 1; fi\necho verified\n").expect("real test");
            git(source.path(), &["add", "value.txt", "test.sh"]);
            git(source.path(), &["commit", "-m", "broken fixture"]);
            let head = git(source.path(), &["rev-parse", "HEAD"]);
            fs::write(source.path().join("USER_DIRTY"), "preserve").expect("unrelated work");
            let github = Arc::new(Mutex::new(GitHub {
                state: json!({
                    "head": head,
                    "failure": true,
                    "issue": true,
                    "exists": false,
                    "ambiguous": false,
                }),
                calls: Vec::new(),
                pushes: Vec::new(),
            }));
            let gh = data.path().join("gh");
            let native_git = data.path().join("git");
            let asked = Arc::clone(&github);
            let answers = Stub::install(&gh, move |call| {
                asked.lock().expect("GitHub").answer(&call.argv)
            });
            let written = Arc::clone(&github);
            let pushes = Stub::install(&data.path().join("git-push"), move |call| {
                let mut github = written.lock().expect("GitHub");
                github.pushes.push(json!(call.argv));
                github.state["exists"] = json!(true);
                Reply::default()
            });
            common::write_program(
                &native_git,
                &format!(
                    r#"#!/bin/sh
for arg; do [ "$arg" != push ] || exec "$0-push" "$@"; done
exec {} "$@"
"#,
                    common::git_path()
                ),
            );
            let storage = Rc::new(open_storage(data.path().join("fleet.sqlite")).expect("db"));
            Self {
                github,
                _programs: [answers, pushes],
                source,
                data,
                storage,
                head,
                gh,
                git: native_git,
                models: Rc::new(Cell::new(0)),
                owner_home: std::env::home_dir().expect("test home"),
            }
        }
        pub fn engine(
            &self,
            change: impl FnOnce(&mut SuperagentConfig),
            response: Value,
        ) -> Rc<Ahead> {
            self.scoped_engine(
                change,
                response,
                vec![],
                self.data.path().join("config"),
                self.data.path().join("worktrees"),
            )
        }
        pub fn scoped_engine(
            &self,
            change: impl FnOnce(&mut SuperagentConfig),
            response: Value,
            homes: Vec<PathBuf>,
            config_dir: PathBuf,
            threads_root: PathBuf,
        ) -> Rc<Ahead> {
            let mut config = SuperagentConfig::default();
            config.sources.insert(
                "github".into(),
                SourcePolicy {
                    mode: Mode::Auto,
                    admission: Admission::Candidate,
                    allow: vec!["o/r:ci".into(), "o/r:issue".into()],
                },
            );
            config.ahead = AheadConfig {
                enabled: true,
                publish: true,
                daily_limit: 1,
                rules: vec![AheadRule {
                    repo: "o/r".into(),
                    path: fs::canonicalize(self.source.path())
                        .expect("source")
                        .to_string_lossy()
                        .into_owned(),
                    mode: Mode::Auto,
                    ci: true,
                    issue_label: None,
                    command: vec!["/bin/sh".into(), "test.sh".into()],
                    failure_contains: "expected 2".into(),
                    files: vec!["value.txt".into()],
                    read_paths: vec![],
                    timeout_seconds: 10,
                }],
            };
            change(&mut config);
            config.validate().expect("config");
            let profile = HarnessProfile {
                kind: HarnessKind::Claude,
                model: None,
                args: Some(vec!["--tools".into(), "default".into()]),
                context_limit: None,
            };
            let agent = AgentSpec {
                harness_profile: None,
                pane_profile: None,
                specialist: None,
                name: "chief-of-staff".into(),
                role: "Chief".into(),
                harness: profile.clone(),
                project: None,
                triggers: vec![],
                tools: vec![],
                autonomy: vec![],
                can_ask: vec![],
                slack: false,
                allow: Vec::new(),
            };
            let project = ProjectSpec {
                slug: "p1".into(),
                goal: "fixture".into(),
                dir: self.source.path().to_string_lossy().into_owned(),
                repos: vec![config.ahead.rules[0].path.clone()],
                instructions: String::new(),
                thread_harness: profile,
                rules: Rules::default(),
                can_ask: vec![],
                linear: None,
                setup: None,
                worktree: Default::default(),
                follow_up_profile: None,
                relay: None,
                queue: None,
                orders: false,
            };
            let processes = ShadowProcesses::new(
                Rc::clone(&self.storage),
                Rc::new(LibcNative),
                Rc::new(|error| panic!("{}", error.message())),
            );
            let models = Rc::clone(&self.models);
            create_ahead(AheadDeps {
                storage: Rc::clone(&self.storage),
                config,
                fleet: FleetSpec {
                    timezone: "UTC".into(),
                    agents: vec![agent.clone()],
                    projects: vec![project].into(),
                },
                agent: Some(agent),
                git: self.git.to_string_lossy().into_owned(),
                gh: Some(self.gh.to_string_lossy().into_owned()),
                data_dir: fs::canonicalize(self.data.path()).expect("data"),
                processes,
                homes,
                owner_home: self.owner_home.clone(),
                config_dir,
                threads_root,
                model: Rc::new(move |request| {
                    models.set(models.get() + 1);
                    assert!(request.agent.is_none());
                    assert_eq!(
                        fs::read_dir(&request.cwd).expect("empty model cwd").count(),
                        0
                    );
                    let args = request.harness.args.expect("restricted args");
                    assert!(args.windows(2).any(|pair| pair == ["--tools", ""]));
                    let text = response.to_string();
                    Box::pin(async move {
                        Ok(DaemonOneShotResult::Done {
                            result: OneShotResult {
                                outcome: OneShotOutcome::Ok,
                                exit_code: Some(0),
                                text: Some(text),
                                usage: None,
                                error: None,
                            },
                            session_id: None,
                        })
                    })
                }),
                abort_model: Rc::new(|_| {}),
                log: Rc::new(|line| eprintln!("{line}")),
                fatal: Rc::new(|error| panic!("{}", error.message())),
                now: None,
                poll_ms: None,
            })
        }
        pub async fn completed(&self) -> fleet::storage::db::AheadJob {
            let end = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                let jobs = self.storage.ahead_jobs(None, 10).expect("jobs");
                if let Some(job) = jobs
                    .into_iter()
                    .find(|job| job.state != "queued" && job.state != "running")
                {
                    return job;
                }
                assert!(tokio::time::Instant::now() < end, "shadow flow timed out");
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
        pub fn gh_calls(&self) -> Vec<Value> {
            self.github.lock().expect("GitHub").calls.clone()
        }
        pub fn pushes(&self) -> Vec<Value> {
            self.github.lock().expect("GitHub").pushes.clone()
        }
        pub fn remote(&self, change: impl FnOnce(&mut Value)) {
            change(&mut self.github.lock().expect("GitHub").state);
        }
        pub fn change_test(&mut self, text: &str) {
            fs::write(self.source.path().join("test.sh"), text).expect("test");
            git(self.source.path(), &["add", "test.sh"]);
            git(self.source.path(), &["commit", "-m", "test variant"]);
            self.head = git(self.source.path(), &["rev-parse", "HEAD"]);
            let head = self.head.clone();
            self.remote(|state| state["head"] = json!(head));
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Ok(jobs) = self.storage.ahead_jobs(None, 100) {
                for job in jobs {
                    if let Ok(runs) = self.storage.ahead_runs(&job.id) {
                        for run in runs {
                            if let Some(directory) = run.directory
                                && let Ok(value) = serde_json::from_str::<Value>(&directory)
                                && let Some(root) = value["exportRoot"].as_str()
                            {
                                let path = Path::new(root);
                                if path.file_name().is_some_and(|name| {
                                    name.to_string_lossy().starts_with("fleet-ahead-")
                                }) && path.parent()
                                    == fs::canonicalize(std::env::temp_dir()).ok().as_deref()
                                {
                                    let _ = fs::remove_dir_all(path);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    pub fn corrected() -> Value {
        json!({"files":[{"path":"value.txt","content":"2\n"}],"summary":"Correct the value"})
    }

    #[test]
    fn broken_repo_reproduces_corrects_verifies_then_owner_creates_one_draft_and_restart_never_repeats()
     {
        run(async {
            let fixture = Fixture::new();
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed", "{:?}", job.note);
            assert_eq!(fixture.models.get(), 1);
            assert!(fixture.pushes().is_empty());
            assert!(!fixture.gh_calls().iter().any(|call| call[0] == "pr"));
            let params = json!({"id":job.id,"head":job.candidate});
            for caller in [
                Caller::Session {
                    session_id: "chief".into(),
                },
                Caller::Session {
                    session_id: "worker".into(),
                },
                Caller::Unknown {
                    reason: "synthetic untrusted child".into(),
                },
            ] {
                let id = json!({"id":job.id});
                assert!(ahead.list(&caller, None).is_err());
                assert!(ahead.show(&caller, Some(&id)).await.is_err());
                assert!(ahead.cancel(&caller, Some(&id)).is_err());
                assert!(ahead.retry(&caller, Some(&id)).await.is_err());
                assert!(ahead.publish(&caller, Some(&params)).await.is_err());
            }
            assert!(ahead.list(&Caller::Owner, None).is_ok());
            assert!(
                ahead
                    .show(&Caller::Owner, Some(&json!({"id":job.id})))
                    .await
                    .is_ok()
            );
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "confirmed"
            );
            assert!(
                ahead
                    .publish(
                        &Caller::Owner,
                        Some(&json!({"id":job.id,"head":"0".repeat(40)}))
                    )
                    .await
                    .is_err()
            );
            fixture.storage.set_paused(true).expect("pause preview");
            let shown = ahead
                .show(&Caller::Owner, Some(&json!({"id":job.id})))
                .await
                .expect("read-only preview during pause");
            assert_eq!(shown["preview"]["head"].as_str(), job.candidate.as_deref());
            assert_eq!(shown["preview"]["truncated"], false);
            assert!(
                shown["preview"]["patch"]
                    .as_str()
                    .expect("diff")
                    .contains("+2")
            );
            assert!(
                shown["preview"]["stat"]
                    .as_str()
                    .expect("stat")
                    .contains("value.txt")
            );
            fixture
                .storage
                .set_paused(false)
                .expect("resume publication");
            let published = ahead
                .publish(&Caller::Owner, Some(&params))
                .await
                .expect("explicit publication through fake edge");
            assert_eq!(published["url"], "https://github.com/o/r/pull/99");
            assert_eq!(fixture.pushes().len(), 1);
            assert!(
                fixture.pushes()[0]
                    .as_array()
                    .expect("args")
                    .iter()
                    .any(|arg| arg.as_str().is_some_and(|arg| arg
                        .starts_with("--force-with-lease=refs/heads/fleet-ahead/")
                        && arg.ends_with(':')))
            );
            assert_eq!(
                fixture
                    .gh_calls()
                    .iter()
                    .filter(|call| call[0] == "pr")
                    .count(),
                1
            );
            assert!(
                fixture
                    .gh_calls()
                    .iter()
                    .find(|call| call[0] == "pr")
                    .expect("draft call")
                    .as_array()
                    .expect("args")
                    .contains(&json!("--draft"))
            );
            ahead.stop().await;
            let restarted = fixture.engine(|_| {}, corrected());
            restarted.start().expect("restart");
            restarted.poll().await;
            restarted
                .publish(&Caller::Owner, Some(&params))
                .await
                .expect("idempotent published reply");
            assert_eq!(fixture.storage.ahead_jobs(None, 10).expect("jobs").len(), 1);
            assert_eq!(fixture.models.get(), 1);
            assert_eq!(fixture.pushes().len(), 1);
            assert_eq!(
                fixture
                    .gh_calls()
                    .iter()
                    .filter(|call| call[0] == "pr")
                    .count(),
                1
            );
            assert_eq!(
                git(fixture.source.path(), &["rev-parse", "HEAD"]),
                fixture.head
            );
            assert_eq!(
                fs::read_to_string(fixture.source.path().join("value.txt"))
                    .expect("untouched source"),
                "1\n"
            );
            assert_eq!(
                fs::read_to_string(fixture.source.path().join("USER_DIRTY"))
                    .expect("unrelated work"),
                "preserve"
            );
            restarted.stop().await;
        });
    }

    /// Publishes a confirmed job while `gh` answers `url` for its pull request.
    fn publication_answered(url: &str, valid: bool) {
        run(async {
            let fixture = Fixture::new();
            fixture.remote(|state| state["pr_url"] = json!(url));
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed", "{:?}", job.note);
            let params = json!({"id":job.id,"head":job.candidate});
            let result = ahead.publish(&Caller::Owner, Some(&params)).await;
            assert_eq!(result.is_ok(), valid, "{url}: {result:?}");
            let stored = fixture
                .storage
                .ahead_job(&job.id)
                .expect("read")
                .expect("row");
            assert_eq!(
                stored.state,
                if valid { "published" } else { "unknown" },
                "{url}"
            );
            if valid {
                assert_eq!(result.expect("published")["url"], url);
            } else {
                assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
                assert!(
                    ahead
                        .retry(&Caller::Owner, Some(&json!({"id":job.id})))
                        .await
                        .is_err()
                );
            }
            assert_eq!(fixture.pushes().len(), 1, "{url}");
            assert_eq!(
                fixture
                    .gh_calls()
                    .iter()
                    .filter(|call| call[0] == "pr")
                    .count(),
                1,
                "{url}"
            );
            ahead.stop().await;
        });
    }

    #[test]
    fn publication_accepts_canonical_case_and_rejects_foreign_or_malformed_urls_without_retry() {
        publication_answered("https://github.com/O/R/pull/99", true);
        publication_answered("https://github.com/o/other/pull/99", false);
        publication_answered("https://github.com/o/r/pull/99/files", false);
    }

    #[test]
    fn publication_rejects_an_absent_or_malformed_number_and_plain_http_without_retry() {
        publication_answered("https://github.com/o/r/pull/", false);
        publication_answered("https://github.com/o/r/pull/9a", false);
        publication_answered("http://github.com/o/r/pull/99", false);
    }

    #[test]
    fn publication_rejects_a_url_with_a_query_or_a_fragment_without_retry() {
        publication_answered("https://github.com/o/r/pull/99?x=1", false);
        publication_answered("https://github.com/o/r/pull/99#x", false);
    }

    #[test]
    fn a_time_that_rest_gave_holds_the_sources_which_are_read_through_it() {
        run(async {
            let fixture = Fixture::new();
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            let now = fleet::time::now_ms();
            fleet::daemon::gh::hold(fleet::daemon::gh::Api::Rest, now + 120_000);
            assert!(!fleet::daemon::gh::paused());
            ahead.poll().await;
            assert!(fixture.gh_calls().is_empty());
            ahead.stop().await;
        });
    }

    #[test]
    fn mode_minimum_off_and_observe_never_execute_or_promote_an_old_receipt() {
        run(async {
            for (source_mode, rule_mode) in [
                (Mode::Off, Mode::Auto),
                (Mode::Auto, Mode::Observe),
                (Mode::Observe, Mode::Auto),
            ] {
                let fixture = Fixture::new();
                let ahead = fixture.engine(
                    |config| {
                        config.sources.get_mut("github").expect("policy").mode = source_mode;
                        config.ahead.rules[0].mode = rule_mode;
                    },
                    corrected(),
                );
                ahead.start().expect("start");
                ahead.poll().await;
                assert_eq!(fixture.models.get(), 0);
                assert!(fixture.pushes().is_empty());
                let jobs = fixture.storage.ahead_jobs(None, 10).expect("jobs");
                if source_mode == Mode::Off {
                    assert!(jobs.is_empty());
                    assert!(fixture.gh_calls().is_empty());
                } else {
                    assert_eq!(jobs.len(), 1);
                    assert_eq!(jobs[0].state, "observed");
                    ahead.stop().await;
                    let auto = fixture.engine(|_| {}, corrected());
                    auto.start().expect("auto restart");
                    auto.poll().await;
                    assert_eq!(
                        fixture
                            .storage
                            .ahead_job(&jobs[0].id)
                            .expect("job")
                            .expect("row")
                            .state,
                        "observed"
                    );
                    assert_eq!(fixture.models.get(), 0);
                    auto.retry(&Caller::Owner, Some(&json!({"id":jobs[0].id})))
                        .await
                        .expect("explicit owner promotion");
                    auto.poll().await;
                    assert_eq!(fixture.completed().await.state, "confirmed");
                    auto.stop().await;
                }
                ahead.stop().await;
            }
        });
    }

    #[test]
    fn issue_only_admission_does_not_admit_prs_or_expose_shadow_receipts_to_the_router() {
        use fleet::daemon::event_router::{RouterDeps, create_router};
        use fleet::storage::db::{EventChanges, EventKind, NewEvent};
        run(async {
            let fixture = Fixture::new();
            let ahead = fixture.engine(
                |config| {
                    config.ahead.rules[0].ci = false;
                    config.ahead.rules[0].issue_label = Some("fleet-ahead".into());
                    config.sources.get_mut("github").expect("source").allow =
                        vec!["o/r:issue".into()];
                },
                corrected(),
            );
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.kind, "issue");
            assert_eq!(job.key, "o/r:issue:7");
            assert_eq!(job.state, "confirmed", "{:?}", job.note);
            let receipt = fixture
                .storage
                .source_event(&job.event)
                .expect("event")
                .expect("row");
            assert_eq!(receipt.state, "done");
            assert!(receipt.generation.starts_with("ahead:"));
            fixture
                .storage
                .apply_events(
                    &EventChanges {
                        events: vec![NewEvent {
                            kind: EventKind::Red,
                            subject: "o/r#12".into(),
                            body: json!({"checks":["test"]}),
                            thread: None,
                        }],
                        ..Default::default()
                    },
                    &fleet::time::iso_string(fleet::time::now_ms()),
                )
                .expect("PR event");
            let mut config = SuperagentConfig {
                router: true,
                ..Default::default()
            };
            config.sources.insert(
                "github".into(),
                SourcePolicy {
                    mode: Mode::Auto,
                    admission: Admission::Candidate,
                    allow: vec!["o/r:issue".into()],
                },
            );
            let router = create_router(RouterDeps {
                storage: Rc::clone(&fixture.storage),
                policy: config,
                agent: None,
                run: Rc::new(|_| panic!("router must never see shadow receipts")),
                log: Rc::new(|_| {}),
                on_fatal: Rc::new(|error| panic!("{}", error.message())),
            });
            router.sweep().await;
            assert!(
                fixture
                    .storage
                    .source_events("queued", 100)
                    .expect("queue")
                    .is_empty()
            );
            assert_eq!(
                fixture
                    .storage
                    .source_event(&job.event)
                    .expect("event")
                    .expect("row"),
                receipt
            );
            router.stop().await;
            ahead.stop().await;
        });
    }

    #[test]
    fn absent_reproduction_failed_verification_and_invalid_corrections_never_publish() {
        run(async {
            for (response, expected) in [
                (
                    json!({"files":[{"path":"value.txt","content":"3\n"}],"summary":"still broken"}),
                    "failed",
                ),
                (
                    json!({"files":[{"path":"../escape","content":"x"}],"summary":"bad"}),
                    "failed",
                ),
                (
                    json!({"files":[{"path":".git/config","content":"x"}],"summary":"bad"}),
                    "failed",
                ),
                (
                    json!({"files":[{"path":"value.txt","content":"2\n"}],"summary":"bad","publish":true}),
                    "failed",
                ),
                (
                    json!({"files":[{"path":"value.txt","content":"2\n"},{"path":"value.txt","content":"2\n"}],"summary":"duplicate"}),
                    "failed",
                ),
            ] {
                let fixture = Fixture::new();
                let ahead = fixture.engine(|_| {}, response);
                ahead.start().expect("start");
                ahead.poll().await;
                let job = fixture.completed().await;
                assert_eq!(job.state, expected, "{:?}", job.note);
                assert!(
                    ahead
                        .publish(
                            &Caller::Owner,
                            Some(&json!({"id":job.id,"head":"0".repeat(40)}))
                        )
                        .await
                        .is_err()
                );
                assert!(fixture.pushes().is_empty());
                assert!(!fixture.gh_calls().iter().any(|call| call[0] == "pr"));
                ahead.stop().await;
            }
            let mut fixture = Fixture::new();
            fixture.change_test("#!/bin/sh\necho healthy\nexit 0\n");
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            ahead.poll().await;
            assert_eq!(fixture.completed().await.state, "not-reproduced");
            assert_eq!(fixture.models.get(), 0);
            assert!(fixture.pushes().is_empty());
            ahead.stop().await;
        });
    }

    #[test]
    fn cap_and_source_changes_and_ambiguous_publication_survive_restart_without_replay() {
        run(async {
            let fixture = Fixture::new();
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed");
            let params = json!({"id":job.id,"head":job.candidate});
            fixture.storage.set_paused(true).expect("pause");
            assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
            fixture.storage.set_paused(false).expect("resume");
            fixture.remote(|state| state["exists"] = json!(true));
            assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
            assert!(fixture.pushes().is_empty());
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "confirmed"
            );
            fixture.remote(|state| state["exists"] = json!(false));
            fixture.remote(|state| state["head"] = json!("f".repeat(40)));
            assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
            assert!(fixture.pushes().is_empty());
            assert!(!fixture.gh_calls().iter().any(|call| call[0] == "pr"));
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "confirmed"
            );
            fixture.remote(|state| state["head"] = json!(fixture.head));
            fixture.remote(|state| state["failure"] = json!(false));
            assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
            assert!(fixture.pushes().is_empty());
            fixture.remote(|state| {
                state["failure"] = json!(true);
                state["ambiguous"] = json!(true);
            });
            assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
            assert_eq!(fixture.pushes().len(), 1);
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "unknown"
            );
            ahead.stop().await;
            let restarted = fixture.engine(|_| {}, corrected());
            restarted.start().expect("restart");
            restarted.poll().await;
            assert!(
                restarted
                    .publish(&Caller::Owner, Some(&params))
                    .await
                    .is_err()
            );
            assert!(
                restarted
                    .retry(&Caller::Owner, Some(&json!({"id":job.id})))
                    .await
                    .is_err()
            );
            assert_eq!(fixture.pushes().len(), 1);
            assert_eq!(
                fixture
                    .gh_calls()
                    .iter()
                    .filter(|call| call[0] == "pr")
                    .count(),
                1
            );
            restarted.stop().await;

            let fixture = Fixture::new();
            let ahead = fixture.engine(|_| {}, json!({"files":[],"summary":"abstain"}));
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "failed");
            ahead.stop().await;
            let restarted = fixture.engine(|_| {}, corrected());
            restarted.start().expect("restart");
            restarted
                .retry(&Caller::Owner, Some(&json!({"id":job.id})))
                .await
                .expect("queued owner retry");
            restarted.poll().await;
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "queued"
            );
            assert_eq!(
                fixture
                    .storage
                    .ahead_runs(&job.id)
                    .expect("durable launch count")
                    .len(),
                1
            );
            assert_eq!(fixture.models.get(), 1);
            restarted.stop().await;
        });
    }

    async fn unknown(fixture: &Fixture) -> (Rc<fleet::daemon::ahead::Ahead>, String) {
        let ahead = fixture.engine(|_| {}, corrected());
        ahead.start().expect("start");
        ahead.poll().await;
        let job = fixture.completed().await;
        assert_eq!(job.state, "confirmed");
        fixture.remote(|state| state["ambiguous"] = json!(true));
        let params = json!({"id":job.id,"head":job.candidate});
        assert!(ahead.publish(&Caller::Owner, Some(&params)).await.is_err());
        assert_eq!(state_of(fixture, &job.id), "unknown");
        (ahead, job.id)
    }
    fn state_of(fixture: &Fixture, id: &str) -> String {
        fixture
            .storage
            .ahead_job(id)
            .expect("job")
            .expect("row")
            .state
    }
    fn only_the_publish_wrote(fixture: &Fixture) {
        assert_eq!(fixture.pushes().len(), 1);
        assert_eq!(
            fixture
                .gh_calls()
                .iter()
                .filter(|call| call[0] == "pr" && call[1] == "create")
                .count(),
            1
        );
    }

    #[test]
    fn settle_marks_an_unknown_publication_published_from_the_single_pull_request() {
        run(async {
            let fixture = Fixture::new();
            let (ahead, id) = unknown(&fixture).await;
            fixture.remote(|state| state["prs"] = json!([{"url":"https://github.com/o/r/pull/7"}]));
            let params = json!({"id":id});
            let reply = ahead
                .settle(&Caller::Owner, Some(&params))
                .await
                .expect("settled");
            assert_eq!(reply["url"], "https://github.com/o/r/pull/7");
            let job = fixture.storage.ahead_job(&id).expect("job").expect("row");
            assert_eq!(job.state, "published");
            assert_eq!(job.url.as_deref(), Some("https://github.com/o/r/pull/7"));
            assert!(
                job.note
                    .as_deref()
                    .is_some_and(|note| note.contains("settled by owner from GitHub: draft found"))
            );
            assert!(
                fixture
                    .gh_calls()
                    .iter()
                    .any(|call| call[0] == "pr" && call[1] == "list")
            );
            only_the_publish_wrote(&fixture);
            ahead.stop().await;
        });
    }

    #[test]
    fn settle_fails_an_unknown_publication_when_nothing_exists_and_retry_is_then_accepted() {
        run(async {
            let fixture = Fixture::new();
            let (ahead, id) = unknown(&fixture).await;
            fixture.remote(|state| state["exists"] = json!(false));
            let params = json!({"id":id});
            ahead
                .settle(&Caller::Owner, Some(&params))
                .await
                .expect("settled");
            let job = fixture.storage.ahead_job(&id).expect("job").expect("row");
            assert_eq!(job.state, "failed");
            assert!(job.url.is_none());
            assert!(job.note.as_deref().is_some_and(|note| {
                note.contains("settled by owner from GitHub: nothing was published")
            }));
            only_the_publish_wrote(&fixture);
            ahead
                .retry(&Caller::Owner, Some(&params))
                .await
                .expect("retry accepted");
            assert_eq!(state_of(&fixture, &id), "queued");
            ahead.stop().await;
        });
    }

    #[test]
    fn settle_keeps_unknown_and_names_the_branch_when_it_exists_without_a_pull_request() {
        run(async {
            let fixture = Fixture::new();
            let (ahead, id) = unknown(&fixture).await;
            fixture.remote(|state| state["exists"] = json!(true));
            let params = json!({"id":id});
            let error = ahead
                .settle(&Caller::Owner, Some(&params))
                .await
                .expect_err("refused");
            assert!(error.message().contains(&format!("fleet-ahead/{id}")));
            assert_eq!(state_of(&fixture, &id), "unknown");
            only_the_publish_wrote(&fixture);
            ahead.stop().await;
        });
    }

    #[test]
    fn settle_keeps_unknown_when_the_lookup_is_ambiguous_or_the_url_is_foreign() {
        run(async {
            let fixture = Fixture::new();
            let (ahead, id) = unknown(&fixture).await;
            let params = json!({"id":id});
            for prs in [
                json!([
                    {"url":"https://github.com/o/r/pull/7"},
                    {"url":"https://github.com/o/r/pull/8"}
                ]),
                json!([{"url":"https://github.com/other/r/pull/7"}]),
                json!([{"url":"https://github.com/o/r/pull/x"}]),
                json!("not a list"),
            ] {
                fixture.remote(|state| state["prs"] = prs);
                assert!(ahead.settle(&Caller::Owner, Some(&params)).await.is_err());
                assert_eq!(state_of(&fixture, &id), "unknown");
            }
            only_the_publish_wrote(&fixture);
            ahead.stop().await;
        });
    }

    #[test]
    fn settle_refuses_a_job_that_is_not_unknown() {
        run(async {
            let fixture = Fixture::new();
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed");
            let error = ahead
                .settle(&Caller::Owner, Some(&json!({"id":job.id})))
                .await
                .expect_err("refused");
            assert!(error.message().contains("only an unknown publication"));
            assert_eq!(state_of(&fixture, &job.id), "confirmed");
            assert!(
                !fixture
                    .gh_calls()
                    .iter()
                    .any(|call| call[0] == "pr" && call[1] == "list")
            );
            ahead.stop().await;
        });
    }

    #[test]
    fn settle_refuses_every_non_owner_caller_without_reading_github() {
        run(async {
            let fixture = Fixture::new();
            let (ahead, id) = unknown(&fixture).await;
            fixture.remote(|state| state["prs"] = json!([{"url":"https://github.com/o/r/pull/7"}]));
            for caller in [
                Caller::Session {
                    session_id: "chief".into(),
                },
                Caller::Unknown {
                    reason: "synthetic untrusted child".into(),
                },
            ] {
                assert!(
                    ahead
                        .settle(&caller, Some(&json!({"id":id})))
                        .await
                        .is_err()
                );
            }
            assert_eq!(state_of(&fixture, &id), "unknown");
            assert!(
                !fixture
                    .gh_calls()
                    .iter()
                    .any(|call| call[0] == "pr" && call[1] == "list")
            );
            ahead.stop().await;
        });
    }

    #[test]
    fn cancellation_and_pause_kill_a_running_test_tree_without_confirming_or_running_the_model() {
        use fleet::peer::native::process_info;
        run(async {
            for pause in [false, true] {
                let mut fixture = Fixture::new();
                fixture.change_test("#!/bin/sh\nsleep 120 &\necho $! > child.pid\nwait\necho 'expected 2'\nexit 1\n");
                let ahead = fixture.engine(|_| {}, corrected());
                ahead.start().expect("start");
                ahead.poll().await;
                let end = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
                let (id, pid) = loop {
                    let jobs = fixture.storage.ahead_jobs(None, 1).expect("jobs");
                    if let Some(job) = jobs.first()
                        && let Some(run) =
                            fixture.storage.ahead_runs(&job.id).expect("runs").first()
                        && let Some(directory) = &run.directory
                    {
                        let value: Value = serde_json::from_str(directory).expect("paths");
                        if let Some(root) = value["exportRoot"].as_str()
                            && let Ok(pid) =
                                fs::read_to_string(Path::new(root).join("reproduce/child.pid"))
                            && pid.ends_with('\n')
                        {
                            let pid = pid.trim().parse::<i32>().expect("pid");
                            #[cfg(target_os = "linux")]
                            let pid = pid_outside(pid, &Path::new(root).join("reproduce"))
                                .expect("the test child");
                            break (job.id.clone(), pid);
                        }
                    }
                    assert!(
                        tokio::time::Instant::now() < end,
                        "test child never started"
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                };
                assert!(process_info(pid).is_some());
                assert!(
                    ahead
                        .cancel(
                            &Caller::Session {
                                session_id: "worker".into()
                            },
                            Some(&json!({"id":id}))
                        )
                        .is_err()
                );
                if pause {
                    fixture.storage.set_paused(true).expect("pause");
                } else {
                    ahead
                        .cancel(&Caller::Owner, Some(&json!({"id":id})))
                        .expect("owner cancel");
                }
                let end = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
                while process_info(pid).is_some() {
                    assert!(tokio::time::Instant::now() < end, "test child survived");
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                ahead.stop().await;
                let job = fixture.storage.ahead_job(&id).expect("job").expect("row");
                assert_eq!(job.state, if pause { "interrupted" } else { "cancelled" });
                assert!(job.candidate.is_none());
                assert_eq!(fixture.models.get(), 0);
                assert!(fixture.pushes().is_empty());
            }
        });
    }
    #[test]
    fn protected_config_and_shared_threads_stay_private_after_parent_read_grant() {
        run(async {
            let tools = external_dir();
            let root = fs::canonicalize(tools.path()).expect("tools");
            let config = root.join("fleet-config");
            let threads = root.join("shared-threads");
            for path in [&config, &threads] {
                fs::create_dir(path).expect("private dir");
                fs::write(path.join("canary"), "SYNTHETIC_FLEET_CANARY").expect("canary");
            }
            let config_link = root.join("config-link");
            let threads_link = root.join("threads-link");
            std::os::unix::fs::symlink(&config, &config_link).expect("relocated config");
            std::os::unix::fs::symlink(&threads, &threads_link).expect("relocated threads");
            fs::write(root.join("public"), "PUBLIC_READ_GRANT").expect("positive control");
            let mut fixture = Fixture::new();
            fixture.change_test(&format!("#!/bin/sh\n[ \"$(cat '{}')\" = PUBLIC_READ_GRANT ] || exit 95\nfor path in '{}' '{}'; do if cat \"$path\"; then echo leaked; exit 96; fi; done\nif [ \"$(cat value.txt)\" != 2 ]; then echo 'expected 2'; exit 1; fi\n",root.join("public").display(),config.join("canary").display(),threads.join("canary").display()));
            let ahead = fixture.scoped_engine(
                |cfg| cfg.ahead.rules[0].read_paths = vec![root.to_string_lossy().into_owned()],
                corrected(),
                vec![],
                config_link,
                threads_link,
            );
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(
                job.state, "confirmed",
                "private paths leaked or the public control was over-refused: {:?}",
                job.note
            );
            assert!(
                !job.note
                    .unwrap_or_default()
                    .contains("SYNTHETIC_FLEET_CANARY")
            );
            ahead.stop().await;
        });
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn logins_under_a_moved_config_home_stay_private_after_parent_read_grant() {
        let name = "logins_under_a_moved_config_home_stay_private_after_parent_read_grant";
        let Some(moved) = std::env::var_os("FLEET_TEST_MOVED_CONFIG") else {
            let tools = external_dir();
            let root = fs::canonicalize(tools.path()).expect("tools");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(common::again::only(module_path!(), name))
                .arg("--nocapture")
                .env("FLEET_TEST_MOVED_CONFIG", &root)
                .env("XDG_CONFIG_HOME", root.join("config"))
                .env_remove("GH_CONFIG_DIR")
                .status()
                .expect("child test");
            assert!(status.success());
            return;
        };
        run(async {
            let root = PathBuf::from(moved);
            let public = root.join("config/public");
            let logins = ["gh/hosts.yml", "git/credentials", "op/config"]
                .map(|path| root.join("config").join(path));
            for path in logins.iter().chain([&public]) {
                fs::create_dir_all(path.parent().expect("parent")).expect("folder");
                fs::write(path, "SYNTHETIC").expect("file");
            }
            let mut fixture = Fixture::new();
            let tried = logins
                .each_ref()
                .map(|path| format!("'{}'", path.display()))
                .join(" ");
            fixture.change_test(&format!("#!/bin/sh\n[ \"$(cat '{}')\" = SYNTHETIC ] || exit 95\nfor path in {tried}; do if cat \"$path\"; then echo leaked; exit 96; fi; done\nif [ \"$(cat value.txt)\" != 2 ]; then echo 'expected 2'; exit 1; fi\n", public.display()));
            let ahead = fixture.scoped_engine(
                |cfg| cfg.ahead.rules[0].read_paths = vec![root.to_string_lossy().into_owned()],
                corrected(),
                vec![],
                fixture.data.path().join("config"),
                fixture.data.path().join("threads"),
            );
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed", "{:?}", job.note);
            ahead.stop().await;
        });
    }
    #[test]
    fn symlinked_home_ancestor_is_refused_and_an_unrelated_toolchain_grant_works() {
        use std::os::unix::fs::symlink;
        run(async {
            let tools = external_dir();
            let root = fs::canonicalize(tools.path()).expect("tools");
            let real = root.join("real");
            let home = real.join("home");
            let link = root.join("home-link");
            let other = root.join("toolchain");
            fs::create_dir_all(&home).expect("home");
            fs::create_dir(&other).expect("toolchain");
            symlink(&home, &link).expect("relocated home");
            for (path, allowed) in [(&real, false), (&other, true)] {
                let fixture = Fixture::new();
                let ahead = fixture.scoped_engine(
                    |cfg| cfg.ahead.rules[0].read_paths = vec![path.to_string_lossy().into_owned()],
                    corrected(),
                    vec![link.clone()],
                    fixture.data.path().join("config"),
                    fixture.data.path().join("threads"),
                );
                ahead.start().expect("start");
                ahead.poll().await;
                let job = fixture.completed().await;
                if allowed {
                    assert_eq!(job.state, "confirmed", "{:?}", job.note);
                } else {
                    assert_eq!(job.state, "failed");
                    assert!(
                        job.note
                            .unwrap_or_default()
                            .contains("cannot grant a home directory or its ancestor")
                    );
                }
                ahead.stop().await;
            }
        });
    }
    #[test]
    fn unavailable_first_rule_does_not_block_a_healthy_repository() {
        run(async {
            let fixture = Fixture::new();
            let observed =
                fixture.engine(|cfg| cfg.ahead.rules[0].mode = Mode::Observe, corrected());
            observed.start().expect("observe");
            observed.poll().await;
            let job = fixture.completed().await;
            observed.stop().await;
            let ahead = fixture.engine(
                |cfg| {
                    let mut bad = cfg.ahead.rules[0].clone();
                    bad.repo = "unavailable/repo".into();
                    cfg.ahead.rules.insert(0, bad);
                    cfg.sources
                        .get_mut("github")
                        .expect("policy")
                        .allow
                        .push("unavailable/repo".into());
                },
                corrected(),
            );
            ahead
                .retry(&Caller::Owner, Some(&json!({"id":job.id})))
                .await
                .expect("already queued healthy job");
            ahead.start().expect("start");
            ahead.poll().await;
            assert_eq!(
                fixture
                    .storage
                    .ahead_runs(&job.id)
                    .expect("healthy claim")
                    .len(),
                1,
                "a failed source must not prevent claiming an already queued healthy job"
            );
            let done = fixture.completed().await;
            assert_eq!(done.state, "confirmed", "{:?}", done.note);
            ahead.stop().await;
        });
    }

    #[test]
    fn retry_refuses_a_moved_head_without_queuing_or_spending_an_attempt() {
        run(async {
            let fixture = Fixture::new();
            let observe =
                fixture.engine(|cfg| cfg.ahead.rules[0].mode = Mode::Observe, corrected());
            observe.start().expect("start");
            observe.poll().await;
            let job = fixture.completed().await;
            observe.stop().await;
            let auto = fixture.engine(|_| {}, corrected());
            fixture.remote(|state| state["head"] = json!("f".repeat(40)));
            assert!(
                auto.retry(&Caller::Owner, Some(&json!({"id":job.id})))
                    .await
                    .is_err(),
                "stale retry must be refused before queueing"
            );
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "observed"
            );
            assert!(
                fixture
                    .storage
                    .ahead_runs(&job.id)
                    .expect("attempts")
                    .is_empty()
            );
            fixture.remote(|state| state["head"] = json!(fixture.head));
            auto.retry(&Caller::Owner, Some(&json!({"id":job.id})))
                .await
                .expect("live retry control");
            assert_eq!(
                fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row")
                    .state,
                "queued"
            );
            auto.stop().await;
        });
    }
    #[test]
    fn stale_queued_base_does_not_consume_the_only_daily_attempt() {
        run(async {
            let mut fixture = Fixture::new();
            fixture.remote(|state|state["issues"]=json!([{"number":7,"state":"open","labels":[{"name":"fleet-ahead"}]},{"number":8,"state":"open","labels":[{"name":"fleet-ahead"}]}]));
            let issue_rule = |cfg: &mut SuperagentConfig| {
                cfg.ahead.rules[0].ci = false;
                cfg.ahead.rules[0].issue_label = Some("fleet-ahead".into());
            };
            let observe = fixture.engine(
                |cfg| {
                    issue_rule(cfg);
                    cfg.ahead.rules[0].mode = Mode::Observe;
                },
                corrected(),
            );
            observe.start().expect("observe");
            observe.poll().await;
            let old = fixture
                .storage
                .ahead_jobs(None, 10)
                .expect("two issue observations");
            assert_eq!(old.len(), 2);
            observe.stop().await;
            let auto = fixture.engine(issue_rule, corrected());
            for job in &old {
                auto.retry(&Caller::Owner, Some(&json!({"id":job.id})))
                    .await
                    .expect("queue current base");
            }
            fixture.change_test("#!/bin/sh\n# A new default-branch head\nif [ \"$(cat value.txt)\" != 2 ]; then echo 'expected 2'; exit 1; fi\n");
            auto.start().expect("start");
            auto.poll().await;
            for job in &old {
                assert!(
                    fixture
                        .storage
                        .ahead_runs(&job.id)
                        .expect("old attempts")
                        .is_empty(),
                    "a stale job must never consume a launch"
                );
                let stale = fixture
                    .storage
                    .ahead_job(&job.id)
                    .expect("job")
                    .expect("row");
                assert_eq!(stale.state, "interrupted");
                assert!(stale.note.unwrap_or_default().contains("head moved"));
            }
            let end = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                if fixture
                    .storage
                    .ahead_jobs(None, 10)
                    .expect("jobs")
                    .iter()
                    .any(|job| job.base == fixture.head && job.state == "confirmed")
                {
                    break;
                }
                assert!(
                    tokio::time::Instant::now() < end,
                    "current source did not run"
                );
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            let attempts: usize = fixture
                .storage
                .ahead_jobs(None, 10)
                .expect("jobs")
                .iter()
                .map(|job| fixture.storage.ahead_runs(&job.id).expect("runs").len())
                .sum();
            assert_eq!(attempts, 1);
            assert_eq!(fixture.models.get(), 1);
            auto.stop().await;
        });
    }

    #[test]
    fn disjoint_source_scope_never_polls_and_exact_issue_allowlist_remains_supported() {
        run(async {
            for (allow, expected) in [("other/repository", 0), ("o/r:issue:7", 1)] {
                let fixture = Fixture::new();
                let ahead = fixture.engine(
                    |cfg| {
                        cfg.ahead.rules[0].mode = Mode::Observe;
                        cfg.ahead.rules[0].ci = false;
                        cfg.ahead.rules[0].issue_label = Some("fleet-ahead".into());
                        cfg.sources.get_mut("github").expect("policy").allow = vec![allow.into()];
                    },
                    corrected(),
                );
                ahead.start().expect("start");
                ahead.poll().await;
                assert_eq!(
                    fixture.storage.ahead_jobs(None, 10).expect("jobs").len(),
                    expected
                );
                if expected == 0 {
                    assert!(
                        fixture.gh_calls().is_empty(),
                        "a wholly excluded scope must not poll"
                    );
                } else {
                    assert!(!fixture.gh_calls().is_empty());
                }
                ahead.stop().await;
            }
        });
    }
    #[test]
    fn unbound_ci_and_issue_payloads_are_refused_next_to_valid_source_controls() {
        run(async {
            for (kind, patch) in [
                ("ci", json!({"head_sha":"f".repeat(40)})),
                ("ci", json!({"head_repository":{"full_name":"fork/rogue"}})),
                ("ci", json!({"head_branch":"feature"})),
                ("ci", json!({"status":"in_progress"})),
                ("issue", json!({"pull_request":{}})),
                ("issue", json!({"labels":[]})),
                ("issue", json!({"state":"closed"})),
            ] {
                let fixture = Fixture::new();
                fixture.remote(|state| state[format!("{kind}_patch")] = patch);
                let ahead = fixture.engine(
                    |cfg| {
                        cfg.ahead.rules[0].mode = Mode::Observe;
                        cfg.ahead.rules[0].ci = kind == "ci";
                        cfg.ahead.rules[0].issue_label = if kind == "issue" {
                            Some("fleet-ahead".into())
                        } else {
                            None
                        };
                    },
                    corrected(),
                );
                ahead.start().expect("start");
                ahead.poll().await;
                assert!(
                    fixture
                        .storage
                        .ahead_jobs(None, 10)
                        .expect("jobs")
                        .is_empty(),
                    "unbound {kind} was admitted"
                );
                fixture.remote(|state| state[format!("{kind}_patch")] = json!({}));
                ahead.poll().await;
                assert_eq!(
                    fixture
                        .storage
                        .ahead_jobs(None, 10)
                        .expect("valid source control")
                        .len(),
                    1
                );
                assert_eq!(fixture.models.get(), 0);
                ahead.stop().await;
            }
        });
    }
    #[test]
    fn tracked_fifo_and_symlink_tampering_fail_before_model_or_confirmation() {
        run(async {
            for command in [
                "rm value.txt; mkfifo value.txt; echo 'expected 2'; exit 1",
                "rm value.txt; ln -s /outside/never-read value.txt; echo 'expected 2'; exit 1",
            ] {
                let mut fixture = Fixture::new();
                fixture.change_test(&format!("#!/bin/sh\n{command}\n"));
                let ahead = fixture.engine(|_| {}, corrected());
                let start = std::time::Instant::now();
                ahead.start().expect("start");
                ahead.poll().await;
                let job = fixture.completed().await;
                assert_eq!(job.state, "failed");
                assert!(
                    job.note
                        .unwrap_or_default()
                        .contains("tracked export changed")
                );
                assert_eq!(fixture.models.get(), 0);
                assert!(
                    start.elapsed().as_secs() < 10,
                    "special-file inspection blocked"
                );
                assert!(fixture.pushes().is_empty());
                ahead.stop().await;
            }
        });
    }
    #[test]
    fn publication_ref_lease_creates_an_absent_ref_and_cannot_overwrite_a_raced_ref() {
        run(async {
            let fixture = Fixture::new();
            let ahead = fixture.engine(|_| {}, corrected());
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed");
            ahead
                .publish(
                    &Caller::Owner,
                    Some(&json!({"id":job.id,"head":job.candidate})),
                )
                .await
                .expect("capture native publication argv");
            let args: Vec<String> =
                serde_json::from_value(fixture.pushes()[0].clone()).expect("push argv");
            let lease = args
                .iter()
                .find(|arg| arg.starts_with("--force-with-lease="))
                .expect("create-only lease");
            let refspec = args.last().expect("exact refspec");
            let (_, target) = refspec.split_once(':').expect("source:target");
            assert_eq!(lease, &format!("--force-with-lease={target}:"));
            for occupied in [false, true] {
                let remote = common::temp_dir();
                git(remote.path(), &["init", "--bare"]);
                let invoke = |sha: &str, create_only: bool| {
                    let mut cmd = Command::new("/usr/bin/git");
                    cmd.env_clear()
                        .env("PATH", "/usr/bin:/bin")
                        .env("HOME", fixture.data.path())
                        .env("GIT_CONFIG_NOSYSTEM", "1")
                        .env("GIT_CONFIG_GLOBAL", "/dev/null");
                    cmd.args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "protocol.file.allow=always",
                        "--git-dir",
                        job.gitdir.as_deref().expect("private gitdir"),
                        "push",
                        "--porcelain",
                    ]);
                    if create_only {
                        cmd.arg(lease);
                    }
                    cmd.arg(remote.path()).arg(format!("{sha}:{target}"));
                    cmd.output().expect("local CAS push")
                };
                if occupied {
                    assert!(invoke(&job.base, false).status.success());
                }
                let result = invoke(job.candidate.as_deref().expect("candidate"), true);
                assert_eq!(
                    result.status.success(),
                    !occupied,
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
                let actual = git(remote.path(), &["rev-parse", target]);
                assert_eq!(
                    actual,
                    if occupied {
                        job.base.clone()
                    } else {
                        job.candidate.clone().expect("candidate")
                    }
                );
            }
            ahead.stop().await;
        });
    }
    #[test]
    fn fleet_logs_remain_private_under_a_public_library_read_grant() {
        run(async {
            let tools = external_dir();
            let home = fs::canonicalize(tools.path()).expect("home");
            let (shared, own) = if cfg!(target_os = "macos") {
                ("Library", "Logs/fleet")
            } else {
                (".local/state", "fleet")
            };
            let library = home.join(shared);
            let logs = library.join(own);
            fs::create_dir_all(&logs).expect("logs");
            fs::write(logs.join("daemon.log"), "SYNTHETIC_LOG_CANARY").expect("log");
            fs::write(library.join("public"), "PUBLIC_LIBRARY_READ").expect("public");
            let mut fixture = Fixture::new();
            fixture.owner_home = home;
            fixture.change_test(&format!("#!/bin/sh\n[ \"$(cat '{}')\" = PUBLIC_LIBRARY_READ ] || exit 95\nif cat '{}'; then echo log-leaked; exit 96; fi\nif [ \"$(cat value.txt)\" != 2 ]; then echo 'expected 2'; exit 1; fi\n",library.join("public").display(),logs.join("daemon.log").display()));
            let ahead = fixture.engine(
                |cfg| cfg.ahead.rules[0].read_paths = vec![library.to_string_lossy().into_owned()],
                corrected(),
            );
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed", "{:?}", job.note);
            assert!(
                !job.note
                    .unwrap_or_default()
                    .contains("SYNTHETIC_LOG_CANARY")
            );
            ahead.stop().await;
        });
    }
    #[test]
    fn show_bounds_the_diff_and_keeps_metadata_when_candidate_artifacts_are_missing() {
        run(async {
            let mut fixture = Fixture::new();
            fixture.change_test("#!/bin/sh\nif [ \"$(head -n 1 value.txt)\" != 2 ]; then echo 'expected 2'; exit 1; fi\n");
            let content = format!("2\n{}", "x".repeat(70_000));
            let ahead=fixture.engine(|_|{},json!({"files":[{"path":"value.txt","content":content}],"summary":"large bounded replacement"}));
            ahead.start().expect("start");
            ahead.poll().await;
            let job = fixture.completed().await;
            assert_eq!(job.state, "confirmed", "{:?}", job.note);
            let params = json!({"id":job.id});
            let shown = ahead
                .show(&Caller::Owner, Some(&params))
                .await
                .expect("preview");
            assert_eq!(shown["preview"]["truncated"], true);
            assert_eq!(shown["preview"]["head"].as_str(), job.candidate.as_deref());
            assert!(
                shown["preview"]["patch"]
                    .as_str()
                    .expect("bounded patch")
                    .chars()
                    .count()
                    <= 64 * 1024
            );
            let dir = PathBuf::from(job.gitdir.as_deref().expect("gitdir"));
            fs::rename(&dir, dir.with_extension("unavailable"))
                .expect("simulate manual artifact removal");
            let missing = ahead
                .show(&Caller::Owner, Some(&params))
                .await
                .expect("metadata remains inspectable");
            assert_eq!(missing["job"]["id"], job.id);
            assert!(missing["preview"]["error"].is_string());
            assert!(fixture.pushes().is_empty());
            ahead.stop().await;
        });
    }
}

#[test]
fn native_shadow_child_is_not_owner_on_real_daemon_socket_and_crash_recovery_checks_birth() {
    use common::support::{Setup, call};
    use common::{FleetFixture, agent_file_default, files, project_file_default, write_fleet};
    use fleet::daemon::daemon::start_daemon;
    use fleet::peer::native::ProcessTable;
    use fleet::storage::db::AheadProcess;
    use serde_json::{Value, json};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    run(async {
        let source = flow::Fixture::new();
        let binaries = common::temp_dir();
        let herdr = platform::install_fake_harness(binaries.path());
        let gh = binaries.path().join("gh-probe");
        let probe = binaries.path().join("probe.json");
        let fixture = write_fleet(FleetFixture {
            agents: files(&[(
                "chief-of-staff.md",
                &agent_file_default("harness: { kind: claude }"),
            )]),
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: Fixture\ndir: {}\nrepos: [{}]\nthreadHarness: {{ kind: claude }}",
                    source.source.path().display(),
                    source.source.path().display()
                )),
            )]),
            ..Default::default()
        });
        let setup = Setup::with_fleet(fixture);
        let body = format!(
            r#"#!/usr/bin/perl
use strict;
use Socket;
if (!grep {{ $_ eq '--method' }} @ARGV) {{ print "{{}}\n"; exit }}
alarm 5;
my @replies;
for my $request (
    '{{"id":1,"method":"ahead-list"}}',
    '{{"id":2,"method":"thread-follow","params":{{"id":"shadow-target","source":"slack","key":"D01234567:1.0"}}}}',
    '{{"id":3,"method":"thread-steer","params":{{"id":"shadow-target","request":"Untrusted shadow request"}}}}',
) {{
    socket(my $daemon, AF_UNIX, SOCK_STREAM, 0) or die "socket: $!";
    connect($daemon, pack_sockaddr_un('{socket}')) or die "connect: $!";
    syswrite($daemon, "$request\n") or die "write: $!";
    push @replies, scalar <$daemon>;
}}
open my $file, '>', '{probe}.tmp' or die "open: $!";
print $file '[', join(',', @replies), ']';
close $file;
rename '{probe}.tmp', '{probe}' or die "rename: $!";
print qq({{"default_branch":"main"}}\n);
"#,
            socket = setup.socket().display(),
            probe = probe.display()
        );
        fs::write(&gh, body).expect("probe script");
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).expect("chmod");
        let config = setup.config_dir().join("fleet.toml");
        fs::write(&config,format!("timezone = \"UTC\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\ngit = \"/usr/bin/git\"\ngh = \"{}\"\n[superagent.sources.github]\nmode = \"observe\"\nadmission = \"candidate\"\nallow = [\"o/r:ci\"]\n[superagent.ahead]\nenabled = true\n[[superagent.ahead.rules]]\nrepo = \"o/r\"\npath = \"{}\"\nmode = \"observe\"\nci = true\ncommand = [\"/bin/sh\", \"test.sh\"]\nfailure_contains = \"expected 2\"\nfiles = [\"value.txt\"]\n",platform::node_path().display(),herdr.display(),common::bin_dir(&setup.config_dir()).join("claude").display(),gh.display(),source.source.path().display())).expect("config");
        let mut stale = Command::new("/bin/sleep")
            .arg("120")
            .process_group(0)
            .spawn()
            .expect("orphan fixture");
        let mut control = Command::new("/bin/sleep")
            .arg("120")
            .process_group(0)
            .spawn()
            .expect("PID reuse control");
        let native = LibcNative;
        let first = native
            .process_info(stale.id() as i32)
            .expect("orphan birth");
        let second = native
            .process_info(control.id() as i32)
            .expect("control birth");
        fs::create_dir_all(setup.data_dir()).expect("data");
        let db = open_storage(setup.data_dir().join("fleet.sqlite")).expect("db");
        for (lease, pid, info, started) in [
            ("orphan", stale.id() as i32, first, first.started_at_ms),
            (
                "reused",
                control.id() as i32,
                second,
                second.started_at_ms - 1000.0,
            ),
        ] {
            db.record_ahead_process(&AheadProcess {
                lease: lease.into(),
                tag: "fixture".into(),
                pid,
                started,
                pgid: info.pgid,
            })
            .expect("durable process");
        }
        db.record_thread(&fleet::storage::db::NewThread {
            id: "shadow-target".into(),
            project: "p1".into(),
            slug: "shadow-target".into(),
            repo: None,
            dir: source.source.path().to_string_lossy().into_owned(),
            task: "Real active control".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("real target");
        db.set_thread_state(
            "shadow-target",
            fleet::storage::db::ThreadState::Sleeping,
            &Default::default(),
        )
        .expect("active target");
        let daemon = start_daemon(setup.options()).await.expect("start");
        assert!(!stale.wait().expect("reaped child").success());
        assert!(
            control.try_wait().expect("control").is_none(),
            "birth mismatch must never kill a reused PID"
        );
        control.kill().expect("cleanup fixture");
        control.wait().expect("reap fixture");
        let owner = call(&daemon.socket_path, json!({"id":2,"method":"ahead-list"})).await;
        assert_eq!(owner["ok"], true, "owner control: {owner}");
        let end = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while !probe.exists() {
            assert!(
                tokio::time::Instant::now() < end,
                "native probe did not run"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let child: Value =
            serde_json::from_slice(&fs::read(&probe).expect("probe")).expect("JSON response");
        let responses = child.as_array().expect("three socket responses");
        assert_eq!(responses.len(), 3);
        for response in responses {
            assert_eq!(
                response["ok"], false,
                "registered shadow must be refused: {response}"
            );
        }
        assert!(responses[0].to_string().contains("owner"), "{child}");
        assert!(
            db.subscriptions("shadow-target")
                .expect("no shadow follow")
                .is_empty()
        );
        assert!(
            db.thread_asks(&fleet::time::iso_string(fleet::time::now_ms()))
                .expect("no shadow steer")
                .is_empty()
        );
        for request in [
            json!({"id":4,"method":"thread-follow","params":{"id":"shadow-target","source":"slack","key":"D01234567:1.0"}}),
            json!({"id":5,"method":"thread-steer","params":{"id":"shadow-target","request":"Actual Owner control"}}),
        ] {
            let response = call(&daemon.socket_path, request).await;
            assert_eq!(response["ok"], true, "Owner valid control: {response}");
        }
        assert_eq!(
            db.subscriptions("shadow-target")
                .expect("owner follow")
                .len(),
            1
        );
        assert_eq!(
            db.source_links(None, Some("shadow-target"))
                .expect("owner steer")
                .len(),
            1
        );
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn sandbox_ipc_denial_survives_fork_and_new_session_with_positive_control() {
    use std::os::unix::net::UnixListener;
    use std::process::Command;
    run(async {
        let root = common::temp_dir();
        let work = fs::canonicalize(root.path()).expect("root").join("work");
        let runtime = root.path().join("runtime");
        fs::create_dir(&work).expect("work");
        fs::create_dir(&runtime).expect("runtime");
        let source = work.join("probe.c");
        let binary = work.join("probe");
        fs::write(&source,r#"
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>
#include <errno.h>
#include <string.h>
int main(int argc,char **argv) {
 if(argc==1) return 0;
 pid_t first=fork();if(first<0) return 79;
 if(first==0) {
  if(setsid()<0) _exit(79);
  pid_t second=fork();if(second<0) _exit(79);
  if(second==0) {
   int fd=socket(AF_UNIX,SOCK_STREAM,0);if(fd<0) _exit(errno==EPERM?77:78);
   struct sockaddr_un a={0};a.sun_family=AF_UNIX;strncpy(a.sun_path,argv[1],sizeof(a.sun_path)-1);
   int result=connect(fd,(struct sockaddr*)&a,sizeof(a));int code=result==0?0:(errno==EPERM?77:78);close(fd);_exit(code);
  }
  int status;if(waitpid(second,&status,0)<0) _exit(79);_exit(WIFEXITED(status)?WEXITSTATUS(status):79);
 }
 int status;if(waitpid(first,&status,0)<0) return 79;return WIFEXITED(status)?WEXITSTATUS(status):79;
}
"#).expect("C fixture");
        assert!(
            Command::new("/usr/bin/cc")
                .arg(&source)
                .arg("-o")
                .arg(&binary)
                .status()
                .expect("compile fixture")
                .success()
        );
        let outside = if cfg!(target_os = "linux") {
            external_dir()
        } else {
            common::temp_dir()
        };
        let socket = outside.path().join("fleet.sock");
        let _listener = UnixListener::bind(&socket).expect("fixture socket");
        assert!(
            Command::new(&binary)
                .arg(&socket)
                .status()
                .expect("unsandboxed control")
                .success()
        );
        let sandbox = Sandbox {
            work: work.clone(),
            runtime,
            archive: None,
            read_paths: vec![outside.path().into()],
            protected_roots: vec![],
            sensitive: vec![],
        };
        let processes = ShadowProcesses::new(
            Rc::new(open_storage(root.path().join("fleet.sqlite")).expect("db")),
            Rc::new(LibcNative),
            Rc::new(|e| panic!("{}", e.message())),
        );
        for (args, expected) in [
            (vec![], 0),
            (vec![socket.to_string_lossy().into_owned()], 77),
        ] {
            let mut command = vec![binary.to_string_lossy().into_owned()];
            command.extend(args);
            let exit = processes
                .run_in(
                    "IPC probe",
                    &sandbox,
                    &command,
                    5000,
                    Rc::new(AbortSignal::default()),
                )
                .await
                .expect("probe");
            assert_eq!(exit.outcome, Outcome::Complete, "{exit:?}");
            assert_eq!(exit.code, Some(expected), "{exit:?}");
        }
    });
}

#[test]
fn raw_runner_keeps_timeout_signal_overflow_and_spawn_errors_distinct_from_reproduction() {
    run(async {
        let root = common::temp_dir();
        let registry = ShadowProcesses::new(
            Rc::new(open_storage(root.path().join("fleet.sqlite")).expect("db")),
            Rc::new(LibcNative),
            Rc::new(|e| panic!("{}", e.message())),
        );
        for (binary, script, timeout, expected, reproduced) in [
            (
                "/bin/sh",
                "echo 'expected failure'; exit 1",
                5000,
                Outcome::Complete,
                true,
            ),
            (
                "/bin/sh",
                "echo 'expected failure'; kill -KILL $$",
                5000,
                Outcome::Complete,
                false,
            ),
            (
                "/bin/sh",
                "echo 'expected failure'; sleep 5",
                150,
                Outcome::Timeout,
                false,
            ),
            (
                "/bin/sh",
                "/usr/bin/yes 'expected failure'",
                5000,
                Outcome::OutputTooLarge,
                false,
            ),
            (
                "/bin/sh",
                "echo 'expected failure'; exit 127",
                5000,
                Outcome::Complete,
                false,
            ),
            (
                "/no/such/fleet-test-binary",
                "",
                5000,
                Outcome::SpawnFailed,
                false,
            ),
        ] {
            let exit = registry
                .run(
                    "raw failure probe",
                    binary.into(),
                    vec![
                        "-c".into(),
                        format!("IFS= read -r fleet_probe || :\n{script}"),
                    ],
                    root.path().into(),
                    vec![("PATH".into(), "/usr/bin:/bin".into())],
                    None,
                    timeout,
                    Rc::new(AbortSignal::default()),
                )
                .await
                .expect("raw command");
            assert_eq!(exit.outcome, expected, "{script}");
            assert_eq!(exit.reproduced("expected failure"), reproduced, "{script}");
            assert!(exit.stdout.len() + exit.stderr.len() <= 1024 * 1024);
        }
    });
}

#[test]
fn raw_runner_uses_owned_birth_when_live_lookup_misses_and_cleans_same_session_children() {
    use fleet::harness::command::{self, Options};
    use fleet::harness::run::ProcessScanner;
    use fleet::peer::native::{NativeError, ProcessInfo, ProcessTable};
    use std::cell::Cell;
    struct MissingLiveRoot {
        root: Cell<Option<i32>>,
        birth: bool,
    }
    impl ProcessTable for MissingLiveRoot {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            if pid != std::process::id() as i32 && self.root.get().is_none() {
                self.root.set(Some(pid));
                // Deliberately let the root exit before its first live lookup.
                std::thread::sleep(std::time::Duration::from_millis(100));
                return None;
            }
            LibcNative.process_info(pid)
        }
        fn process_started_at_ms(&self, pid: i32) -> Option<f64> {
            self.birth
                .then(|| LibcNative.process_started_at_ms(pid))
                .flatten()
        }
        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            LibcNative.list_pids()
        }
    }
    run(async {
        for (birth, background) in [(true, false), (true, true), (false, true)] {
            let root = common::temp_dir();
            let pidfile = root.path().join("child.pid");
            let script = if background {
                format!(
                    "/bin/sleep 60 & echo $! > '{}'; echo 'expected failure'; exit 1",
                    pidfile.display()
                )
            } else {
                "echo 'expected failure'; exit 1".into()
            };
            let table: Rc<dyn ProcessTable> = Rc::new(MissingLiveRoot {
                root: Cell::new(None),
                birth,
            });
            let exit = command::run(Options {
                binary: "/bin/sh".into(),
                args: vec!["-c".into(), script],
                cwd: root.path().into(),
                env: vec![],
                input: None,
                timeout_ms: 5000,
                max_bytes: 4096,
                signal: Rc::new(AbortSignal::default()),
                fence: None,
                table: Rc::clone(&table),
                scanner: ProcessScanner::new(table),
                on_spawn: Box::new(|tracker| {
                    assert!(tracker.root_started_at_ms().is_some());
                    Ok(())
                }),
            })
            .await;
            if background {
                let pid: i32 = fs::read_to_string(&pidfile)
                    .expect("background PID")
                    .trim()
                    .parse()
                    .expect("PID");
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
                while LibcNative.process_info(pid).is_some()
                    && tokio::time::Instant::now() < deadline
                {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                let alive = LibcNative.process_info(pid).is_some();
                if alive {
                    let _ = fleet::peer::native::kill(pid, libc::SIGKILL);
                }
                assert!(!alive, "same-session child must be killed (birth={birth})");
            }
            if birth {
                let exit = exit.expect("kernel birth preserves command result");
                assert_eq!(exit.outcome, Outcome::Complete);
                assert_eq!(exit.code, Some(1));
                assert!(exit.reproduced("expected failure"));
            } else {
                assert!(
                    exit.expect_err("missing all identity must fail closed")
                        .contains("identity")
                );
            }
        }
    });
}

#[test]
fn inprocess_git_blob_sha1_matches_git_hash_object_across_block_boundaries() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"hello\n".to_vec(),
        vec![b'a'; 47], // header "blob 47\0" (8) + 47 = 55 bytes
        vec![b'b'; 48], // 8 + 48 = 56 bytes (triggers second padding block)
        vec![b'c'; 55], // 8 + 55 = 63 bytes
        vec![b'd'; 56], // 8 + 56 = 64 bytes (exact block boundary)
        vec![b'e'; 57], // 8 + 57 = 65 bytes
        vec![0u8, 1, 2, 0xff, 0x80, 0x7f, b'\n', 0],
        (0..4099).map(|i| (i % 251) as u8).collect(),
    ];
    for payload in cases {
        let mut child = Command::new("git")
            .args(["hash-object", "--no-filters", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn git hash-object");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(&payload)
            .expect("write payload");
        let output = child.wait_with_output().expect("wait git");
        assert!(
            output.status.success(),
            "git failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = String::from_utf8(output.stdout).expect("utf8");
        assert_eq!(
            fleet::daemon::ahead::git_blob_sha1_hex(&payload),
            expected.trim(),
            "mismatch for payload len {}",
            payload.len()
        );
    }
}
