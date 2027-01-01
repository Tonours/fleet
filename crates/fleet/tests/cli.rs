//! Port of `test/cli.test.ts`. `fleet` runs through `cli::run` off the
//! runtime thread (the client blocks and the daemon shares that thread).

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, capture, run};
use common::{
    FleetFixture, agent_file_default, files, project_file_default, temp_dir, write_fleet,
};
use fleet::cli::run::{Output, run as fleet_run};
use fleet::daemon::daemon::start_daemon;
use platform::{install_fake_harness, node_path};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, PartialEq, Eq)]
struct Ran {
    status: i32,
    stdout: String,
    stderr: String,
}

// it: sends bounded thread prune options and rejects invalid duration or sibling flags before connecting
#[test]
fn thread_prune_cli_validates_its_own_options() {
    run(async {
        let server = recording_server();
        let result = fleet(
            &[
                "thread",
                "prune",
                "--older-than",
                "2d",
                "--dry-run",
                "--force",
                "--after",
                "t012345678",
            ],
            &[("FLEET_SOCKET", text(&server.path))],
        )
        .await;
        assert_eq!(result.status, 0, "{}", result.stderr);
        assert_eq!(
            server.requests.lock().unwrap()[0],
            json!({"method":"thread-prune", "params":{"olderThan":"2d","dryRun":true,"force":true,"after":"t012345678"}})
        );
        let count = counting_server();
        for args in [
            vec!["thread", "prune", "extra"],
            vec!["thread", "prune", "--task", "x"],
            vec!["thread", "prune", "--older-than", "1"],
            vec!["thread", "prune", "--older-than", "-1d"],
            vec!["thread", "prune", "--older-than", "1.5h"],
            vec!["thread", "prune", "--older-than", "99999999999999999d"],
            vec!["thread", "prune", "--after", "../x"],
            vec![
                "thread", "start", "p1", "--slug", "x", "--task", "x", "--force",
            ],
        ] {
            assert_eq!(fleet(&args, &count.env()).await.status, 2, "{args:?}");
        }
        assert_eq!(count.connections(), 0);
    });
}

#[test]
fn metrics_cli_validates_window_and_sends_default() {
    run(async {
        let server = recording_server();
        for (args, window) in [
            (vec!["metrics"], "7d"),
            (vec!["metrics", "--since", "2h"], "2h"),
        ] {
            let result = fleet(&args, &[("FLEET_SOCKET", text(&server.path))]).await;
            assert_eq!(result.status, 0, "{}", result.stderr);
            assert_eq!(result.stdout, "{}\n");
            assert_eq!(
                server.requests.lock().unwrap().last().unwrap(),
                &json!({"method":"metrics", "params":{"since":window}})
            );
        }
        let count = counting_server();
        for args in [
            vec!["metrics", "extra"],
            vec!["metrics", "--since"],
            vec!["metrics", "--since", "0d"],
            vec!["metrics", "--since", "-1d"],
            vec!["metrics", "--since", "1.5h"],
            vec!["metrics", "--since", "7"],
            vec!["metrics", "--since", "36501d"],
            vec!["metrics", "--since", "99999999999999999999d"],
            vec!["metrics", "--since", "1w"],
            vec!["metrics", "--force"],
        ] {
            assert_eq!(fleet(&args, &count.env()).await.status, 2, "{args:?}");
        }
        assert_eq!(count.connections(), 0);
    });
}

#[test]
fn logs_sends_its_filters_without_a_session_and_refuses_bad_ones_before_connecting() {
    run(async {
        let page = json!({
            "epoch": "e1", "next": 7, "skipped": 2, "reset": false,
            "events": [{"seq": 7, "at": "not a time", "kind": "ask", "thread": "t1",
                "slug": "ui-logs", "project": "fleet", "subject": null, "text": "hello"}],
        });
        let server = recording_server_with_result(Some(page));
        let result = fleet(
            &[
                "logs",
                "--thread",
                "t1",
                "--project",
                "fleet",
                "--since",
                "2h",
                "--no-follow",
            ],
            &[
                ("FLEET_SOCKET", text(&server.path)),
                ("FLEET_SESSION_ID", "s1"),
                ("NO_COLOR", "1"),
            ],
        )
        .await;
        assert_eq!(result.status, 0, "{}", result.stderr);
        assert_eq!(
            result.stdout,
            "... 2 earlier events not shown\nnot a time ask ui-logs hello\n"
        );
        assert_eq!(
            server.requests.lock().unwrap()[..],
            [json!({"method": "timeline",
                "params": {"thread": "t1", "project": "fleet", "since": "2h"}})]
        );
        let count = counting_server();
        for args in [
            vec!["logs", "extra"],
            vec!["logs", "daemon", "--thread", "t1"],
            vec!["logs", "daemon", "--since", "1h"],
            vec!["logs", "--thread", ""],
            vec!["logs", "--project", ""],
            vec!["logs", "--since", "0h"],
            vec!["logs", "--since", "1w"],
            vec!["logs", "--follow"],
        ] {
            assert_eq!(fleet(&args, &count.env()).await.status, 2, "{args:?}");
        }
        assert_eq!(count.connections(), 0);
        // This daemon runs, and hangs up: its log is not the answer.
        let cut = fleet(&["logs", "--no-follow"], &count.env()).await;
        assert_eq!(cut.status, 1);
        assert!(
            cut.stderr.starts_with("fleet: daemon unreachable: ")
                && !cut.stderr.contains("fleet logs"),
            "{}",
            cut.stderr
        );
        let dir = temp_dir();
        let missing = fleet(
            &["logs", "--no-follow"],
            &[("FLEET_SOCKET", text(&dir.path().join("none.sock")))],
        )
        .await;
        assert_eq!(missing.status, 1);
        assert!(
            missing.stderr.starts_with("fleet: daemon unreachable: ")
                && missing
                    .stderr
                    .ends_with("; the owner can check `fleet logs daemon --no-follow`\n"),
            "{}",
            missing.stderr
        );
    });
}

#[test]
fn logs_daemon_prints_the_end_of_the_daemon_log() {
    run(async {
        let home = temp_dir();
        let path = fleet::service::daemon_log(home.path());
        let absent = fleet(
            &["logs", "daemon", "--no-follow"],
            &[("HOME", text(home.path()))],
        )
        .await;
        assert_eq!(absent.status, 1);
        assert_eq!(
            absent.stderr,
            format!("fleet: no daemon log at {}\n", path.display())
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "one\ntwo\n").unwrap();
        let result = fleet(
            &["logs", "daemon", "--no-follow"],
            &[("HOME", text(home.path()))],
        )
        .await;
        assert_eq!(result.status, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "one\ntwo\n");
    });
}

// it: tells a daemon log it cannot read from one that is absent
#[test]
fn logs_daemon_tells_an_unreadable_log_from_an_absent_one() {
    run(async {
        let home = temp_dir();
        let path = fleet::service::daemon_log(home.path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A directory in its place fails to read for root too, unlike a mode.
        let folders = [home.path(), Path::new("/proc/self")];
        for folder in folders.into_iter().filter(|folder| folder.exists()) {
            std::os::unix::fs::symlink(folder, &path).unwrap();
            let unreadable = fleet(
                &["logs", "daemon", "--no-follow"],
                &[("HOME", text(home.path()))],
            )
            .await;
            assert_eq!(unreadable.status, 1, "{}", folder.display());
            assert_eq!(unreadable.stdout, "");
            let cause = format!("fleet: cannot read the daemon log at {}: ", path.display());
            assert!(
                unreadable.stderr.starts_with(&cause) && unreadable.stderr.len() > cause.len() + 1,
                "{}",
                unreadable.stderr
            );
            assert!(!unreadable.stderr.contains("no daemon log"));
            fs::remove_file(&path).unwrap();
        }
    });
}

#[derive(Default)]
struct Sink {
    stdout: String,
    stderr: String,
}

impl Output for Sink {
    fn stdout(&mut self, text: &str) {
        self.stdout.push_str(text);
    }

    fn stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }
}

async fn fleet(args: &[&str], env: &[(&str, &str)]) -> Ran {
    let argv: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env: HashMap<String, String> = env
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    tokio::task::spawn_blocking(move || {
        let mut sink = Sink::default();
        let status = fleet_run(&argv, &|name| env.get(name).cloned(), &mut sink);
        Ran {
            status,
            stdout: sink.stdout,
            stderr: sink.stderr,
        }
    })
    .await
    .expect("join fleet")
}

fn failed(stderr: &str) -> Ran {
    Ran {
        status: 1,
        stdout: String::new(),
        stderr: stderr.to_string(),
    }
}

fn text(path: &Path) -> &str {
    path.to_str().expect("utf8 path")
}

struct Daemon {
    daemon: std::rc::Rc<fleet::daemon::daemon::Daemon>,
    socket: PathBuf,
    data_dir: PathBuf,
    _setup: Setup,
    _keep: Vec<tempfile::TempDir>,
}

async fn with_daemon() -> Daemon {
    with_daemon_gh(None).await
}

async fn with_daemon_gh(gh: Option<&str>) -> Daemon {
    let fake_dir = temp_dir();
    let fake = install_fake_harness(fake_dir.path());
    let dir = temp_dir();
    let fleet = write_fleet(FleetFixture {
        toml: Some(
            format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                node_path().display(),
                fake.display(),
                fake.display()
            ) + &gh.map_or_else(String::new, |gh| format!("gh = \"{gh}\"\n")),
        ),
        agents: files(&[
            (
                "alpha.md",
                &agent_file_default("harness:\n  kind: claude\nproject: p1"),
            ),
            ("gamma.md", &agent_file_default("harness:\n  kind: claude")),
        ]),
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                dir.path().display()
            )),
        )]),
    });
    let setup = Setup::with_fleet(fleet);
    let data_dir = setup.data_dir();
    let daemon = start_daemon(setup.options()).await.expect("start daemon");
    Daemon {
        socket: daemon.socket_path.clone(),
        daemon: std::rc::Rc::new(daemon),
        data_dir,
        _setup: setup,
        _keep: vec![fake_dir, dir],
    }
}

impl Daemon {
    async fn stop(self) {
        self.daemon.stop().await.expect("stop");
    }
}

struct Counting {
    path: PathBuf,
    count: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

fn counting_server() -> Counting {
    let dir = temp_dir();
    let path = dir.path().join("count.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            seen.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    Counting {
        path,
        count,
        _dir: dir,
    }
}

impl Counting {
    fn connections(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    fn env(&self) -> [(&str, &str); 1] {
        [("FLEET_SOCKET", text(&self.path))]
    }
}

struct Recording {
    path: PathBuf,
    requests: Arc<Mutex<Vec<Value>>>,
    _dir: tempfile::TempDir,
}

fn recording_server() -> Recording {
    recording_server_with_result(None)
}

fn recording_server_with_result(result: Option<Value>) -> Recording {
    let dir = temp_dir();
    let path = dir.path().join("record.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            seen.lock()
                .expect("lock")
                .push(json!({"method": parsed["method"], "params": parsed.get("params")}));
            let mut stream = &stream;
            let _ = writeln!(
                stream,
                "{}",
                json!({"id": parsed["id"], "ok": true, "result":
                    result.clone().unwrap_or_else(|| {
                        if parsed["params"].get("ids").is_some() {
                            json!({"threads":[],"questions":[]})
                        } else {
                            json!({})
                        }
                    })
                })
            );
        }
    });
    Recording {
        path,
        requests,
        _dir: dir,
    }
}

fn write(dir: &Path, name: &str, content: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, content).expect("write");
    text(&path).to_string()
}

const NOT_SESSION: &str = "fleet: session command refused: the caller is not a fleet session\n";

#[test]
fn hello_prints_an_older_daemons_unknown_method_refusal() {
    run(async {
        let dir = temp_dir();
        let path = dir.path().join("legacy.sock");
        let listener = UnixListener::bind(&path).expect("bind");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("connection");
            let mut line = String::new();
            BufReader::new(&stream)
                .read_line(&mut line)
                .expect("request");
            let request: Value = serde_json::from_str(&line).expect("JSON request");
            assert_eq!(request["method"], "hello");
            writeln!(
                stream,
                "{}",
                json!({"ok": false, "error": "unknown method: hello"})
            )
            .expect("send refusal");
        });
        let response = fleet(&["hello"], &[("FLEET_SOCKET", text(&path))]).await;
        server.join().expect("server");
        assert_eq!(response.status, 1);
        assert_eq!(response.stderr, "fleet: unknown method: hello\n");
        assert!(response.stdout.is_empty());
    });
}

// it: prints the daemon's result as indented JSON and exits 0
#[test]
fn prints_the_daemon_s_result_as_indented_json_and_exits_0() {
    run(async {
        let d = with_daemon().await;
        let env = [("FLEET_SOCKET", text(&d.socket))];
        let status = fleet(&["status"], &env).await;
        assert_eq!(status.status, 0);
        assert_eq!(status.stderr, "");
        let parsed: Value = serde_json::from_str(&status.stdout).expect("json");
        assert_eq!(parsed["pid"], json!(std::process::id()));
        assert_eq!(parsed["paused"], json!(false));
        assert_eq!(
            status.stdout,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&parsed).expect("pretty")
            )
        );
        let paused: Value = serde_json::from_str(&fleet(&["pause"], &env).await.stdout).unwrap();
        assert_eq!(paused, json!({"paused": true}));
        let again: Value = serde_json::from_str(&fleet(&["status"], &env).await.stdout).unwrap();
        assert_eq!(again["paused"], json!(true));
        let resumed: Value = serde_json::from_str(&fleet(&["resume"], &env).await.stdout).unwrap();
        assert_eq!(resumed, json!({"paused": false}));
        assert_eq!(
            fleet(&["fresh"], &env).await,
            failed("fleet: no interlocutor: add agents/chief-of-staff.md\n")
        );
        assert_eq!(
            fleet(&["fresh", "nobody"], &env).await,
            failed("fleet: fresh refused: nobody has no exchange\n")
        );
        let mode: Value = serde_json::from_str(&fleet(&["mode"], &env).await.stdout).unwrap();
        assert_eq!(
            mode,
            json!({"mode": null, "pending": false, "modes": [], "modeError": null, "stale": 0, "moves": {}})
        );
        let unknown = fleet(&["mode", "ghost"], &env).await;
        assert_eq!(unknown.status, 1, "{unknown:?}");
        assert!(
            unknown.stderr.contains("\"ghost\" is not a mode"),
            "{unknown:?}"
        );
        let bare_force = fleet(&["mode", "--force"], &env).await;
        assert_eq!(bare_force.status, 2, "{bare_force:?}");
        assert!(
            bare_force.stderr.contains("--force needs a mode name"),
            "{bare_force:?}"
        );
        d.stop().await;
    });
}

// it: reads the context of the fleet and of a project
#[test]
fn reads_the_context_of_the_fleet_and_of_a_project() {
    run(async {
        let d = with_daemon().await;
        let env = [("FLEET_SOCKET", text(&d.socket))];
        let all: Value = serde_json::from_str(&fleet(&["context"], &env).await.stdout).unwrap();
        assert_eq!(
            all,
            json!({
                "paused": false,
                "project": null,
                "prReviews": null,
                "reviewFollowups": [],
                "handovers": [],
                "projects": [{"slug": "p1", "goal": "First", "repos": []}],
                "agents": [
                    {"name": "alpha", "project": "p1", "lastTick": null},
                    {"name": "gamma", "project": null, "lastTick": null},
                ],
                "consultants": [],
                "asks": [],
                "questions": [],
                "proposals": [],
                "threads": [],
                "tickets": [],
                "reviews": null,
                "self": null,
            })
        );
        let p1: Value =
            serde_json::from_str(&fleet(&["context", "p1"], &env).await.stdout).unwrap();
        for (key, want) in [
            ("slug", json!("p1")),
            ("goal", json!("First")),
            ("repos", json!([])),
        ] {
            assert_eq!(p1["project"][key], want);
        }
        assert_eq!(p1["agents"][0]["name"], json!("alpha"));
        assert_eq!(p1["agents"][0]["project"], json!("p1"));
        assert!(p1.get("projects").is_none());
        assert_eq!(
            fleet(&["context", "p9"], &env).await,
            failed("fleet: unknown project p9; `fleet context` lists the projects\n")
        );
        assert_eq!(fleet(&["context", "--memory"], &env).await.stdout, "null\n");
        d.stop().await;
    });
}

// it: prints the grouped topic list without a model and says when no topic matches
#[test]
fn prints_the_topics_and_refuses_an_unknown_one() {
    run(async {
        let d = with_daemon().await;
        let env = [("FLEET_SOCKET", text(&d.socket)), ("COLUMNS", "80")];
        let all = fleet(&["topo"], &env).await;
        assert_eq!(all.status, 0);
        assert!(all.stdout.starts_with("fleet · "), "{}", all.stdout);
        assert!(all.stdout.contains("Needs you"), "{}", all.stdout);
        let none = fleet(&["topo", "nothing-like-it"], &env).await;
        assert_eq!(
            none,
            Ran {
                status: 1,
                stdout: String::new(),
                stderr: "no topic matches nothing-like-it; no topic is open\n".to_string(),
            }
        );
        d.stop().await;
    });
}

// it: reports refusals and errors on stderr with exit 1
#[test]
fn reports_refusals_and_errors_on_stderr_with_exit_1() {
    run(async {
        let d = with_daemon().await;
        let env = [("FLEET_SOCKET", text(&d.socket))];
        let dir = temp_dir();
        let request = write(dir.path(), "request", "hi");
        assert_eq!(
            fleet(&["ask", "alpha", "--request-file", &request], &env).await,
            failed(NOT_SESSION)
        );
        assert_eq!(
            fleet(&["answer", "ask:x", "--file", &request], &env)
                .await
                .stderr,
            NOT_SESSION
        );
        assert_eq!(
            fleet(&["ask-result", "ask:x"], &env).await.stderr,
            "fleet: unknown ask ask:x\n"
        );
        assert_eq!(
            fleet(&["answer-question", "Q1", "--key", "y"], &env)
                .await
                .stderr,
            "fleet: unknown question Q1\n"
        );
        assert_eq!(
            fleet(
                &["escalate", "Q1", "--text", "Which?", "--recommend", "y"],
                &env
            )
            .await
            .stderr,
            "fleet: unknown question Q1\n"
        );
        assert_eq!(
            fleet(
                &[
                    "escalate",
                    "Q1",
                    "--text",
                    "Which?",
                    "--recommend-text",
                    "Wait"
                ],
                &env
            )
            .await
            .stderr,
            "fleet: unknown question Q1\n"
        );
        assert_eq!(
            fleet(&["answer-worker", "Q1", "--key", "y"], &env).await,
            failed(NOT_SESSION)
        );
        assert_eq!(
            fleet(&["withdraw-question", "Q1"], &env).await,
            failed(NOT_SESSION)
        );
        assert_eq!(
            fleet(&["question", "--text", "Which?", "--coordinator"], &env).await,
            failed(NOT_SESSION)
        );
        assert_eq!(
            fleet(&["thread", "resolve", "t-x"], &env).await,
            failed("fleet: unknown thread t-x; `fleet context` lists the live threads\n")
        );
        assert_eq!(fleet(&["thread", "done"], &env).await, failed(NOT_SESSION));
        assert_eq!(
            fleet(&["note", "--text", "review round 1"], &env).await,
            failed(NOT_SESSION)
        );
        assert_eq!(
            fleet(
                &[
                    "thread",
                    "start",
                    "p1",
                    "--slug",
                    "fix",
                    "--task-file",
                    &request,
                    "--repo",
                    "/nowhere"
                ],
                &env
            )
            .await,
            failed("fleet: /nowhere is not a repo of project p1\n")
        );
        let discussion = fleet(
            &[
                "thread",
                "start",
                "p1",
                "--slug",
                "talk",
                "--task-file",
                &request,
                "--discussion",
            ],
            &env,
        )
        .await;
        assert_eq!(discussion.status, 1);
        let planned = fleet(
            &[
                "thread",
                "start",
                "p1",
                "--slug",
                "gated",
                "--task-file",
                &request,
                "--plan",
            ],
            &env,
        )
        .await;
        assert!(
            !planned.stderr.contains("Unknown option"),
            "{}",
            planned.stderr
        );
        let context: Value =
            serde_json::from_str(&fleet(&["context", "p1"], &env).await.stdout).unwrap();
        assert!(
            context["threads"]
                .as_array()
                .unwrap()
                .iter()
                .any(|thread| thread["slug"] == "gated")
        );
        let failed_thread = context["threads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|thread| thread["slug"] == "talk")
            .expect("thread")
            .clone();
        assert_eq!(failed_thread["kind"], json!("discussion"));
        assert_eq!(failed_thread["state"], json!("failed"));
        let thread_dir = failed_thread["dir"].as_str().unwrap();
        assert!(
            regex::Regex::new(r"/discussions/t[0-9a-z]{9}$")
                .unwrap()
                .is_match(thread_dir),
            "{thread_dir}"
        );
        let id = failed_thread["id"].as_str().unwrap();
        let resolved: Value = serde_json::from_str(
            &fleet(&["thread", "resolve", id, "--no-report"], &env)
                .await
                .stdout,
        )
        .unwrap();
        assert_eq!(
            resolved,
            json!({"thread": id, "resolution": "owner", "kept": null, "report": "no session"})
        );
        let forged = [
            ("FLEET_SOCKET", text(&d.socket)),
            ("FLEET_SESSION_ID", "forged"),
        ];
        let ran = fleet(&["status"], &forged).await;
        assert_eq!(ran.status, 1);
        assert_eq!(
            ran.stderr,
            "fleet: caller claims session forged but is not a fleet session\n"
        );
        let empty = [("FLEET_SOCKET", text(&d.socket)), ("FLEET_SESSION_ID", "")];
        assert_eq!(fleet(&["status"], &empty).await.status, 0);
        d.stop().await;
    });
}

// it: prints the usage on stdout and exits 0 for help
#[test]
fn prints_the_usage_on_stdout_and_exits_0_for_help() {
    run(async {
        let counting = counting_server();
        for args in [
            vec!["--help"],
            vec!["-h"],
            vec!["help"],
            vec!["thread", "--help"],
            vec!["ask", "alpha", "--help"],
        ] {
            let ran = fleet(&args, &counting.env()).await;
            assert_eq!(ran.status, 0, "{args:?}");
            assert_eq!(ran.stderr, "");
            assert!(ran.stdout.starts_with("usage: fleet <command>\n"));
        }
        assert_eq!(counting.connections(), 0);
    });
}

// it: sends terminal-only run with its target, the argv after --, the cwd and the env
#[test]
fn run_sends_the_argv_after_the_separator_the_cwd_and_the_env() {
    run(async {
        let recording = recording_server();
        let env = [("FLEET_SOCKET", text(&recording.path))];
        let ran = fleet(
            &[
                "run",
                "--thread",
                "project/work",
                "--",
                "sh",
                "-c",
                "x --help",
            ],
            &env,
        )
        .await;
        assert_eq!(ran.status, 0, "{}", ran.stderr);
        let seen = recording.requests.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["method"], json!("run"));
        let params = &seen[0]["params"];
        assert_eq!(params["thread"], json!("project/work"));
        assert_eq!(params["command"], json!(["sh", "-c", "x --help"]));
        assert_eq!(
            params["cwd"],
            json!(std::env::current_dir().expect("cwd").to_string_lossy())
        );
        assert_eq!(
            params["env"]["PATH"],
            json!(std::env::var("PATH").expect("PATH"))
        );
        let none = fleet(&["run", "--thread", "project/work"], &env).await;
        assert_eq!(none.status, 2);
        assert!(none.stderr.contains("run takes at least 1 arguments"));
        assert_eq!(recording.requests.lock().unwrap().len(), 1);
        assert_eq!(params.get("resource"), None);
        let missing_target = fleet(&["run", "--", "true"], &env).await;
        assert_eq!(missing_target.status, 2);
        assert!(missing_target.stderr.contains("--thread"));
        let queued = fleet(
            &[
                "run",
                "--thread",
                "project/work",
                "--resource",
                "bench",
                "--",
                "sh",
                "-c",
                "x",
            ],
            &env,
        )
        .await;
        assert_eq!(queued.status, 0, "{}", queued.stderr);
        let seen = recording.requests.lock().unwrap().clone();
        assert_eq!(seen[1]["params"]["resource"], json!("bench"));
        assert_eq!(seen[1]["params"]["command"], json!(["sh", "-c", "x"]));
    });
}

// it: rejects bad usage with exit 2 before connecting
#[test]
fn rejects_bad_usage_with_exit_2_before_connecting() {
    run(async {
        let counting = counting_server();
        let dir = temp_dir();
        let file = write(dir.path(), "f", "x");
        let f = file.as_str();
        let cases: Vec<Vec<&str>> = vec![
            vec![],
            vec!["launch"],
            vec!["status", "extra"],
            vec!["status", "--verbose"],
            vec!["context", "a", "b"],
            vec!["ask", "alpha"],
            vec!["ask", "--request-file", f],
            vec!["ask", "alpha", "--request-file"],
            vec!["ask", "alpha", "t1", "--request", "x"],
            vec!["ask", "thread", "t1"],
            vec!["ask", "thread", "t1", "extra", "--request", "x"],
            vec!["answer", "id"],
            vec!["question"],
            vec!["question", "--text-file", f, "--option", "novalue"],
            vec!["answer-question", "id"],
            vec!["answer-question", "--key", "y"],
            vec!["escalate", "id"],
            vec!["escalate", "id", "--text", "x"],
            vec![
                "escalate",
                "id",
                "--text",
                "x",
                "--recommend",
                "a",
                "--recommend-text",
                "Wait",
            ],
            vec!["escalate", "--text", "x"],
            vec!["escalate", "id", "--text", "x", "--key", "y"],
            vec!["answer-worker", "id"],
            vec!["answer-worker", "id", "--key", "y", "--shows", "x"],
            vec!["note"],
            vec!["note", "extra", "--text", "x"],
            vec!["note", "--text", "x", "--clear"],
            vec!["note", "--text"],
            vec!["withdraw-question"],
            vec!["withdraw-question", "id", "extra"],
            vec!["withdraw-question", "id", "--key", "y"],
            vec!["propose", "--args-file", f, "--summary", "s"],
            vec!["propose", "t", "--summary", "s"],
            vec!["propose", "t", "--args-file", f],
            vec![
                "propose",
                "t",
                "--args-file",
                f,
                "--summary",
                "s",
                "--note",
                "n",
            ],
            vec!["remember"],
            vec!["remember", "--text-file", f, "extra"],
            vec!["remember", "--text-file", f, "--project=yes"],
            vec!["remember", "--text-file", f, "--project", "--shared"],
            vec!["day", "a", "b"],
            vec!["merge"],
            vec!["merge", "a", "b"],
            vec!["day", "--since"],
            vec!["approve"],
            vec!["approve", "a", "b"],
            vec!["reject", "id"],
            vec!["reject", "--reason", "wrong"],
            vec!["settle", "id"],
            vec!["settle", "id", "maybe"],
            vec!["settle", "id", "done", "extra"],
            vec!["review"],
            vec!["review", "a", "b"],
            vec!["react"],
            vec!["react", "u"],
            vec!["react", "a", "b", "--add", "x"],
            vec!["jump", "a", "b"],
            vec!["thread"],
            vec!["thread", "start"],
            vec!["thread", "stop", "p1", "--slug", "s", "--task-file", f],
            vec!["thread", "start", "p1", "--task-file", f],
            vec!["thread", "start", "p1", "--slug", "s"],
            vec!["thread", "start", "p1", "extra", "--slug", "s"],
            vec!["thread", "resolve"],
            vec!["thread", "resolve", "t1", "extra"],
            vec!["thread", "cost"],
            vec!["thread", "cost", "t1", "extra"],
            vec!["thread", "cost", "t1", "--no-report"],
            vec!["thread", "cost", "t1", "--discard"],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "x",
                "--discard",
            ],
            vec!["thread", "sleep"],
            vec!["thread", "sleep", "t1", "--no-report"],
            vec!["thread", "done", "t1"],
            vec!["thread", "done", "--no-report"],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task-file",
                f,
                "--repo",
                "/r",
                "--discussion",
            ],
            vec!["thread", "resolve", "t1", "--discussion"],
            vec!["thread", "resolve", "t1", "--branch", "feat/eng-1-x"],
            vec![
                "thread", "start", "p1", "--slug", "s", "--task", "t", "--pr", "x",
            ],
            vec![
                "thread", "start", "p1", "--slug", "s", "--task", "t", "--pr", "0",
            ],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "t",
                "--pr",
                "https://github.com/o/r/pull/12garbage",
            ],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "t",
                "--pr",
                "http://github.com/o/r/pull/12",
            ],
            vec!["thread", "resolve", "t1", "--pr", "7"],
            vec!["restart", "now"],
            vec!["project"],
            vec!["project", "add"],
            vec![
                "project",
                "remove",
                "p",
                "--goal",
                "g",
                "--harness",
                "pi",
                "--instructions",
                "i",
            ],
            vec![
                "project",
                "add",
                "p",
                "--harness",
                "pi",
                "--instructions",
                "i",
            ],
            vec!["project", "add", "p", "--goal", "g", "--instructions", "i"],
            vec!["project", "add", "p", "--goal", "g", "--harness", "pi"],
            vec![
                "project",
                "add",
                "p",
                "--goal",
                "g",
                "--harness",
                "pi",
                "--instructions",
                "i",
                "--harness-arg",
                "--effort",
            ],
            vec!["thread", "resolve", "t1", "--slug", "s"],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task-file",
                f,
                "--no-report",
            ],
        ];
        let usage = regex::Regex::new(r"(?s)^fleet: .+\nusage: fleet <command>\n").unwrap();
        for args in cases {
            let ran = fleet(&args, &counting.env()).await;
            assert_eq!(ran.status, 2, "{args:?}");
            assert_eq!(ran.stdout, "");
            assert!(usage.is_match(&ran.stderr), "{args:?}: {}", ran.stderr);
        }
        assert_eq!(counting.connections(), 0);
        // Node's own parseArgs messages.
        let unknown = fleet(&["status", "--verbose"], &counting.env()).await;
        assert!(unknown.stderr.starts_with("fleet: Unknown option '--verbose'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--verbose\"\nusage:"));
        let missing = fleet(&["ask", "alpha", "--request-file"], &counting.env()).await;
        assert!(
            missing
                .stderr
                .starts_with("fleet: Option '--request-file <value>' argument missing\n")
        );
        let ambiguous = fleet(
            &["project", "add", "p", "--harness-arg", "--effort"],
            &counting.env(),
        )
        .await;
        assert!(ambiguous.stderr.starts_with("fleet: Option '--harness-arg' argument is ambiguous.\nDid you forget to specify the option argument for '--harness-arg'?\nTo specify an option argument starting with a dash use '--harness-arg=-XYZ'.\nusage:"));
        let positional = fleet(&["question", "Round mean?"], &counting.env()).await;
        assert!(
            positional.stderr.starts_with(
                "fleet: question takes 0 arguments: pass the text with --text <text> or --text-file <path>\n"
            ),
            "{}",
            positional.stderr
        );
        let flag = fleet(&["remember", "--project=yes"], &counting.env()).await;
        assert!(
            flag.stderr
                .starts_with("fleet: Option '--project' does not take an argument\n")
        );
    });
}

// it: a usage error prints the usage of its own command, and the whole list only when no command is given
#[test]
fn a_usage_error_prints_the_usage_of_its_own_command_only() {
    run(async {
        let counting = counting_server();
        let cases: [(&[&str], &str); 9] = [
            (
                &["nope"],
                "fleet: unknown command nope\nusage: fleet <command>\n`fleet --help` lists every command\n",
            ),
            (
                &["--json", "logs"],
                "fleet: unknown command --json\nusage: fleet <command>\n`fleet --help` lists every command\n",
            ),
            (
                &["note"],
                "fleet: note needs --text <text> or --clear, not both\nusage: fleet <command>\n  note (--text <text> | --clear)\n",
            ),
            (
                &["--compact", "ask-result"],
                "fleet: ask-result takes 1 argument\nusage: fleet <command>\n  ask-result <ask-id>\n",
            ),
            (
                &["thread", "cost"],
                "fleet: thread cost needs a second argument\nusage: fleet <command>\n  thread cost <thread>\n",
            ),
            (
                &["ask", "--pretty", "thread"],
                "fleet: missing --request or --request-file\nusage: fleet <command>\n  ask <agent> (--request <text> | --request-file <path>) [--wait]\n  ask thread <thread> (--request <text> | --request-file <path>) [--wait]\n",
            ),
            (
                &["ask", "thread"],
                "fleet: missing --request or --request-file\nusage: fleet <command>\n  ask <agent> (--request <text> | --request-file <path>) [--wait]\n  ask thread <thread> (--request <text> | --request-file <path>) [--wait]\n",
            ),
            (
                &["logs daemon"],
                "fleet: unknown command logs daemon\nusage: fleet <command>\n`fleet --help` lists every command\n",
            ),
            (
                &["queue", "nope"],
                "fleet: queue expects no argument, remove <item-id>, max <name> <n> or hold <name> on|off\nusage: fleet <command>\n  queue\n  queue remove <item-id>\n  queue max <name> <n>\n  queue hold <name> on|off\n",
            ),
        ];
        for (args, stderr) in cases {
            let ran = fleet(args, &counting.env()).await;
            assert_eq!(ran.status, 2, "{args:?}");
            assert_eq!(ran.stderr, stderr, "{args:?}");
        }
        for args in [
            &["order", "start"][..],
            &["order", "show", "o1", "--reason", "x"],
            &["order", "abandon", "o1"],
            &["order", "plan", "o1"],
            &[
                "order", "start", "p1", "--slug", "s", "--task", "t", "--reason", "x",
            ],
            &["order", "close", "o1"],
        ] {
            assert_eq!(fleet(args, &counting.env()).await.status, 2, "{args:?}");
        }
        let bare = fleet(&[], &counting.env()).await;
        assert_eq!(bare.status, 2);
        assert_eq!(
            bare.stderr,
            format!("fleet: missing command\n{}\n", fleet::cli::run::USAGE)
        );
        assert_eq!(counting.connections(), 0);
    });
}

// it: takes the text of ask, thread start, answer, question and remember inline or from a file, never both
#[test]
fn takes_the_text_of_ask_thread_start_answer_question_and_remember_inline_or_from_a_file_never_both()
 {
    run(async {
        let recording = recording_server();
        let env = [("FLEET_SOCKET", text(&recording.path))];
        let dir = temp_dir();
        let file = write(dir.path(), "text", "from a file");
        let f = file.as_str();
        let cases: Vec<Vec<&str>> = vec![
            vec!["ask", "alpha", "--request", "is PR 4 green?"],
            vec!["ask", "alpha", "--request-file", f],
            vec!["ask", "thread", "t1", "--request", "how far?"],
            vec!["thread", "start", "p1", "--slug", "s", "--task", "add mean"],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "add mean",
                "--branch",
                "feat/eng-1-mean",
                "--model",
                "opus",
                "--effort",
                "high",
            ],
            vec![
                "thread", "start", "p1", "--slug", "s", "--task", "fix ci", "--pr", "8700",
            ],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "fix ci",
                "--pr",
                "https://github.com/Tonours/Fleet/pull/8700/files",
            ],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "t",
                "--profile",
                "pi-glm",
            ],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "s",
                "--task",
                "t",
                "--profile",
                "fable-medium",
                "--implement-profile",
                "sonnet-medium",
            ],
            vec![
                "thread",
                "handover",
                "t1",
                "--step",
                "Review.",
                "--profile",
                "claude-deep",
            ],
            vec!["thread", "handover", "t1", "--cancel"],
            vec!["answer", "a1", "--text", "42"],
            vec!["answer-question", "q1", "--key=-x"],
            vec!["answer-question", "q1", "--text", "go", "--seen", "S1"],
            vec![
                "answer-question",
                "q1",
                "--key",
                "yes",
                "--text",
                "Two decimals.",
            ],
            vec!["question", "--text", "Round mean?", "--option", "yes=Yes"],
            vec![
                "remember",
                "--text",
                "Helpers are one per file",
                "--project",
            ],
            vec!["remember", "--text", "Staging resets nightly", "--shared"],
            vec!["day"],
            vec!["day", "ops-x", "--since", "2026-11-04T08:00:00Z"],
            vec!["merge", "https://github.com/tonours/fleet/pull/7"],
            vec![
                "project",
                "add",
                "p",
                "--goal",
                "Ship",
                "--harness",
                "pi",
                "--instructions-file",
                f,
            ],
            vec![
                "project",
                "add",
                "gateway",
                "--goal",
                "Build it",
                "--harness",
                "claude",
                "--model",
                "sonnet",
                "--harness-arg=--effort",
                "--harness-arg=high",
                "--repo",
                "/r/a",
                "--repo",
                "/r/b",
                "--dir",
                "/w/gateway",
                "--instructions",
                "Read AGENTS.md.",
            ],
            vec!["restart"],
            vec!["config", "show", "fleet.toml"],
            vec!["config", "put", "agents/beta.md", "--from", f],
            vec!["config", "remove", "projects/p.md"],
        ];
        for args in cases {
            let run = fleet(&args, &env).await;
            assert_eq!(run.status, 0, "{args:?}: {}", run.stderr);
        }
        let seen = recording.requests.lock().unwrap().clone();
        let expected = vec![
            json!({"method": "ask", "params": {"to": "alpha", "request": "is PR 4 green?", "wait": false}}),
            json!({"method": "ask", "params": {"to": "alpha", "request": "from a file", "wait": false}}),
            json!({"method": "ask-thread", "params": {"thread": "t1", "request": "how far?", "wait": false}}),
            json!({"method": "thread-start", "params": {"project": "p1", "slug": "s", "task": "add mean"}}),
            json!({"method": "thread-start", "params": {"project": "p1", "slug": "s", "task": "add mean", "branch": "feat/eng-1-mean", "model": "opus", "effort": "high"}}),
            json!({"method": "thread-start", "params": {"project": "p1", "slug": "s", "task": "fix ci", "pr": 8700}}),
            json!({"method": "thread-start", "params": {"project": "p1", "slug": "s", "task": "fix ci", "pr": 8700, "prRepo": "tonours/fleet"}}),
            json!({"method": "thread-start", "params": {"project": "p1", "slug": "s", "task": "t", "profile": "pi-glm"}}),
            json!({"method": "thread-start", "params": {"project": "p1", "slug": "s", "task": "t", "profile": "fable-medium", "implementProfile": "sonnet-medium"}}),
            json!({"method": "thread-handover", "params": {"id": "t1", "step": "Review.", "profile": "claude-deep"}}),
            json!({"method": "thread-handover", "params": {"id": "t1", "cancel": true}}),
            json!({"method": "answer", "params": {"id": "a1", "answer": "42"}}),
            json!({"method": "answer-question", "params": {"id": "q1", "key": "-x"}}),
            json!({"method": "answer-question", "params": {"id": "q1", "text": "go", "seen": "S1"}}),
            json!({"method": "answer-question", "params": {"id": "q1", "key": "yes", "text": "Two decimals."}}),
            json!({"method": "question", "params": {"text": "Round mean?", "options": [{"key": "yes", "label": "Yes"}]}}),
            json!({"method": "remember", "params": {"text": "Helpers are one per file", "scope": "project"}}),
            json!({"method": "remember", "params": {"text": "Staging resets nightly", "scope": "shared"}}),
            json!({"method": "day", "params": {}}),
            json!({"method": "day", "params": {"specialist": "ops-x", "since": "2026-11-04T08:00:00Z"}}),
            json!({"method": "merge", "params": {"pr": "https://github.com/tonours/fleet/pull/7"}}),
            json!({"method": "project-add", "params": {"slug": "p", "goal": "Ship", "threadHarness": {"kind": "pi"}, "instructions": "from a file"}}),
            json!({"method": "project-add", "params": {"slug": "gateway", "goal": "Build it", "threadHarness": {"kind": "claude", "model": "sonnet", "args": ["--effort", "high"]}, "instructions": "Read AGENTS.md.", "repos": ["/r/a", "/r/b"], "dir": "/w/gateway"}}),
            json!({"method": "restart", "params": null}),
            json!({"method": "config-show", "params": {"file": "fleet.toml"}}),
            json!({"method": "config-put", "params": {"file": "agents/beta.md", "content": "from a file"}}),
            json!({"method": "config-remove", "params": {"file": "projects/p.md"}}),
        ];
        assert_eq!(seen, expected);
        let both = "give --request or --request-file, not both";
        let cases: Vec<(Vec<&str>, &str)> = vec![
            (
                vec!["ask", "alpha", "--request", "x", "--request-file", f],
                both,
            ),
            (
                vec!["question", "--option", "y=Y"],
                "missing --text or --text-file",
            ),
            (
                vec!["answer", "a1", "--text", ""],
                "answer must be 1 to 131072 bytes",
            ),
            (
                vec![
                    "project",
                    "add",
                    "p",
                    "--goal",
                    "g",
                    "--harness",
                    "pi",
                    "--instructions",
                    "i",
                    "--instructions-file",
                    f,
                ],
                "give --instructions or --instructions-file, not both",
            ),
            (vec!["config", "put", "fleet.toml"], "missing --from"),
            (
                vec!["config", "show", "fleet.toml", "--from", f],
                "--from is for config put",
            ),
            (
                vec!["config", "edit", "fleet.toml"],
                "unknown config command edit",
            ),
        ];
        for (args, message) in cases {
            let ran = fleet(&args, &env).await;
            assert_eq!(
                ran.stderr.lines().next(),
                Some(format!("fleet: {message}").as_str())
            );
        }
    });
}

// it: refuses unreadable and oversized input files before connecting
#[test]
fn refuses_unreadable_and_oversized_input_files_before_connecting() {
    run(async {
        let counting = counting_server();
        let env = counting.env();
        let dir = temp_dir();
        let missing = text(&dir.path().join("missing")).to_string();
        let big = write(dir.path(), "big", &"a".repeat(131073));
        let empty = write(dir.path(), "empty", "");
        let dir_text = text(dir.path()).to_string();
        assert_eq!(
            fleet(&["ask", "alpha", "--request-file", &missing], &env).await,
            failed(&format!("fleet: cannot read {missing}: ENOENT\n"))
        );
        assert_eq!(
            fleet(&["question", "--text-file", &dir_text], &env)
                .await
                .stderr,
            format!("fleet: cannot read {dir_text}: EISDIR\n")
        );
        assert_eq!(
            fleet(&["ask", "alpha", "--request-file", &big], &env)
                .await
                .stderr,
            "fleet: ask request must be 1 to 131072 bytes\n"
        );
        assert_eq!(
            fleet(&["answer", "id", "--file", &big], &env).await.stderr,
            "fleet: answer must be 1 to 131072 bytes\n"
        );
        assert_eq!(
            fleet(&["answer", "id", "--file", &empty], &env)
                .await
                .stderr,
            "fleet: answer must be 1 to 131072 bytes\n"
        );
        assert_eq!(counting.connections(), 0);
    });
}

// it: refuses unreadable, non-JSON and out-of-bounds proposal and memory inputs before connecting
#[test]
fn refuses_unreadable_non_json_and_out_of_bounds_proposal_and_memory_inputs_before_connecting() {
    run(async {
        let counting = counting_server();
        let env = counting.env();
        let dir = temp_dir();
        let d = dir.path();
        let valid = write(d, "valid.json", "{\"body\": \"hi\"}");
        let broken = write(d, "broken.json", "{nope");
        let big = write(
            d,
            "big.json",
            &serde_json::to_string(&"x".repeat(131071)).unwrap(),
        );
        let spaced = write(
            d,
            "spaced.json",
            &format!(" {} ", serde_json::to_string(&"x".repeat(131070)).unwrap()),
        );
        let missing = text(&d.join("missing.json")).to_string();
        let propose = |args: String, preconditions: Option<String>| async move {
            let mut argv = vec![
                "propose".to_string(),
                "gh.comment".to_string(),
                "--args-file".to_string(),
                args,
                "--summary".to_string(),
                "s".to_string(),
            ];
            if let Some(path) = preconditions {
                argv.push("--preconditions-file".to_string());
                argv.push(path);
            }
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            fleet(&refs, &env).await
        };
        let reason = "Expected property name or '}' in JSON at position 1 (line 1 column 2)";
        assert_eq!(
            propose(missing.clone(), None).await,
            failed(&format!("fleet: cannot read {missing}: ENOENT\n"))
        );
        assert_eq!(
            propose(broken.clone(), None).await,
            failed(&format!("fleet: {broken} is not JSON: {reason}\n"))
        );
        assert_eq!(
            propose(big.clone(), None).await,
            failed("fleet: proposal args must be 1 to 131072 bytes\n")
        );
        assert_eq!(
            propose(valid.clone(), Some(missing.clone())).await,
            failed(&format!("fleet: cannot read {missing}: ENOENT\n"))
        );
        assert_eq!(
            propose(valid.clone(), Some(broken.clone())).await,
            failed(&format!("fleet: {broken} is not JSON: {reason}\n"))
        );
        assert_eq!(
            propose(valid.clone(), Some(big.clone())).await,
            failed("fleet: preconditions must be 1 to 131072 bytes\n")
        );
        let remember =
            |path: String| async move { fleet(&["remember", "--text-file", &path], &env).await };
        assert_eq!(
            remember(write(d, "empty", "")).await,
            failed("fleet: memory text must be 1 to 4096 bytes\n")
        );
        assert_eq!(
            remember(write(d, "long", &"é".repeat(2049))).await,
            failed("fleet: memory text must be 1 to 4096 bytes\n")
        );
        assert_eq!(
            remember(missing.clone()).await,
            failed(&format!("fleet: cannot read {missing}: ENOENT\n"))
        );
        let q = write(d, "q", &"x".repeat(65537));
        assert_eq!(
            fleet(&["question", "--text-file", &q], &env).await,
            failed("fleet: question text must be 1 to 65536 bytes\n")
        );
        let q0 = write(d, "q0", "");
        assert_eq!(
            fleet(&["question", "--text-file", &q0], &env).await,
            failed("fleet: question text must be 1 to 65536 bytes\n")
        );
        assert_eq!(counting.connections(), 0);
        propose(spaced, None).await;
        remember(write(d, "full", &"é".repeat(2048))).await;
        let q1 = write(d, "q1", &"x".repeat(65536));
        fleet(&["question", "--text-file", &q1], &env).await;
        assert_eq!(counting.connections(), 3);
    });
}

#[test]
fn index_output_stays_under_the_byte_cap_with_pretty_requested() {
    use fleet::daemon::coordination_context::INDEX_BYTES;
    use fleet::json::{js_stringify, js_stringify_pretty};

    let view = json!({"threads": (0..120).map(|i| json!({
        "id":format!("t{i:09}"),"payload":"x".repeat(130),"labels":["a","b","c","d"],
    })).collect::<Vec<_>>()});
    let compact = js_stringify(&view);
    assert!(compact.len() < INDEX_BYTES);
    assert!(js_stringify_pretty(&view).len() >= INDEX_BYTES);
    run(async {
        let server = recording_server_with_result(Some(view));
        let env = [("FLEET_SOCKET", text(&server.path))];
        let actual = fleet(&["context", "--index", "--pretty"], &env).await;
        assert_eq!(actual.status, 0, "{}", actual.stderr);
        assert_eq!(actual.stdout, format!("{compact}\n"));
    });
}

#[test]
fn index_read_commands_recover_only_the_callers_full_context_rows() {
    index_reads_recover_full_rows("chief");
}

#[test]
fn index_read_commands_recover_the_full_context_rows_of_a_worker() {
    index_reads_recover_full_rows("worker");
}

fn index_reads_recover_full_rows(caller: &str) {
    use fleet::storage::db::{
        NewQuestion, NewThread, PaneFields, QuestionFrom, ThreadFields, ThreadState,
    };

    run(async {
        let d = with_daemon().await;
        let storage = open_storage(d.data_dir.join("fleet.sqlite")).unwrap();
        for i in 0..101 {
            let id = format!("t{i:09}");
            storage
                .record_thread(&NewThread {
                    id: id.clone(),
                    project: "p1".into(),
                    slug: format!("topic-{i}"),
                    repo: None,
                    dir: format!("/tmp/{id}"),
                    task: "fixture".into(),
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
            let state = match i {
                0 => ThreadState::Working,
                1 => ThreadState::Sleeping,
                2 | 100 => ThreadState::Resolved,
                _ => ThreadState::Failed,
            };
            let session_id = (i == 0).then(|| "worker".to_string());
            if let Some(session_id) = &session_id {
                storage
                    .begin_session(
                        session_id,
                        d.daemon.run.id,
                        "claude",
                        Some(&PaneFields {
                            agent_name: "worker".into(),
                            cwd: format!("/tmp/{id}"),
                            thread: Some(id.clone()),
                        }),
                        None,
                        None,
                        None,
                    )
                    .unwrap();
            }
            storage
                .set_thread_state(
                    &id,
                    state,
                    &ThreadFields {
                        session_id,
                        error: Some("diagnostic".into()),
                    },
                )
                .unwrap();
            if matches!(i, 2 | 100) {
                storage.set_thread_kept(&id, Some("worktree")).unwrap();
            }
            storage
                .record_question(&NewQuestion {
                    id: format!("qe{i:064}"),
                    from: QuestionFrom::Thread(if i == 100 { "t000000003".into() } else { id }),
                    project: Some("p1".into()),
                    chain: format!("chain-{i}"),
                    digest: format!("digest-{i}"),
                    text: "question ".repeat(800),
                    options: Vec::new(),
                    session_id: None,
                    created_at: "2026-11-25T08:00:00Z".into(),
                })
                .unwrap();
        }
        storage
            .begin_session(
                "chief",
                d.daemon.run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "chief-of-staff".into(),
                    cwd: "/tmp/chief".into(),
                    thread: None,
                }),
                Some("chief-of-staff"),
                None,
                None,
            )
            .unwrap();

        let pid = std::process::id() as i32;
        let start = fleet::peer::native::process_info(pid)
            .unwrap()
            .started_at_ms;
        storage
            .set_session_process(caller, i64::from(pid), Some(start))
            .unwrap();
        let env = [
            ("FLEET_SOCKET", text(&d.socket)),
            ("FLEET_SESSION_ID", caller),
        ];
        let full = fleet(&["context", "p1"], &env).await;
        assert_eq!(full.status, 0, "{}", full.stderr);
        let full: Value = serde_json::from_str(&full.stdout).unwrap();
        assert!(full.get("indexTotals").is_none());
        let indexed = fleet(&["context", "p1", "--index"], &env).await;
        assert_eq!(indexed.status, 0, "{}", indexed.stderr);
        let index: Value = serde_json::from_str(&indexed.stdout).unwrap();
        assert_eq!(
            index["unlisted"]["threads"],
            json!({"total":101,"listed":100})
        );
        assert_eq!(
            index["unlisted"]["questions"],
            json!({"total":101,"listed":100})
        );
        let command = index["indexReads"]["byId"].as_str().unwrap();
        let mut ids: Vec<_> = index["threadStubs"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| group["ids"].as_array().unwrap())
            .chain(
                index["threads"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| &row["id"]),
            )
            .chain(
                index["questions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| &row["id"]),
            )
            .map(|id| id.as_str().unwrap())
            .collect();
        assert_eq!(ids.len(), 200);
        assert!(
            index["threadStubs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["state"] == "resolved")
        );
        ids.push("99999999999999999999999999");
        assert!(ids.iter().any(|id| id.len() == 66));
        for batch in ids.chunks(10) {
            let batch = batch.join(",");
            let call = command.replace("<id>[,<id>...]", &batch);
            let args: Vec<_> = call.split_whitespace().skip(1).collect();
            let picked = fleet(&args, &env).await;
            assert_eq!(picked.status, 0, "{}", picked.stderr);
            let picked: Value = serde_json::from_str(&picked.stdout).unwrap();
            for key in ["threads", "questions"] {
                let expected = full[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| batch.split(',').any(|id| row["id"] == id))
                    .collect::<Vec<_>>();
                assert_eq!(picked[key], json!(expected), "{caller} {batch} {key}");
            }
        }
        storage
            .set_session_process(caller, i64::from(pid), None)
            .unwrap();
        d.stop().await;
    });
}
// it: runs the owner's proposal commands against the daemon
#[test]
fn runs_the_owner_s_proposal_commands_against_the_daemon() {
    run(async {
        let d = with_daemon().await;
        let env = [("FLEET_SOCKET", text(&d.socket))];
        let dir = temp_dir();
        let args = write(dir.path(), "args.json", "{}");
        assert_eq!(
            fleet(
                &[
                    "propose",
                    "gh.comment",
                    "--args-file",
                    &args,
                    "--summary",
                    "s"
                ],
                &env
            )
            .await,
            failed(NOT_SESSION)
        );
        assert_eq!(
            fleet(&["remember", "--text-file", &args, "--project"], &env).await,
            failed(NOT_SESSION)
        );
        for command in [
            vec!["approve", "P1"],
            vec!["reject", "P1", "--reason", "wrong", "--note", "no"],
            vec!["settle", "P1", "done"],
        ] {
            assert_eq!(
                fleet(&command, &env).await,
                failed("fleet: unknown proposal P1\n"),
                "{}",
                command[0]
            );
        }
        assert_eq!(
            fleet(&["reject", "P1", "--reason", "meh"], &env).await,
            failed("fleet: reason must be one of wrong, unneeded, style, other\n")
        );
        assert_eq!(
            fleet(&["jump"], &env).await,
            failed("fleet: no pane session needs you\n")
        );
        assert_eq!(
            fleet(&["jump", "nope"], &env).await,
            failed("fleet: no open pane session nope\n")
        );
        d.stop().await;
    });
}

const DEFAULT_DATA_DIR: &str = if cfg!(target_os = "linux") {
    ".local/share/fleet"
} else {
    "Library/Application Support/fleet"
};

// it: names the socket it cannot reach, from FLEET_SOCKET, FLEET_DATA_DIR or the default
#[test]
fn names_the_socket_it_cannot_reach_from_fleet_socket_fleet_data_dir_or_the_default() {
    run(async {
        let dir = temp_dir();
        let d = text(dir.path()).to_string();
        let a = format!("{d}/a.sock");
        let data = format!("{d}/data");
        type Case<'a> = (Vec<(&'a str, String)>, String, bool);
        let cases: Vec<Case> = vec![
            (vec![("FLEET_SOCKET", a.clone())], a.clone(), false),
            (
                vec![("FLEET_DATA_DIR", data.clone())],
                format!("{data}/fleet.sock"),
                false,
            ),
            (
                vec![("HOME", d.clone())],
                format!("{d}/{DEFAULT_DATA_DIR}/fleet.sock"),
                true,
            ),
        ];
        for (env, socket, spawned) in cases {
            let borrowed: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let (status, stderr) = if spawned {
                let owned: Vec<(String, String)> = env
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect();
                let ran = capture(Path::new(env!("CARGO_BIN_EXE_fleet")), &["status"], &owned);
                (ran.status.unwrap_or(-1), ran.stderr)
            } else {
                let ran = fleet(&["status"], &borrowed).await;
                (ran.status, ran.stderr)
            };
            assert_eq!(status, 1);
            let pattern = format!(
                "^fleet: cannot reach the fleet daemon at {}: .*ENOENT.*; the owner can check `fleet logs daemon --no-follow`\n$",
                regex::escape(&socket)
            );
            assert!(
                regex::Regex::new(&pattern).unwrap().is_match(&stderr),
                "{stderr}"
            );
        }
    });
}

// it: runs directly through its shebang and through the daemon's wrapper
#[test]
fn runs_directly_through_its_shebang_and_through_the_daemon_s_wrapper() {
    run(async {
        let d = with_daemon().await;
        let env = vec![("FLEET_SOCKET".to_string(), text(&d.socket).to_string())];
        let wrapper = d.data_dir.join("bin").join("fleet");
        for command in [PathBuf::from(env!("CARGO_BIN_EXE_fleet")), wrapper] {
            let (command_for_thread, env) = (command.clone(), env.clone());
            let ran = tokio::task::spawn_blocking(move || {
                capture(&command_for_thread, &["status"], &env)
            })
            .await
            .expect("join");
            assert_eq!(ran.status, Some(0), "{}", command.display());
            let parsed: Value = serde_json::from_str(&ran.stdout).expect("json");
            assert_eq!(parsed["pid"], json!(std::process::id()));
        }
        d.stop().await;
    });
}

#[test]
fn parses_follow_handback_steer_stop_and_recall_and_refuses_conflicting_selectors() {
    run(async {
        let server = recording_server();
        let env = [("FLEET_SOCKET", text(&server.path))];
        let cases: Vec<(Vec<&str>, Value)> = vec![
            (
                vec![
                    "thread", "follow", "t1", "--source", "slack", "--key", "D1:1.0",
                ],
                json!({"method":"thread-follow","params":{"id":"t1","source":"slack","key":"D1:1.0"}}),
            ),
            (
                vec![
                    "thread", "handback", "t1", "--source", "github", "--key", "o/r#1",
                ],
                json!({"method":"thread-handback","params":{"id":"t1","source":"github","key":"o/r#1"}}),
            ),
            (
                vec!["thread", "cost", "t1"],
                json!({"method":"thread-cost","params":{"id":"t1"}}),
            ),
            (
                vec!["thread", "sleep", "t1"],
                json!({"method":"thread-sleep","params":{"id":"t1"}}),
            ),
            (
                vec!["thread", "steer", "t1", "--request", "Change direction"],
                json!({"method":"thread-steer","params":{"id":"t1","request":"Change direction"}}),
            ),
            (
                vec!["job", "stop", "j1"],
                json!({"method":"job-stop","params":{"id":"j1"}}),
            ),
            (
                vec!["review", "https://github.com/o/r/pull/7"],
                json!({"method":"review","params":{"url":"https://github.com/o/r/pull/7"}}),
            ),
            (
                vec![
                    "react",
                    "https://acme.slack.com/archives/C01/p1796749589800259",
                    "--remove",
                    "a",
                    "--add",
                    "b",
                    "--add",
                    "c",
                ],
                json!({"method":"react","params":{
                    "url":"https://acme.slack.com/archives/C01/p1796749589800259",
                    "add":["b","c"],"remove":["a"]}}),
            ),
            (
                vec!["react", "u", "--add", "b"],
                json!({"method":"react","params":{"url":"u","add":["b"],"remove":[]}}),
            ),
            (
                vec!["note", "--text", "review round 1"],
                json!({"method":"note","params":{"text":"review round 1"}}),
            ),
            (
                vec!["note", "--clear"],
                json!({"method":"note","params":{"clear":true}}),
            ),
            (
                vec!["schedule", "show", "agent:alpha:brief"],
                json!({"method":"schedule-show","params":{"id":"agent:alpha:brief"}}),
            ),
            (
                vec![
                    "schedule",
                    "edit",
                    "agent:alpha:brief",
                    "--revision=abc",
                    r#"--changes={"catchUp":"skip"}"#,
                ],
                json!({"method":"schedule-edit","params":{"id":"agent:alpha:brief","revision":"abc","changes":{"catchUp":"skip"}}}),
            ),
            (
                vec!["automation", "list"],
                json!({"method":"automation-list","params":null}),
            ),
            (
                vec!["automation", "acknowledge", "ev1"],
                json!({"method":"automation-acknowledge","params":{"event":"ev1"}}),
            ),
            (
                vec!["ahead", "list"],
                json!({"method":"ahead-list","params":null}),
            ),
            (
                vec!["ahead", "show", "a1"],
                json!({"method":"ahead-show","params":{"id":"a1"}}),
            ),
            (
                vec!["ahead", "cancel", "a1"],
                json!({"method":"ahead-cancel","params":{"id":"a1"}}),
            ),
            (
                vec!["ahead", "retry", "a1"],
                json!({"method":"ahead-retry","params":{"id":"a1"}}),
            ),
            (
                vec!["ahead", "settle", "a1"],
                json!({"method":"ahead-settle","params":{"id":"a1"}}),
            ),
            (
                vec!["ahead", "publish", "a1", "--head", "abc"],
                json!({"method":"ahead-publish","params":{"id":"a1","head":"abc"}}),
            ),
            (
                vec!["context", "--index"],
                json!({"method":"context","params":{"index":true}}),
            ),
            (
                vec!["context", "p1", "--index"],
                json!({"method":"context","params":{"project":"p1","index":true}}),
            ),
            (
                vec!["context", "--thread", "t1"],
                json!({"method":"context","params":{"thread":"t1"}}),
            ),
            (
                vec!["context", "--event", "e1"],
                json!({"method":"context","params":{"event":"e1"}}),
            ),
            (
                vec!["context", "--proposal", "pr1"],
                json!({"method":"context","params":{"proposal":"pr1"}}),
            ),
            (
                vec!["context", "--question", "q1"],
                json!({"method":"context","params":{"question":"q1"}}),
            ),
            (
                vec!["context", "p1", "--ids", "t1,q1"],
                json!({"method":"context","params":{"project":"p1","ids":"t1,q1"}}),
            ),
            (
                vec!["context", "--memory"],
                json!({"method":"context","params":{"memory":true}}),
            ),
        ];
        for (args, _) in &cases {
            let run = fleet(args, &env).await;
            assert_eq!(run.status, 0, "{args:?}: {}", run.stderr);
        }
        assert_eq!(
            *server.requests.lock().expect("requests"),
            cases
                .into_iter()
                .map(|(_, expected)| expected)
                .collect::<Vec<_>>()
        );
        for args in [
            vec![
                "thread", "start", "p1", "--slug", "x", "--task", "x", "--source", "github",
            ],
            vec![
                "thread",
                "start",
                "p1",
                "--slug",
                "x",
                "--task",
                "x",
                "--request",
                "ignored",
            ],
            vec!["context", "p1", "--thread", "t1"],
            vec!["context", "--index", "--thread", "t1"],
            vec!["context", "--index", "--event", "e1"],
            vec!["context", "--index", "--proposal", "pr1"],
            vec!["context", "--index", "--question", "q1"],
            vec!["context", "--thread", "t1", "--event", "e1"],
            vec!["context", "--proposal", "pr1", "--question", "q1"],
            vec!["context", "p1", "--proposal", "pr1"],
            vec!["context", "p1", "--memory"],
            vec!["context", "--memory", "--index"],
            vec!["context", "--memory", "--thread", "t1"],
            vec!["context", "--memory", "--proposal", "pr1"],
            vec!["context", "--memory", "--question", "q1"],
            vec!["context", "--ids", "t1", "--index"],
            vec!["context", "--ids", "t1", "--question", "q1"],
            vec!["context", "--ids", "t1,,q1"],
            vec!["context", "--ids", "a,b,c,d,e,f,g,h,i,j,k"],
            vec![
                "thread", "follow", "t1", "--source", "slack", "--key", "x", "--model", "sonnet",
            ],
            vec![
                "schedule",
                "edit",
                "recap:prs",
                "--revision=abc",
                "--changes=[]",
            ],
            vec!["schedule", "edit", "recap:prs", "--changes={}"],
            vec!["schedule", "show", "recap:prs", "--revision=abc"],
            vec!["job", "start", "j1"],
            vec!["ahead", "publish", "a1"],
            vec!["ahead", "list", "a1"],
            vec!["ahead", "retry", "a1", "--head", "abc"],
        ] {
            assert_eq!(fleet(&args, &env).await.status, 2, "{args:?}");
        }
    });
}

#[test]
fn metrics_daemon_reads_records_and_compares_github_without_writes() {
    run(async {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir();
        let gh = dir.path().join("gh");
        let calls = dir.path().join("calls");
        let left = dir.path().join("left");
        fs::write(&gh, format!(r#"#!/bin/sh
printf '%s\n' "$*" >> '{}'
case "$*" in
  'api --method GET repos/O/R/pulls/1/reviews/11')
    printf '%s\n' '{{"state":"APPROVED","commit_id":"head","user":{{"login":"owner"}},"html_url":"https://github.com/O/R/pull/1#pullrequestreview-11","submitted_at":"2099-01-01T00:00:00.000Z"}}' ;;
  'api --method GET repos/O/R/pulls/2/reviews/12')
    printf '%s\n' '{{"state":"CHANGES_REQUESTED","commit_id":"head","user":{{"login":"owner"}},"html_url":"https://github.com/O/R/pull/2#pullrequestreview-12","submitted_at":"2099-01-01T00:00:00.000Z"}}' ;;
  'api --method GET repos/O/R/pulls/3/reviews/13')
    sleep 20 & echo $! > '{}'; exit 0 ;;
  'api --method GET repos/O/R/pulls/5/reviews/15')
    exec yes x ;;
  *) exit 1 ;;
esac
"#, calls.display(), left.display())).unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let d = with_daemon_gh(Some(text(&gh))).await;
        let env = [("FLEET_SOCKET", text(&d.socket))];
        // Only isolated fixture storage is opened; no live daemon or user files.
        let db = rusqlite::Connection::open(d.data_dir.join("fleet.sqlite")).unwrap();
        let at = fleet::time::iso_string(fleet::time::now_ms() - 1000);
        for (thread, number, url) in [
            (
                "match",
                1,
                "https://github.com/O/R/pull/1#pullrequestreview-11",
            ),
            (
                "mismatch",
                2,
                "https://github.com/O/R/pull/2#pullrequestreview-12",
            ),
            (
                "unavailable",
                3,
                "https://github.com/O/R/pull/3#pullrequestreview-13",
            ),
            ("bad-link", 4, "https://evil.test/x#pullrequestreview-14"),
            (
                "flood",
                5,
                "https://github.com/O/R/pull/5#pullrequestreview-15",
            ),
        ] {
            db.execute("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,reacted_at,result) VALUES (?1,'',?1,?1,'O/R',?2,'head','owner',0,0,?3,?3,?4)",
                rusqlite::params![thread,number,at,json!({"verdict":"approved","review_url":url}).to_string()]).unwrap();
        }
        // Review 13's gh exits but leaves a child holding its pipes: the
        // metrics deadline still answers before the CLI's timeout.
        let started = std::time::Instant::now();
        let result = fleet(&["metrics", "--since", "7d"], &env).await;
        assert_eq!(result.status, 0, "{}", result.stderr);
        assert!(started.elapsed() < std::time::Duration::from_secs(9));
        let metrics: Value = serde_json::from_str(&result.stdout).unwrap();
        assert_eq!(metrics["reviewRequests"]["total"], 5);
        // Review 15's gh floods stdout: the read stops at its cap.
        assert_eq!(
            metrics["githubVerdicts"],
            json!({"matched":1,"mismatched":1,"unavailable":3,"notApplicable":0})
        );
        assert!(metrics["ownerInteractions"]["panePrompts"].is_null());
        let since = fleet::time::parse_ms(metrics["since"].as_str().unwrap()).unwrap();
        let until = fleet::time::parse_ms(metrics["until"].as_str().unwrap()).unwrap();
        assert_eq!(until - since, 7 * 86400000);
        let reads = fs::read_to_string(&calls).unwrap();
        assert_eq!(reads.lines().count(), 4);
        assert!(
            reads
                .lines()
                .all(|line| line.starts_with("api --method GET repos/O/R/pulls/"))
        );
        assert!(!reads.contains("evil.test"));
        // The descendant died with its group at the deadline.
        let left = fs::read_to_string(&left).unwrap().trim().to_string();
        let gone = (0..40).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            !std::process::Command::new("kill")
                .args(["-0", &left])
                .status()
                .unwrap()
                .success()
        });
        assert!(gone, "pid {left} outlived the metrics read");
        d.stop().await;
    });
}

#[test]
fn metrics_daemon_rejects_invalid_socket_params() {
    run(async {
        let d = with_daemon().await;
        for params in [
            json!({"since":"0d"}),
            json!({"since":"no"}),
            json!({"since":7}),
            json!({"since":"1d","extra":true}),
            json!([]),
        ] {
            let socket = d.socket.clone();
            let reply = tokio::task::spawn_blocking(move || {
                fleet::client::request(
                    &socket,
                    &json!({"id":"test","method":"metrics","params":params}),
                    10000,
                )
            })
            .await
            .unwrap()
            .unwrap();
            assert_eq!(reply["ok"], false, "{reply}");
        }
        let result = fleet(&["metrics"], &[("FLEET_SOCKET", text(&d.socket))]).await;
        assert_eq!(result.status, 0, "{}", result.stderr);
        let parsed: Value = serde_json::from_str(&result.stdout).unwrap();
        assert_eq!(
            parsed["githubVerdicts"],
            json!({"matched":0,"mismatched":0,"unavailable":0,"notApplicable":0})
        );
        d.stop().await;
    });
}

// S4 baseline regression: uses only pre-S4 APIs so the parent can run it red.
#[test]
fn metrics_health_flushes_before_first_minute_and_shutdown_keeps_socket_calls() {
    run(async {
        let d = with_daemon().await;
        let started = std::time::Instant::now();
        let env = [("FLEET_SOCKET", text(&d.socket))];
        assert_eq!(fleet(&["status"], &env).await.status, 0);
        let result = fleet(&["metrics", "--since", "1h"], &env).await;
        assert_eq!(result.status, 0, "{}", result.stderr);
        let metrics: Value = serde_json::from_str(&result.stdout).unwrap();
        assert!(
            metrics["health"]["socket"]["status"]["calls"]
                .as_i64()
                .unwrap_or(0)
                >= 1
        );
        let requested = fleet::time::parse_ms(metrics["since"].as_str().unwrap()).unwrap();
        let since = fleet::time::parse_ms(metrics["health"]["since"].as_str().unwrap()).unwrap();
        let until = fleet::time::parse_ms(metrics["health"]["until"].as_str().unwrap()).unwrap();
        assert_eq!(since, requested.div_euclid(3_600_000) * 3_600_000);
        assert_eq!(until % 3_600_000, 0);
        // These calls finish after the query flush and must survive stop <60s.
        assert_eq!(fleet(&["status"], &env).await.status, 0);
        let path = d.data_dir.join("fleet.sqlite");
        d.daemon.stop().await.unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        let db = rusqlite::Connection::open(&path).unwrap();
        let calls: i64 = db
            .query_row(
                "SELECT sum(calls) FROM health_buckets WHERE key='socket.status'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(calls >= 2);
        let reopened = open_storage(&path).unwrap();
        let retained = reopened
            .metrics(
                metrics["since"].as_str().unwrap(),
                &fleet::time::iso_string(fleet::time::now_ms() + 1),
            )
            .unwrap()
            .0;
        assert!(
            retained["health"]["socket"]["status"]["calls"]
                .as_i64()
                .unwrap_or(0)
                >= 2
        );
        reopened.close().unwrap();
    });
}

#[test]
fn health_two_daemons_on_one_runtime_keep_their_socket_counts_separate() {
    run(async {
        let a = with_daemon().await;
        let b = with_daemon().await;
        let ea = [("FLEET_SOCKET", text(&a.socket))];
        let eb = [("FLEET_SOCKET", text(&b.socket))];
        async fn calls(env: &[(&str, &str)]) -> i64 {
            let result = fleet(&["metrics", "--since", "1h"], env).await;
            assert_eq!(result.status, 0, "{}", result.stderr);
            let m: Value = serde_json::from_str(&result.stdout).unwrap();
            assert_eq!(
                m["health"]["openFilesLimit"],
                json!(fleet::peer::native::file_limits::read().unwrap().soft)
            );
            m["health"]["socket"]["status"]["calls"]
                .as_i64()
                .unwrap_or(0)
        }
        let before_a = calls(&ea).await;
        let before_b = calls(&eb).await;
        for _ in 0..3 {
            assert_eq!(fleet(&["status"], &ea).await.status, 0);
        }
        assert_eq!(fleet(&["status"], &eb).await.status, 0);
        assert_eq!(calls(&ea).await - before_a, 3);
        assert_eq!(calls(&eb).await - before_b, 1);
        a.stop().await;
        b.stop().await;
    });
}

/// A socket that answers every request with `result`.
fn replying_server(result: Value) -> Recording {
    let dir = temp_dir();
    let path = dir.path().join("reply.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let mut stream = &stream;
            let _ = writeln!(
                stream,
                "{}",
                json!({"id": parsed["id"], "ok": true, "result": result})
            );
        }
    });
    Recording {
        path,
        requests: Arc::default(),
        _dir: dir,
    }
}

#[test]
fn parses_queued_starts_and_the_queue_commands_and_lists_one_line_per_item() {
    run(async {
        let server = recording_server();
        let env = [("FLEET_SOCKET", text(&server.path))];
        let cases: Vec<(Vec<&str>, Value)> = vec![
            (
                vec![
                    "thread", "start", "p1", "--slug", "s", "--task", "t", "--queue", "nightly",
                ],
                json!({"method":"thread-start","params":{"project":"p1","slug":"s","task":"t","queue":"nightly"}}),
            ),
            (vec!["queue"], json!({"method":"queue","params":null})),
            (
                vec!["queue", "remove", "q1"],
                json!({"method":"queue-remove","params":{"id":"q1"}}),
            ),
            (
                vec!["queue", "max", "nightly", "2"],
                json!({"method":"queue-max","params":{"queue":"nightly","max":2}}),
            ),
            (
                vec!["queue", "hold", "boxes", "on"],
                json!({"method":"queue-hold","params":{"queue":"boxes","hold":true}}),
            ),
            (
                vec!["queue", "hold", "boxes", "off"],
                json!({"method":"queue-hold","params":{"queue":"boxes","hold":false}}),
            ),
            (
                vec![
                    "order", "start", "p1", "--slug", "s", "--task", "t", "--repo", "/r/a",
                ],
                json!({"method":"order-start","params":{"project":"p1","slug":"s","task":"t","repo":"/r/a"}}),
            ),
            (
                vec!["order", "plan"],
                json!({"method":"order-plan","params":null}),
            ),
            (
                vec![
                    "order", "submit", "--checks", "all pass", "--spec", "as asked",
                ],
                json!({"method":"order-submit","params":{"checks":"all pass","spec":"as asked"}}),
            ),
            (
                vec![
                    "order",
                    "submit",
                    "--checks",
                    "c",
                    "--spec",
                    "s",
                    "--findings",
                    "f",
                    "--tests",
                    "t",
                    "--no-threat",
                    "n",
                ],
                json!({"method":"order-submit","params":{"checks":"c","spec":"s","findings":"f","tests":"t","noThreat":"n"}}),
            ),
            (
                vec![
                    "order", "submit", "--checks", "c", "--spec", "s", "--step", "docs=a=b",
                    "--step", "log=none",
                ],
                json!({"method":"order-submit","params":{"checks":"c","spec":"s","steps":{"docs":"a=b","log":"none"}}}),
            ),
            (
                vec!["order", "workflow", "web"],
                json!({"method":"order-workflow","params":{"project":"web"}}),
            ),
            (
                vec!["order", "retry", "o1"],
                json!({"method":"order-retry","params":{"id":"o1"}}),
            ),
            (
                vec![
                    "order",
                    "retry",
                    "o1",
                    "--allow",
                    ".claude/skills/verify",
                    "--allow",
                    "scripts",
                ],
                json!({"method":"order-retry","params":{"id":"o1","allow":[".claude/skills/verify","scripts"]}}),
            ),
            (
                vec!["order", "suspend", "o1", "--reason", "after the release"],
                json!({"method":"order-suspend","params":{"id":"o1","reason":"after the release"}}),
            ),
            (
                vec!["order", "resume", "o1"],
                json!({"method":"order-resume","params":{"id":"o1"}}),
            ),
            (
                vec!["order", "archive", "docs/plan/x.md"],
                json!({"method":"order-archive","params":{"path":"docs/plan/x.md"}}),
            ),
            (
                vec!["order", "status"],
                json!({"method":"order-status","params":null}),
            ),
            (
                vec!["order", "show"],
                json!({"method":"order-show","params":null}),
            ),
            (
                vec!["order", "show", "o1"],
                json!({"method":"order-show","params":{"id":"o1"}}),
            ),
            (
                vec!["order", "abandon", "o1", "--reason", "wrong plan"],
                json!({"method":"order-abandon","params":{"id":"o1","reason":"wrong plan"}}),
            ),
        ];
        for (args, _) in &cases {
            assert_eq!(fleet(args, &env).await.status, 0, "{args:?}");
        }
        assert_eq!(
            *server.requests.lock().expect("requests"),
            cases
                .into_iter()
                .map(|(_, expected)| expected)
                .collect::<Vec<_>>()
        );
        let count = counting_server();
        for args in [
            vec![
                "thread", "start", "p1", "--slug", "s", "--task", "t", "--queue", "n", "--pr", "7",
            ],
            vec!["thread", "resolve", "t1", "--queue", "n"],
            vec!["thread", "handover", "t1", "--step", "x", "--queue", "n"],
            vec!["thread", "handover", "t1", "--cancel", "--step", "x"],
            vec!["thread", "handover", "t1", "--cancel", "--model", "m"],
            vec!["queue", "list"],
            vec!["queue", "remove"],
            vec!["queue", "max", "nightly"],
            vec!["queue", "max", "nightly", "two"],
            vec!["queue", "hold", "boxes"],
            vec!["queue", "hold", "boxes", "yes"],
            vec!["queue", "remove", "q1", "q2", "q3"],
        ] {
            assert_eq!(fleet(&args, &count.env()).await.status, 2, "{args:?}");
        }
        assert_eq!(count.connections(), 0);
        let empty = replying_server(json!({"items": []}));
        let none = fleet(&["queue"], &[("FLEET_SOCKET", text(&empty.path))]).await;
        assert_eq!(
            (none.status, none.stdout.as_str()),
            (0, "no queued start\n")
        );
        let listed = replying_server(json!({"items": [
            {"id":"q1","queue":"nightly","project":"p1","slug":"a","state":"started","thread":"t1","error":null},
            {"id":"q2","queue":"nightly","project":"p1","slug":"b","state":"queued","thread":null,"error":null},
            {"id":"q3","queue":"nightly","project":"p1","slug":"c","state":"failed","thread":null,"error":"thread start refused: p1/c is already a live thread (t9)"},
        ]}));
        let lines = fleet(&["queue"], &[("FLEET_SOCKET", text(&listed.path))]).await;
        assert_eq!(lines.status, 0);
        assert_eq!(
            lines.stdout,
            "q1  nightly  started  p1/a  thread t1\nq2  nightly  queued  p1/b\nq3  nightly  failed  p1/c  thread start refused: p1/c is already a live thread (t9)\n"
        );
    });
}

#[test]
fn an_order_start_says_what_its_owner_expects_of_the_change() {
    run(async {
        let start = |more: &[&'static str]| {
            [
                &["order", "start", "p1", "--slug", "s", "--task", "t"],
                more,
            ]
            .concat()
        };
        let server = recording_server();
        let env = [("FLEET_SOCKET", text(&server.path))];
        let cases = [
            (
                start(&["--expected", "it opens", "--must-not-change", "the menu"]),
                json!({"expected": "it opens", "mustNotChange": "the menu"}),
            ),
            (
                start(&["--expected", "a", "--expected", "b"]),
                json!({"expected": "b"}),
            ),
            (
                start(&["--expected=--repo", "--must-not-change=-1"]),
                json!({"expected": "--repo", "mustNotChange": "-1"}),
            ),
            (
                start(&["--expected", "### Expectations"]),
                json!({"expected": "### Expectations"}),
            ),
            (start(&["--expected", ""]), json!({"expected": ""})),
        ];
        for (args, said) in &cases {
            assert_eq!(fleet(args, &env).await.status, 0, "{args:?}");
            let mut asked = json!({"project": "p1", "slug": "s", "task": "t"});
            for (name, value) in said.as_object().expect("texts") {
                asked[name] = value.clone();
            }
            let sent = server.requests.lock().expect("requests").pop();
            let expected = json!({"method": "order-start", "params": asked});
            assert_eq!(sent, Some(expected), "{args:?}");
        }

        let count = counting_server();
        for (args, says) in [
            (start(&["--expected"]), "argument missing"),
            (start(&["--expected", "--repo", "/r"]), "is ambiguous"),
            (start(&["--must-not-change", "-1"]), "is ambiguous"),
            (start(&["--expected", "--", "--help"]), "is ambiguous"),
            (start(&["--", "--expected", "x"]), "usage:"),
            (vec!["order", "show", "--expected", "x"], "usage:"),
            (
                vec!["order", "retry", "o1", "--must-not-change", "x"],
                "usage:",
            ),
        ] {
            let ran = fleet(&args, &count.env()).await;
            assert_eq!(ran.status, 2, "{args:?}");
            assert!(ran.stderr.contains(says), "{args:?}: {}", ran.stderr);
        }
        for args in [["--help", "--nope"], ["--nope", "--help"]] {
            let ran = fleet(&[&["order", "start"], &args[..]].concat(), &count.env()).await;
            assert_eq!((ran.status, ran.stderr.as_str()), (0, ""), "{args:?}");
            assert!(ran.stdout.starts_with("usage: fleet <command>\n"));
        }
        assert_eq!(count.connections(), 0);
    });
}

#[test]
fn prints_a_deferred_handover_as_waiting_and_exits_zero() {
    run(async {
        let waiting = replying_server(json!({"deferred": "h1", "waitsOn": "input"}));
        let out = fleet(
            &["thread", "handover", "t1", "--step", "Next."],
            &[("FLEET_SOCKET", text(&waiting.path))],
        )
        .await;
        assert_eq!(
            (out.status, out.stdout.as_str()),
            (
                0,
                "handover h1 of thread t1 is waiting on input; the thread is not handed over yet\n"
            )
        );
    });
}

#[test]
fn prints_a_cancelled_handover_and_exits_zero() {
    run(async {
        let cancelled = replying_server(json!({"cancelled": "h1"}));
        let out = fleet(
            &["thread", "handover", "t1", "--cancel"],
            &[("FLEET_SOCKET", text(&cancelled.path))],
        )
        .await;
        assert_eq!(
            (out.status, out.stdout.as_str()),
            (0, "handover h1 of thread t1 cancelled\n")
        );
    });
}

/// A socket that keeps each whole request and answers it with `reply`, or
/// holds the connection open unanswered when `reply` is `None`.
fn feed_server(reply: Option<Value>) -> Recording {
    let dir = temp_dir();
    let path = dir.path().join("feed.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            seen.lock().expect("lock").push(parsed.clone());
            match &reply {
                Some(reply) => {
                    let mut answer = reply.clone();
                    answer["id"] = parsed["id"].clone();
                    let mut stream = &stream;
                    let _ = writeln!(stream, "{answer}");
                }
                None => held.push(stream),
            }
        }
    });
    Recording {
        path,
        requests,
        _dir: dir,
    }
}

/// A socket that answers its n-th connection with `replies[n]`, repeating
/// the last one, and keeps every request.
fn scripted_server(replies: Vec<Value>) -> Recording {
    let dir = temp_dir();
    let path = dir.path().join("script.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let mut seen = seen.lock().expect("lock");
            let reply = replies[seen.len().min(replies.len() - 1)].clone();
            seen.push(parsed);
            let mut stream = &stream;
            let _ = writeln!(stream, "{reply}");
        }
    });
    Recording {
        path,
        requests,
        _dir: dir,
    }
}

fn unavailable() -> Value {
    json!({"ok": false, "code": "unavailable", "error": "owner action refused: cannot verify the caller; the process scan is late, retry shortly"})
}

// it: asks once more when the daemon answers unavailable, and prints the second answer
#[test]
fn asks_once_more_when_the_daemon_answers_unavailable() {
    run(async {
        let answer = json!({"ok": true, "result": {"fleet": "x"}});
        let server = scripted_server(vec![unavailable(), answer]);
        let out = fleet(&["hello"], &[("FLEET_SOCKET", text(&server.path))]).await;
        assert_eq!(out.status, 0, "{}", out.stderr);
        assert!(out.stdout.contains("\"fleet\""), "{}", out.stdout);
        assert_eq!(server.requests.lock().expect("lock").len(), 2);
    });
}

// it: gives up after one retry and prints the refusal
#[test]
fn gives_up_after_one_retry_of_an_unavailable_reply() {
    run(async {
        let server = scripted_server(vec![unavailable()]);
        let out = fleet(&["hello"], &[("FLEET_SOCKET", text(&server.path))]).await;
        assert_eq!(out.status, 1);
        assert!(
            out.stderr.contains("the process scan is late"),
            "{}",
            out.stderr
        );
        assert_eq!(server.requests.lock().expect("lock").len(), 2);
    });
}

// it: never retries a forbidden refusal
#[test]
fn does_not_retry_a_forbidden_refusal() {
    run(async {
        let server = scripted_server(vec![
            json!({"ok": false, "code": "forbidden", "error": "owner action refused: cannot verify the caller"}),
        ]);
        let out = fleet(&["hello"], &[("FLEET_SOCKET", text(&server.path))]).await;
        assert_eq!(out.status, 1);
        assert_eq!(server.requests.lock().expect("lock").len(), 1);
    });
}

// it: fleet logs asks again on unavailable and exits 0 once the page comes
#[test]
fn logs_no_follow_asks_again_on_unavailable() {
    run(async {
        let page = json!({"ok": true, "result": {"epoch": "e1", "events": [], "next": 0}});
        let server = scripted_server(vec![unavailable(), page]);
        let out = fleet(
            &["logs", "--no-follow"],
            &[("FLEET_SOCKET", text(&server.path))],
        )
        .await;
        assert_eq!((out.status, out.stderr.as_str()), (0, ""));
        assert_eq!(server.requests.lock().expect("lock").len(), 2);
    });
}

// it: fleet logs exits 1 when unavailable lasts through the retry
#[test]
fn logs_no_follow_exits_1_when_unavailable_persists() {
    run(async {
        let server = scripted_server(vec![unavailable()]);
        let out = fleet(
            &["logs", "--no-follow"],
            &[("FLEET_SOCKET", text(&server.path))],
        )
        .await;
        assert_eq!(out.status, 1);
        assert_eq!(server.requests.lock().expect("lock").len(), 2);
    });
}

/// A board snapshot whose only needs are trust items for `repos` of `p1`.
fn trust_board(repos: &[&str]) -> Value {
    let items: Vec<Value> = repos
        .iter()
        .map(|repo| json!({ "project": "p1", "repo": repo }))
        .collect();
    json!({
        "at": "2026-11-25T10:00:00.000Z",
        "timezone": "Europe/Paris",
        "paused": false,
        "daemon": { "pid": 1, "rssBytes": 1024, "startedAt": "2026-11-25T09:00:00.000Z" },
        "needsYou": {
            "unknown": { "items": [], "more": 0 },
            "proposals": { "items": [], "more": 0 },
            "questions": { "items": [], "more": 0 },
            "blocked": { "items": [], "more": 0 },
            "kept": { "items": [], "more": 0 },
            "trust": { "items": items, "more": 0 },
        },
        "panes": [],
        "threads": { "items": [], "more": 0 },
        "agents": [],
        "brief": null,
        "reviews": null,
        "prReviews": null,
    })
}

/// A board with a working thread on an open PR, a failed thread, a PR to
/// merge and a trust need: every part of the feed the spaces mod reads.
fn feed_board() -> Value {
    let thread = |id: &str, slug: &str, state: &str, error: Value, pr: Value| {
        json!({
            "id": id, "project": "p1", "slug": slug, "kind": "thread", "state": state,
            "dir": format!("/p/threads/{id}"), "branch": null, "base": null, "error": error,
            "session": null, "pr": pr, "resolution": null, "kept": null, "parent": null,
            "createdAt": "2026-11-25T09:30:00.000Z",
        })
    };
    let mut board = trust_board(&["/r/a"]);
    board["threads"] = json!({ "items": [
        thread("t1", "login", "working", Value::Null, json!({ "number": 87, "state": "open", "waiting": null, "url": "https://github.com/o/r/pull/87" })),
        thread("t2", "export", "failed", json!("tests failed"), Value::Null),
    ], "more": 0 });
    board["prs"] = json!({
        "readAt": "2026-11-25T09:59:00.000Z", "total": 1, "read": 1, "forYou": 1,
        "groups": [{ "key": "merge", "title": "Ready to merge", "count": 1, "items": [{
            "repo": "o/r", "number": 87, "url": "https://github.com/o/r/pull/87", "title": "Log in",
            "fact": "approved", "since": "2026-11-25T09:00:00.000Z", "sinceKind": "approved",
            "thread": null, "forYou": true,
        }] }],
    });
    board
}

fn feed_line(ran: &Ran) -> Value {
    assert_eq!((ran.status, ran.stderr.as_str()), (0, ""), "{ran:?}");
    assert_eq!(ran.stdout.matches('\n').count(), 1, "{}", ran.stdout);
    assert!(ran.stdout.ends_with('\n'), "{}", ran.stdout);
    serde_json::from_str(&ran.stdout).expect("one JSON line")
}

// it: prints the board feed as one JSON line, sends no inherited session, and maps down, timeout and refusal to an ok false line with exit 0
#[test]
fn topo_json_prints_the_board_feed_without_a_daemon() {
    run(async {
        let board = feed_board();
        let server = feed_server(Some(json!({ "ok": true, "result": board })));
        let env = [
            ("FLEET_SOCKET", text(&server.path)),
            ("FLEET_SESSION_ID", "s-inherited"),
            ("HOME", "/w"),
        ];
        let ran = fleet(&["topo", "--json"], &env).await;
        let printed = feed_line(&ran);
        let ids = |list: &Value, map: &dyn Fn(&Value) -> Value| {
            Value::Array(list.as_array().expect("list").iter().map(map).collect())
        };
        let stages = ids(&printed["stages"], &|stage| {
            json!([
                stage["stage"],
                ids(&stage["topics"], &|topic| {
                    json!([
                        topic["id"],
                        ids(&topic["members"], &|m| json!([m["id"], m["stage"]]))
                    ])
                })
            ])
        });
        assert_eq!(
            stages,
            json!([
                ["needs", [["/r/a", []]]],
                ["progress", [["t1", [["t1", "progress"]]]]],
                ["failed", [["t2", [["t2", "failed"]]]]],
            ]),
            "{printed:#}"
        );
        let progress = &printed["stages"][1]["topics"][0]["members"][0];
        assert_eq!(progress["pr"]["url"], "https://github.com/o/r/pull/87");
        assert_eq!(
            printed["stages"][2]["topics"][0]["fact"],
            "Failed: tests failed"
        );
        let merge = &printed["prs"]["groups"][0];
        assert_eq!(
            (
                &printed["ok"],
                &merge["key"],
                &merge["forYou"],
                &merge["items"][0]["repo"],
                &merge["items"][0]["number"],
                &merge["items"][0]["forYou"]
            ),
            (
                &json!(true),
                &json!("merge"),
                &json!(1),
                &json!("o/r"),
                &json!(87),
                &json!(true)
            ),
            "{printed:#}"
        );
        let snapshot = fleet::board::model::Snapshot::from_value(board).expect("snapshot");
        let document = fleet::board::json::board_json(&snapshot, Some("/w")).expect("document");
        assert_eq!(printed, document);
        let requests = server.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 1, "{requests:?}");
        let mut request = requests[0].clone();
        request.as_object_mut().expect("object").remove("id");
        assert_eq!(
            request,
            json!({ "method": "board" }),
            "the feed sends the bare board method, no session, no params"
        );

        let dir = temp_dir();
        let missing = dir.path().join("absent.sock");
        let down =
            feed_line(&fleet(&["topo", "--json"], &[("FLEET_SOCKET", text(&missing))]).await);
        assert_eq!(
            (&down["ok"], &down["error"]),
            (&json!(false), &json!("down"))
        );
        assert!(
            down["detail"]
                .as_str()
                .is_some_and(|detail| detail.chars().count() <= 300)
        );

        let mute = feed_server(None);
        let started = std::time::Instant::now();
        let late =
            feed_line(&fleet(&["topo", "--json"], &[("FLEET_SOCKET", text(&mute.path))]).await);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(late["error"], "timeout");

        let long = "x".repeat(400);
        let refusing = feed_server(Some(
            json!({ "ok": false, "error": format!("owner action refused: {long}") }),
        ));
        let refused = feed_line(
            &fleet(
                &["topo", "--json"],
                &[("FLEET_SOCKET", text(&refusing.path))],
            )
            .await,
        );
        assert_eq!(refused["error"], "error");
        let detail = refused["detail"].as_str().expect("detail");
        assert!(detail.starts_with("owner action refused: x"), "{detail}");
        assert_eq!(detail.chars().count(), 300);

        let usage = fleet(
            &["topo", "--json", "p1"],
            &[("FLEET_SOCKET", text(&server.path))],
        )
        .await;
        assert_eq!(usage.status, 2);
        assert!(
            usage
                .stderr
                .starts_with("fleet: topo --json takes no topic\n"),
            "{}",
            usage.stderr
        );
        assert_eq!(
            server.requests.lock().unwrap().len(),
            1,
            "a usage error sends nothing"
        );
    });
}

// it: prints the manual trust step of each trust need, the repo quoted for the shell, with and without a topic filter, without claiming an inherited session
#[test]
fn topo_prints_the_trust_step_quoted_for_the_shell() {
    run(async {
        let board = trust_board(&[
            "/r/plain-1.x",
            "/r/client files",
            "/r/it's",
            "/r/a\tb\n\u{202e}c\\d'e",
        ]);
        let server = feed_server(Some(json!({ "ok": true, "result": board })));
        let env = [
            ("FLEET_SOCKET", text(&server.path)),
            ("COLUMNS", "80"),
            ("FLEET_SESSION_ID", "s-inherited"),
        ];
        let steps = [
            "trust p1: cd /r/plain-1.x && claude, accept once",
            "trust p1: cd '/r/client files' && claude, accept once",
            "trust p1: cd '/r/it'\\''s' && claude, accept once",
            r"trust p1: cd $'/r/a\011b\012\342\200\256c\\d\'e' && claude, accept once",
        ];
        for args in [&["topo"][..], &["topo", "p1"][..]] {
            let ran = fleet(args, &env).await;
            assert_eq!(ran.status, 0, "{ran:?}");
            let lines: Vec<&str> = ran.stdout.lines().collect();
            assert_eq!(
                &lines[lines.len() - 5..],
                ["", steps[0], steps[1], steps[2], steps[3]],
                "{args:?}: {}",
                ran.stdout
            );
        }
        let requests = server.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert!(
            requests
                .iter()
                .all(|request| request.get("session").is_none()),
            "an inherited session is not claimed: {requests:?}"
        );
    });
}

/// A board whose needs hold two escalated questions of thread `t1`, a pending
/// proposal, an unknown effect, a blocked pane attached to `t1`, a standalone
/// blocked pane and a trust need; `more` is the count each list lost to its cap.
fn needs_board(more: usize) -> Value {
    let question = |id: &str| {
        json!({
            "id": id, "escalatedAt": "2026-11-25T09:40:00.000Z", "from": { "thread": "t1" },
            "text": "Which way?", "options": [{ "key": "a", "label": "A" }],
            "status": "escalated", "createdAt": "2026-11-25T09:30:00.000Z", "answer": null,
        })
    };
    let proposal = |id: &str| {
        json!({
            "id": id, "agent": "alpha", "tool": "linear.comment", "summary": "Comment on T-1",
            "expiresAt": "2026-11-26T09:00:00.000Z",
        })
    };
    let mut board = trust_board(&["/r/a"]);
    board["threads"] = json!({ "items": [{
        "id": "t1", "project": "p1", "slug": "login", "kind": "thread", "state": "working",
        "dir": "/p/threads/t1", "branch": null, "base": null, "error": null,
        "session": "s-attached-to-t1", "pr": null, "resolution": null, "kept": null,
        "parent": null, "createdAt": "2026-11-25T09:30:00.000Z",
    }], "more": 0 });
    let needs = &mut board["needsYou"];
    needs["questions"] = json!({ "items": [question("q-0001-long-id-of-thread-t1"), question("q-0002-long-id-of-thread-t1")], "more": more });
    needs["proposals"] = json!({ "items": [proposal("prop-0001-long-id")], "more": more });
    needs["unknown"] = json!({ "items": [proposal("unk-0001-long-id")], "more": more });
    needs["blocked"] = json!({ "items": [
        { "session": "s-attached-to-t1", "name": "login", "agent": null, "since": null },
        { "session": "s-standalone", "name": "ex", "agent": null, "since": null },
    ], "more": more });
    board
}

// it: ends `fleet topo` with one CLI line per pending decision, ids whole at 40 columns, the trust step kept once, and leaves render_topo without a needs line
#[test]
fn topo_ends_with_the_needs_list_of_every_pending_decision() {
    run(async {
        let board = needs_board(0);
        let server = feed_server(Some(json!({ "ok": true, "result": board.clone() })));
        let env = [("FLEET_SOCKET", text(&server.path)), ("COLUMNS", "40")];
        let ran = fleet(&["topo"], &env).await;
        assert_eq!((ran.status, ran.stderr.as_str()), (0, ""), "{ran:?}");
        let topo = fleet::board::render::topo_text(board, None, 40, None)
            .unwrap()
            .unwrap();
        let printed: Vec<&str> = ran.stdout.lines().collect();
        assert_eq!(&printed[..topo.len()], topo.as_slice(), "{}", ran.stdout);
        assert_eq!(
            topo.last().map(String::as_str),
            Some("trust p1: cd /r/a && claude, accept once")
        );
        for line in &topo {
            assert!(
                !["question ", "proposal ", "unknown ", "blocked "]
                    .iter()
                    .any(|kind| line.starts_with(kind)),
                "render_topo prints a needs line: {line}"
            );
        }
        assert_eq!(
            &printed[topo.len()..],
            [
                "",
                "question q-0001-long-id-of-thread-t1: fleet context --question q-0001-long-id-of-thread-t1, then fleet answer-question q-0001-long-id-of-thread-t1 --key <key> or --text <text>",
                "question q-0002-long-id-of-thread-t1: fleet context --question q-0002-long-id-of-thread-t1, then fleet answer-question q-0002-long-id-of-thread-t1 --key <key> or --text <text>",
                "proposal prop-0001-long-id: fleet context --proposal prop-0001-long-id, then fleet approve prop-0001-long-id or fleet reject prop-0001-long-id --reason <reason>",
                "unknown unk-0001-long-id: fleet context --proposal unk-0001-long-id, then fleet settle unk-0001-long-id done or fleet settle unk-0001-long-id failed",
                "blocked s-attached-to-t1: fleet jump s-attached-to-t1",
                "blocked s-standalone: fleet jump s-standalone",
            ],
            "{}",
            ran.stdout
        );
        assert_eq!(
            printed
                .iter()
                .filter(|line| line.starts_with("trust "))
                .count(),
            1,
            "{}",
            ran.stdout
        );
        let topic = fleet(&["topo", "p1"], &env).await;
        assert_eq!(topic.status, 0, "{topic:?}");
        assert!(!topic.stdout.contains("fleet context"), "{}", topic.stdout);
    });
}

// it: names the count of each needs list the snapshot cut
#[test]
fn topo_counts_the_needs_the_snapshot_cut() {
    run(async {
        let board = needs_board(3);
        let server = feed_server(Some(json!({ "ok": true, "result": board })));
        let env = [("FLEET_SOCKET", text(&server.path)), ("COLUMNS", "40")];
        let ran = fleet(&["topo"], &env).await;
        assert_eq!(ran.status, 0, "{ran:?}");
        let lines: Vec<&str> = ran.stdout.lines().collect();
        for kind in ["question", "proposal", "unknown", "blocked"] {
            let count = lines
                .iter()
                .filter(|line| **line == format!("{kind}: 3 more not listed"))
                .count();
            assert_eq!(count, 1, "{kind}: {}", ran.stdout);
        }
    });
}

// it: quotes a repo so the shell reads back the same bytes, control and format characters included
#[test]
fn shell_word_reads_back_byte_for_byte_in_bash() {
    for path in [
        "/r/plain-1.x",
        "/r/client files",
        "/r/it's",
        "",
        "/r/a\tb",
        "/r/a\nb\r",
        "/r/\u{1b}[31mred",
        "/r/\u{202e}gpj.exe",
        "/r/zero\u{200b}width\u{feff}",
        "/r/back\\slash 'quote'\t$HOME `x`",
        "/r/\u{85}next\u{7f}",
    ] {
        let word = fleet::board::render::shell_word(path);
        assert!(
            !word
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{200b}' | '\u{202e}' | '\u{feff}')),
            "{word:?}"
        );
        let read = std::process::Command::new("bash")
            .args(["-c", &format!("printf %s {word}")])
            .output()
            .expect("bash runs");
        assert_eq!(String::from_utf8(read.stdout).unwrap(), path, "{word}");
    }
}

#[test]
fn factory_experiment_binary_validates_inputs_before_connecting() {
    let dir = temp_dir();
    let socket = recording_server_with_result(Some(json!({"id":"i2-1"})));
    let env = [("FLEET_SOCKET".to_owned(), text(&socket.path).to_owned())];
    let invoke = |args: &[&str]| capture(Path::new(env!("CARGO_BIN_EXE_fleet")), args, &env);
    for args in [
        vec!["order", "study", "--experiment", "--help"],
        vec!["--help", "order", "study", "--record-file"],
        vec!["order", "study", "--record-file", "--help"],
    ] {
        let out = invoke(&args);
        assert_eq!(out.status, Some(0), "{args:?}");
        assert!(out.stderr.is_empty() && out.stdout.contains("--experiment"));
    }
    let file = write(dir.path(), "record with spaces.json", "{");
    let run = |flags: &[&str]| invoke(&[&["order", "study"][..], flags].concat());
    for flags in [
        vec!["--record-file"],
        vec!["--experiment"],
        vec!["--experiment", "--run"],
        vec!["--record-file", "--run"],
        vec!["--experiment", "i2-1", "--", "--run"],
        vec!["--unknown"],
        vec!["--experiment="],
        vec!["--record-file="],
        vec!["--record-file", &file, "--run"],
        vec!["--experiment", "i1-1", "--dismiss", "i1-1"],
        vec!["--experiment", "i1-1", "--experiment=i2-1"],
        vec!["--record-file", &file, "--record-file", &file],
        vec!["--experiment", "i1-1", "--record-file", &file],
        vec!["--run", "--run"],
    ] {
        let out = run(&flags);
        assert_eq!(out.status, Some(2), "{flags:?} {}", out.stderr);
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    }
    let invalid_records = [
        "{".into(),
        "[]".into(),
        " ".repeat(65537),
        r#"{"id":"i2-1","revision":0,"change":{"kind":"activate","also":"launch"}}"#.into(),
        r#"{"id":"i2-1","revision":-1,"change":{"kind":"activate"}}"#.into(),
        r#"{"id":"i2-1","id":"i2-2","revision":0,"change":{"kind":"activate"}}"#.into(),
        r#"{"id":"i2-1","revision":0,"change":{"kind":"launch","request":" "}}"#.into(),
        r#"{"id":"i2-1","revision":0,"change":{"kind":"launchLegacy","repo":"/test","route":"order"}}"#.into(),
        json!({
            "id":"i2-1", "revision":0,
            "change":{"kind":"launchLegacy","repo":"relative","route":"order","confirmation":"a".repeat(64)}
        }).to_string(),
        json!({
            "id":"i2-1", "revision":0,
            "change":{"kind":"launchLegacy","repo":"/test","route":"fleet","confirmation":"a".repeat(64),"request":"different"}
        }).to_string(),
        r#"{"id":"o1","revision":0,"change":{"kind":"outcome","outcome":"escaped","cause":"plan","pr":0}}"#.into(),
    ];
    for bad in invalid_records {
        fs::write(&file, bad).unwrap();
        let out = run(&["--record-file", &file]);
        assert_eq!(out.status, Some(1), "{}", out.stderr);
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    }
    assert!(socket.requests.lock().unwrap().is_empty());
    let replay = include_str!("fixtures/factory/report.json");
    for bad in [
        replay.replace("\"wins\": 2", "\"wins\": 3"),
        replay.replace(
            "\"costMicros\": 31250",
            "\"costMicros\": 31250, \"costMicros\": 31250",
        ),
    ] {
        assert_ne!(bad, replay);
        fs::write(&file, bad).unwrap();
        let out = run(&["--record-file", &file]);
        assert_eq!(out.status, Some(1), "{}", out.stderr);
    }
    assert!(socket.requests.lock().unwrap().is_empty());
    let change = json!({"kind":"launch","request":"--dry 'quoted' $(example)\nsecond line"});
    let record = json!({"id":"i2-1","revision":2,"change":change});
    fs::write(&file, record.to_string()).unwrap();
    for flags in [vec!["--experiment=i2-1"], vec!["--record-file", &file]] {
        let out = run(&flags);
        assert_eq!(out.status, Some(0), "{}", out.stderr);
        assert_eq!(
            serde_json::from_str::<Value>(&out.stdout).unwrap(),
            json!({"id":"i2-1"})
        );
        assert!(out.stderr.is_empty());
    }
    assert_eq!(
        socket.requests.lock().unwrap()[..],
        [
            json!({"method":"order-study","params":{"act":"experiment","id":"i2-1"}}),
            json!({"method":"order-study","params":{"act":"learn","id":"i2-1","revision":2,"change":change}}),
        ]
    );
    fs::write(&file, replay).unwrap();
    let out = run(&["--record-file", &file]);
    assert_eq!(out.status, Some(0), "{}", out.stderr);
    let mut expected: Value = serde_json::from_str(replay).unwrap();
    expected["act"] = json!("learn");
    assert_eq!(socket.requests.lock().unwrap()[2]["params"], expected);
    let legacy = json!({"kind":"launchLegacy","repo":"/test","route":"thread","confirmation":"b".repeat(64)});
    fs::write(
        &file,
        json!({"id":"i2-1","revision":0,"change":legacy}).to_string(),
    )
    .unwrap();
    let out = run(&["--record-file", &file]);
    assert_eq!(out.status, Some(0), "{}", out.stderr);
    assert_eq!(
        socket.requests.lock().unwrap()[3]["params"],
        json!({"act":"learn","id":"i2-1","revision":0,"change":legacy})
    );
}

#[test]
fn say_cli_validates_arguments_reads_strict_utf8_and_forwards_rpc() {
    run(async {
        let dir = temp_dir();
        let msg_path = dir.path().join("recap.txt");
        let body = "Recap line 1\n  line 2  \n";
        fs::write(&msg_path, body).expect("write recap");
        let empty_path = dir.path().join("empty.txt");
        fs::write(&empty_path, "   \n\t").expect("write empty");
        let bad_utf8_path = dir.path().join("bad.bin");
        fs::write(&bad_utf8_path, [0xff_u8, 0xfe, 0x61]).expect("write bad utf8");
        let huge_path = dir.path().join("huge.txt");
        fs::write(&huge_path, "a".repeat(70_000)).expect("write huge");
        let missing_path = dir.path().join("missing.txt");

        let server = recording_server();
        let env = [("FLEET_SOCKET", text(&server.path))];
        let msg = text(&msg_path);

        // Happy path: bare channel (--text-file), inline --text, permalink + --key, and `--`.
        let ok = fleet(&["say", "C0123ABCD", "--text-file", msg], &env).await;
        assert_eq!(ok.status, 0, "{}", ok.stderr);
        assert_eq!(
            server.requests.lock().unwrap()[0],
            json!({"method":"say","params":{"target":"C0123ABCD","text":body}})
        );

        let inline = fleet(&["say", "C0123ABCD", "--text", "Inline recap"], &env).await;
        assert_eq!(inline.status, 0, "{}", inline.stderr);
        assert_eq!(
            server.requests.lock().unwrap()[1],
            json!({"method":"say","params":{"target":"C0123ABCD","text":"Inline recap"}})
        );

        let with_key = fleet(
            &[
                "say",
                "https://acme.slack.com/archives/C0123ABCD/p1796749589800259",
                "--text-file",
                msg,
                "--key",
                "recap-1",
            ],
            &env,
        )
        .await;
        assert_eq!(with_key.status, 0, "{}", with_key.stderr);
        assert_eq!(
            server.requests.lock().unwrap()[2],
            json!({"method":"say","params":{
                "target":"https://acme.slack.com/archives/C0123ABCD/p1796749589800259",
                "text":body,
                "key":"recap-1"
            }})
        );

        let dashed = fleet(&["say", "--text-file", msg, "--", "-bad-target"], &env).await;
        assert_eq!(dashed.status, 0, "{}", dashed.stderr);
        assert_eq!(
            server.requests.lock().unwrap()[3],
            json!({"method":"say","params":{"target":"-bad-target","text":body}})
        );

        // Help combined with an invalid flag in both orders prints say usage and exits 0.
        for help_args in [
            vec!["say", "--help"],
            vec!["say", "--help", "--bogus"],
            vec!["say", "--bogus", "--help"],
        ] {
            let ran = fleet(&help_args, &env).await;
            assert_eq!(ran.status, 0, "{help_args:?}: {}", ran.stderr);
            assert!(
                ran.stdout
                    .contains("say <slack-target> (--text <text> | --text-file <path>)"),
                "{}",
                ran.stdout
            );
        }

        // Usage errors (exit 2) never touch the daemon socket.
        let count = counting_server();
        for bad_args in [
            vec!["say"],
            vec!["say", "C0123ABCD"],
            vec!["say", "C0123ABCD", "--text"],
            vec!["say", "C0123ABCD", "--text-file"],
            vec!["say", "C0123ABCD", "--text-file", "--other"],
            vec!["say", "C0123ABCD", "--text", "hi", "--text-file", msg],
            vec!["say", "C0123ABCD", "--text", "a", "--text", "b"],
            vec!["say", "C0123ABCD", "--text-file", msg, "--text-file", msg],
            vec![
                "say",
                "C0123ABCD",
                "--text-file",
                msg,
                "--key",
                "a",
                "--key",
                "b",
            ],
            vec!["say", "C0123ABCD", "extra", "--text-file", msg],
        ] {
            let ran = fleet(&bad_args, &count.env()).await;
            assert_eq!(ran.status, 2, "{bad_args:?}: {}", ran.stderr);
        }

        // Input errors (exit 1): missing file, invalid UTF-8, whitespace-only, oversized file.
        for bad_file in [
            text(&missing_path),
            text(&bad_utf8_path),
            text(&empty_path),
            text(&huge_path),
        ] {
            let ran = fleet(&["say", "C0123ABCD", "--text-file", bad_file], &count.env()).await;
            assert_eq!(ran.status, 1, "{bad_file}: {}", ran.stderr);
        }
        assert_eq!(count.connections(), 0);
    });
}
