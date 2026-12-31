//! P2: `thread-start`, from the request to the task read by the agent.

use crate::common::support::{Setup, run};
use crate::common::{FleetFixture, files, project_file_default, write_fleet};
use crate::doubles::{self, GitHub};
use crate::threads::{git, repos};
use crate::{Bench, TRIALS, elapsed_ms, heard, report, text};
use fleet::daemon::daemon::{DaemonOptions, start_daemon};
use fleet::peer::native::{
    LibcNative, Native, NativeError, ParentReader, ProcessInfo, ProcessSnapshot, ProcessTable,
    SnapshotReader, TreeReader, load_native,
};
use serde_json::{Value, json};
use std::os::fd::RawFd;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

/// Longer than the bench: no poller adds its own commands to a start.
const NEVER_MS: u64 = 3_600_000;
const GH_MS: u64 = 1_300;
const CALL_MS: u64 = 120_000;

pub fn config(bench: &Bench, repo: &Path) -> FleetFixture {
    let program = |name: &str| bench.program(name);
    FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\nruntime = \"hc\"\n[binaries]\nnode = \"/bin/true\"\nherdr = \"/bin/false\"\nhc = \"{}\"\nclaude = \"{}\"\ngh = \"{}\"\ngit = \"{}\"\n",
            program("hc"),
            program("claude"),
            program("gh"),
            program("git"),
        )),
        agents: None,
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {0}\nrepos: [{0}]\nthreadHarness:\n  kind: claude",
                text(repo)
            )),
        )]),
    }
}

/// Fleet refuses to serve on Linux, where it does not read who calls. The bench
/// reads it, so one machine can time both sides of a change.
struct Peers(LibcNative);

impl ProcessTable for Peers {
    fn parent_pids(&self) -> Option<ParentReader> {
        self.0.parent_pids()
    }

    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        self.0.process_info(pid)
    }

    fn process_started_at_ms(&self, pid: i32) -> Option<f64> {
        self.0.process_started_at_ms(pid)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        self.0.list_pids()
    }

    fn snapshot(&self) -> Result<ProcessSnapshot, NativeError> {
        self.0.snapshot()
    }

    fn snapshot_reader(&self) -> Option<SnapshotReader> {
        self.0.snapshot_reader()
    }

    fn tree_reader(&self) -> Option<TreeReader> {
        self.0.tree_reader()
    }
}

impl Native for Peers {
    #[cfg(target_os = "macos")]
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
        self.0.peer_pid(fd)
    }

    #[cfg(target_os = "linux")]
    fn peer_pid(&self, fd: RawFd) -> Result<i32, NativeError> {
        let mut peer = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut size = size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: getsockopt writes at most `size` bytes into `peer`.
        let read = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut peer).cast(),
                &mut size,
            )
        };
        if read == 0 {
            Ok(peer.pid)
        } else {
            Err(NativeError(std::io::Error::last_os_error().to_string()))
        }
    }
}

pub fn options(bench: &Bench, setup: &Setup) -> DaemonOptions {
    let mut options = setup.options();
    options.environment = Some(bench.env());
    options.native = Some(Rc::new(|| Ok(Rc::new(Peers(load_native())))));
    options.runtime.hc_env = bench.env();
    options.runtime.notifier = Some("/usr/bin/true".into());
    options.review_poll_ms = Some(NEVER_MS);
    options.thread_pr_sweep_ms = Some(NEVER_MS);
    options.token_sweep_ms = Some(NEVER_MS);
    options.thread_size_ms = Some(NEVER_MS);
    options.prune_ms = Some(NEVER_MS);
    options
}

pub async fn request(socket: &Path, body: Value) -> Value {
    let reply = ask(socket, body).await;
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

async fn ask(socket: &Path, body: Value) -> Value {
    let socket = socket.to_path_buf();
    tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, CALL_MS))
        .await
        .expect("join the request")
        .expect("an answer")
}

pub fn measure(bench: &Bench) {
    let _server = bench.serve_terminals();
    let mut github = GitHub::new(&bench.bin());
    github.delay_ms = GH_MS;
    github.save();
    let repos = repos();
    let setup = Setup::with_fleet(write_fleet(config(bench, Path::new(&repos.clone))));
    run(async {
        let daemon = start_daemon(options(bench, &setup))
            .await
            .expect("start Fleet");
        let mut times = Vec::new();
        for trial in 0..TRIALS {
            let base = repos.commit(&format!("change-{trial}"));
            let task = format!("Fix the login, trial {trial}.");
            let before = doubles::heard(&bench.root).len();
            let started = Instant::now();
            let thread = request(
                &daemon.socket_path,
                json!({"method": "thread-start", "params": {
                    "project": "p1",
                    "slug": format!("topic-{trial}"),
                    "task": task,
                    "branch": format!("feat/app-{trial}-topic"),
                }}),
            )
            .await;
            let read = heard(&bench.root, before, |text| text.contains(&task)).await;
            times.push(elapsed_ms(started));
            assert_eq!(thread["outcome"], "started", "{thread}");
            let place = worktree(&repos.clone, &format!("feat/app-{trial}-topic"));
            assert_eq!(text(&read.place), place, "the agent is elsewhere");
            assert_eq!(read.head, base, "a stale base");
            request(
                &daemon.socket_path,
                json!({"method": "thread-resolve", "params": {
                    "id": thread["thread"], "noReport": true,
                }}),
            )
            .await;
        }
        // The reads of a start are there for this answer.
        let taken = "feat/app-99-taken";
        github.prs = vec![crate::gh_reads::pull(0)];
        github.prs[0]["headRefName"] = json!(taken);
        github.save();
        let refused = ask(
            &daemon.socket_path,
            json!({"method": "thread-start", "params": {
                "project": "p1", "slug": "taken", "task": "Fix it.", "branch": taken,
            }}),
        )
        .await;
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused.to_string().contains("already has PR #1"),
            "{refused}"
        );
        daemon.stop().await.expect("stop Fleet");
        github.assert_understood();
        report("P2 thread start, named branch", "ms", times);
    });
}

/// The folder where `branch` is checked out.
fn worktree(repo: &str, branch: &str) -> String {
    let list = git(repo, &["worktree", "list", "--porcelain"]);
    let mut place = "";
    for line in list.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            place = path;
        } else if line.strip_prefix("branch refs/heads/") == Some(branch) {
            return place.to_string();
        }
    }
    panic!("no worktree holds {branch}:\n{list}");
}
