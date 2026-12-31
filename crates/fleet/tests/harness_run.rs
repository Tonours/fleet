//! Port of `test/harness-run.test.ts`.

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::{temp_dir, text};
use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::harness::kinds::{Usage, harness_args};
use fleet::harness::run::{
    AbortSignal, KillFn, OneShotOptions, OneShotOutcome, OneShotResult, ProcessScanner,
    READ_COMMAND_BYTES, ReadCommandOptions, STDERR_TAIL_BYTES, Tracker, read_command, run_one_shot,
};
use fleet::peer::native::{NativeError, ProcessInfo, ProcessTable, load_native, process_info};
use platform::{install_fake_harness, is_alive, logged_pids, node_path, read_fake_log, wait_for};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::task::LocalSet;

/// A child that starts a grandchild in a session of its own, then exits.
const ORPHAN: &str = r#"
const { spawn } = require("node:child_process");
const parent = `
const { spawn } = require("node:child_process");
const child = spawn("sleep", ["60"], { detached: true, stdio: "ignore" });
console.log(child.pid);
process.stdin.once("data", () => process.exit(0));
`;
let child;
process.stdin.on("data", () => {
  if (child) return child.stdin.write("leave");
  child = spawn(process.execPath, ["-e", parent], { stdio: ["pipe", "inherit", "inherit"] });
  child.once("exit", () => console.log("left"));
});
console.log("ready");
"#;

async fn local<F: Future>(future: F) -> F::Output {
    LocalSet::new().run_until(future).await
}

fn profile(kind: HarnessKind) -> HarnessProfile {
    HarnessProfile {
        kind,
        model: None,
        args: None,
        context_limit: None,
    }
}

struct Setup {
    dir: TempDir,
    log: PathBuf,
    profile: HarnessProfile,
}

fn setup(profile: HarnessProfile) -> Setup {
    let dir = temp_dir();
    let log = dir.path().join("fake.log");
    Setup { dir, log, profile }
}

fn base_env(log: &Path) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars().collect();
    env.push(("FAKE_HARNESS_LOG".to_string(), text(log)));
    env
}

fn real_scanner() -> Rc<ProcessScanner> {
    ProcessScanner::new(Rc::new(load_native()))
}

impl Setup {
    fn options(&self, prompt: &str, timeout_ms: u64) -> OneShotOptions {
        OneShotOptions {
            binary: text(&install_fake_harness(self.dir.path())),
            profile: self.profile.clone(),
            prompt: prompt.to_string(),
            cwd: text(self.dir.path()),
            timeout_ms,
            env: base_env(&self.log),
            scanner: real_scanner(),
            signal: None,
            on_spawn: None,
            on_stdout_line: None,
        }
    }

    async fn run(&self, prompt: &str) -> OneShotResult {
        run_one_shot(self.options(prompt, 10_000))
            .await
            .expect("run")
    }
}

async fn expect_all_dead(log: &Path) {
    let pids = logged_pids(log);
    assert!(!pids.is_empty());
    wait_for(|| pids.iter().all(|pid| !is_alive(*pid)), 1000).await;
}

struct FakeTable {
    processes: RefCell<BTreeMap<i32, ProcessInfo>>,
    failing: Cell<bool>,
}

impl ProcessTable for FakeTable {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        self.processes.borrow().get(&pid).copied()
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        if self.failing.get() {
            return Err(NativeError("proc_listallpids failed".to_string()));
        }
        Ok(self.processes.borrow().keys().copied().collect())
    }
}

fn proc(ppid: i32, sid: i32, started_at_ms: f64, pgid: Option<i32>) -> ProcessInfo {
    ProcessInfo {
        ppid,
        pgid: pgid.unwrap_or(sid),
        sid,
        started_at_ms,
    }
}

fn fake_table(entries: &[(i32, ProcessInfo)]) -> Rc<FakeTable> {
    Rc::new(FakeTable {
        processes: RefCell::new(entries.iter().copied().collect()),
        failing: Cell::new(false),
    })
}

type Calls = Rc<RefCell<Vec<(i32, i32)>>>;

fn kill_calls(error: Option<i32>) -> (Calls, KillFn) {
    let calls: Calls = Rc::default();
    let recorded = Rc::clone(&calls);
    let kill: KillFn = Rc::new(move |pid, signal| {
        recorded.borrow_mut().push((pid, signal));
        match error {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok(()),
        }
    });
    (calls, kill)
}

// it: keeps its tracked set when the process list cannot be read
#[test]
fn keeps_its_tracked_set_when_the_process_list_cannot_be_read() {
    let table = fake_table(&[
        (100, proc(1, 100, 10.0, None)),
        (101, proc(100, 100, 11.0, None)),
    ]);
    let tracker = Tracker::new(table.clone(), 100);
    tracker.scan(None);
    table.failing.set(true);
    table
        .processes
        .borrow_mut()
        .insert(102, proc(101, 100, 12.0, None));
    tracker.scan(None);
    assert!(tracker.matches(101, 11.0));
    assert!(!tracker.matches(102, 12.0));
}

// it: drops dead or reused members but keeps a dead session leader for adoption
#[test]
fn drops_dead_or_reused_members_but_keeps_a_dead_session_leader_for_adoption() {
    let table = fake_table(&[
        (100, proc(1, 100, 10.0, None)),
        (101, proc(100, 100, 11.0, None)),
        (102, proc(100, 100, 12.0, None)),
    ]);
    let tracker = Tracker::new(table.clone(), 100);
    tracker.scan(None);
    {
        let mut processes = table.processes.borrow_mut();
        processes.remove(&100);
        processes.remove(&101);
        processes.insert(102, proc(1, 1, 50.0, None));
        processes.insert(103, proc(1, 100, 60.0, None));
    }
    tracker.scan(None);
    assert!(!tracker.matches(101, 11.0));
    assert!(!tracker.matches(102, 12.0));
    assert!(!tracker.matches(102, 50.0));
    assert!(tracker.matches(103, 60.0));
}

// it: stops adopting through a session leader whose pid was reused
#[test]
fn stops_adopting_through_a_session_leader_whose_pid_was_reused() {
    let table = fake_table(&[
        (100, proc(1, 100, 10.0, None)),
        (101, proc(100, 100, 11.0, None)),
    ]);
    let tracker = Tracker::new(table.clone(), 100);
    tracker.scan(None);
    {
        let mut processes = table.processes.borrow_mut();
        processes.insert(100, proc(1, 1, 70.0, None));
        processes.insert(104, proc(1, 100, 80.0, None));
    }
    tracker.scan(None);
    assert!(!tracker.matches(100, 70.0));
    assert!(!tracker.matches(104, 80.0));
    assert!(tracker.matches(101, 11.0));
}

// it: signals a group only when its tracked leader is alive
#[test]
fn signals_a_group_only_when_its_tracked_leader_is_alive() {
    let table = fake_table(&[
        (100, proc(1, 100, 10.0, None)),
        (101, proc(100, 100, 11.0, Some(900))),
        (900, proc(1, 900, 5.0, None)),
    ]);
    let (calls, kill) = kill_calls(None);
    let tracker = Tracker::with_kill(table, 100, kill);
    tracker.signal(libc::SIGKILL);
    let calls = calls.borrow();
    assert!(calls.contains(&(101, libc::SIGKILL)));
    assert!(calls.contains(&(100, libc::SIGKILL)));
    assert!(calls.contains(&(-100, libc::SIGKILL)));
    assert!(!calls.contains(&(-900, libc::SIGKILL)));
    assert!(!calls.contains(&(900, libc::SIGKILL)));
}

// it: ignores EPERM from a signal
#[test]
fn ignores_eperm_from_a_signal() {
    let table = fake_table(&[(100, proc(1, 100, 10.0, None))]);
    let (calls, kill) = kill_calls(Some(libc::EPERM));
    let tracker = Tracker::with_kill(table, 100, kill);
    tracker.signal(libc::SIGKILL);
    assert!(!calls.borrow().is_empty());
}

struct CountingTable {
    lists: Cell<u32>,
}

impl ProcessTable for CountingTable {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        process_info(pid)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        self.lists.set(self.lists.get() + 1);
        fleet::peer::native::list_pids()
    }
}

// it: reads the process table once per interval for every tracker
#[tokio::test(flavor = "current_thread")]
async fn reads_the_process_table_once_per_interval_for_every_tracker() {
    local(async {
        let table = Rc::new(CountingTable {
            lists: Cell::new(0),
        });
        let scanner = ProcessScanner::with_interval(table.clone(), 100);
        let fixture = setup(profile(HarnessKind::Claude));
        let pane = Rc::new(Tracker::new(table.clone(), std::process::id() as i32));
        let untrack = scanner.add(pane);
        let run = |fixture: &Setup| {
            let mut options = fixture.options("hang", 1000);
            options.scanner = Rc::clone(&scanner);
            run_one_shot(options)
        };
        let runs = async { tokio::join!(run(&fixture), run(&fixture)) };
        let measure = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let before = table.lists.get();
            tokio::time::sleep(Duration::from_millis(520)).await;
            table.lists.get() - before
        };
        let (_, ticks) = tokio::join!(runs, measure);
        untrack.remove();
        assert!((2..=6).contains(&ticks), "ticks {ticks}");
    })
    .await;
}

fn kind_name(kind: HarnessKind) -> &'static str {
    match kind {
        HarnessKind::Claude => "claude",
        HarnessKind::Codex => "codex",
        HarnessKind::Pi => "pi",
    }
}

// it: runs the %s adapter end to end with the prompt on stdin
#[tokio::test(flavor = "current_thread")]
async fn runs_the_adapters_end_to_end_with_the_prompt_on_stdin() {
    local(async {
        for kind in [HarnessKind::Claude, HarnessKind::Codex, HarnessKind::Pi] {
            let adapter = HarnessProfile {
                kind,
                model: Some("m1".to_string()),
                args: Some(vec!["--extra".to_string()]),
                context_limit: None,
            };
            let fixture = setup(adapter.clone());
            let mut options = fixture.options("reply hello there", 10_000);
            options
                .env
                .push(("FLEET_SESSION_ID".to_string(), "s-1".to_string()));
            options
                .env
                .push(("FLEET_SOCKET".to_string(), "/tmp/x.sock".to_string()));
            let result = run_one_shot(options).await.expect("run");
            assert_eq!(result.outcome, OneShotOutcome::Ok);
            assert_eq!(result.exit_code, Some(0));
            assert_eq!(result.text.as_deref(), Some("hello there"));
            assert_eq!(
                result.usage,
                Some(Usage {
                    input_tokens: 15,
                    cached_input_tokens: 7,
                    output_tokens: 2
                })
            );
            let entries = read_fake_log(&fixture.log);
            let entry = &entries[0];
            assert_eq!(entry["kind"], kind_name(kind));
            assert_eq!(entry["stdin"], "reply hello there");
            assert_eq!(entry["env"]["FLEET_SESSION_ID"], "s-1");
            assert_eq!(entry["env"]["FLEET_SOCKET"], "/tmp/x.sock");
            assert_eq!(
                entry["cwd"],
                text(&fs::canonicalize(fixture.dir.path()).expect("realpath"))
            );
            assert_eq!(entry["argv"], serde_json::json!(harness_args(&adapter)));
        }
    })
    .await;
}

// it: reports a harness error and a missing final event as error
#[tokio::test(flavor = "current_thread")]
async fn reports_a_harness_error_and_a_missing_final_event_as_error() {
    local(async {
        let fixture = setup(profile(HarnessKind::Codex));
        assert_eq!(
            fixture.run("fail bad model").await,
            OneShotResult {
                outcome: OneShotOutcome::Error,
                exit_code: Some(1),
                text: None,
                usage: None,
                error: Some("bad model".to_string()),
            }
        );
        assert_eq!(
            fixture.run("garbage").await,
            OneShotResult {
                outcome: OneShotOutcome::Error,
                exit_code: Some(0),
                text: None,
                usage: None,
                error: Some("no result in harness output".to_string()),
            }
        );
    })
    .await;
}

// it: reports spawn failures for a missing binary, a non-executable one and a missing cwd
#[tokio::test(flavor = "current_thread")]
async fn reports_spawn_failures_for_a_missing_binary_a_non_executable_one_and_a_missing_cwd() {
    local(async {
        let fixture = setup(profile(HarnessKind::Claude));
        let plain = fixture.dir.path().join("plain");
        fs::write(&plain, "#!/bin/sh\n").expect("write");
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).expect("chmod");
        let mut missing = fixture.options("reply hi", 10_000);
        missing.binary = text(&fixture.dir.path().join("missing"));
        let mut not_executable = fixture.options("reply hi", 10_000);
        not_executable.binary = text(&plain);
        let mut nowhere = fixture.options("reply hi", 10_000);
        nowhere.cwd = text(&fixture.dir.path().join("nowhere"));
        for options in [missing, not_executable, nowhere] {
            let result = run_one_shot(options).await.expect("run");
            assert_eq!(result.outcome, OneShotOutcome::SpawnFailed);
            assert_eq!(result.exit_code, None);
            assert!(result.error.is_some());
        }
    })
    .await;
}

struct BlindTable {
    asked: RefCell<Vec<i32>>,
}

impl ProcessTable for BlindTable {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        if pid == std::process::id() as i32 {
            return process_info(pid);
        }
        self.asked.borrow_mut().push(pid);
        None
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        fleet::peer::native::list_pids()
    }
}

// it: kills the harness and fails when its process cannot be read
#[tokio::test(flavor = "current_thread")]
async fn kills_the_harness_and_fails_when_its_process_cannot_be_read() {
    local(async {
        let fixture = setup(profile(HarnessKind::Claude));
        let table = Rc::new(BlindTable {
            asked: RefCell::default(),
        });
        let mut options = fixture.options("hang", 10_000);
        options.scanner = ProcessScanner::new(table.clone());
        let result = run_one_shot(options).await.expect("run");
        assert_eq!(
            result,
            OneShotResult {
                outcome: OneShotOutcome::SpawnFailed,
                exit_code: None,
                text: None,
                usage: None,
                error: Some("cannot read the harness process".to_string()),
            }
        );
        let asked = table.asked.borrow().clone();
        assert_eq!(asked.len(), 1);
        wait_for(|| !is_alive(i64::from(asked[0])), 1000).await;
    })
    .await;
}

// it: keeps the last 4 KiB of stderr
#[tokio::test(flavor = "current_thread")]
async fn keeps_the_last_4_kib_of_stderr() {
    local(async {
        let fixture = setup(profile(HarnessKind::Claude));
        let result = fixture.run("stderr 10000").await;
        assert_eq!(result.outcome, OneShotOutcome::Error);
        let error = result.error.unwrap_or_default();
        let tail = error.replace("claude exited with code 1: ", "");
        assert!(tail.len() <= STDERR_TAIL_BYTES);
        assert!(tail.len() > STDERR_TAIL_BYTES - 10);
        assert!(tail.ends_with("END"));
        assert!(!tail.contains("START"));
    })
    .await;
}

// it: kills the session tree on timeout, including a grandchild in its own session
#[tokio::test(flavor = "current_thread")]
async fn kills_the_session_tree_on_timeout_including_a_grandchild_in_its_own_session() {
    local(async {
        for mode in ["hang", "hang-setsid"] {
            let fixture = setup(profile(HarnessKind::Claude));
            // The test requires a grandchild, but starting the Node fixture
            // under load can take the whole timeout. Keep the 500 ms timer
            // stopped until the fixture has actually created its child.
            tokio::time::pause();
            let running = tokio::task::spawn_local(run_one_shot(fixture.options(mode, 500)));
            let log = fixture.log.clone();
            let ready = tokio::task::spawn_blocking(move || {
                let setup = Instant::now();
                while !std::fs::read_to_string(&log)
                    .is_ok_and(|text| text.contains(r#""grandchild":"#))
                {
                    if setup.elapsed() >= Duration::from_secs(8) {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                true
            })
            .await
            .expect("fixture readiness");
            tokio::time::resume();
            let started = Instant::now();
            let result = running.await.expect("runner").expect("run");
            assert!(ready, "missing grandchild");
            assert_eq!(result.outcome, OneShotOutcome::Timeout);
            assert_eq!(result.error.as_deref(), Some("timed out after 500 ms"));
            assert!(started.elapsed() < Duration::from_millis(4000));
            assert!(
                read_fake_log(&fixture.log)
                    .iter()
                    .any(|entry| entry.get("grandchild").is_some())
            );
            expect_all_dead(&fixture.log).await;
        }
    })
    .await;
}

// it: escalates to SIGKILL for a harness that traps SIGTERM
#[tokio::test(flavor = "current_thread")]
async fn escalates_to_sigkill_for_a_harness_that_traps_sigterm() {
    local(async {
        let fixture = setup(profile(HarnessKind::Claude));
        let signal = Rc::new(AbortSignal::default());
        let mut options = fixture.options("trap-ready", 10_000);
        options.signal = Some(Rc::clone(&signal));
        let running = tokio::task::spawn_local(run_one_shot(options));
        wait_for(
            || {
                read_fake_log(&fixture.log)
                    .iter()
                    .any(|entry| entry["ready"] == true)
            },
            5000,
        )
        .await;
        signal.abort();
        let result = running.await.expect("join").expect("run");
        assert_eq!(result.outcome, OneShotOutcome::Interrupted);
        assert!(
            read_fake_log(&fixture.log)
                .iter()
                .any(|entry| entry.get("trapped").is_some_and(|value| value != false))
        );
        expect_all_dead(&fixture.log).await;
    })
    .await;
}

// it: kills a grandchild left behind by a successful run
#[tokio::test(flavor = "current_thread")]
async fn kills_a_grandchild_left_behind_by_a_successful_run() {
    local(async {
        let fixture = setup(profile(HarnessKind::Pi));
        let result = fixture.run("linger done").await;
        assert_eq!(result.outcome, OneShotOutcome::Ok);
        assert_eq!(result.text.as_deref(), Some("done"));
        expect_all_dead(&fixture.log).await;
    })
    .await;
}

// it: stops a harness that floods stdout
#[tokio::test(flavor = "current_thread")]
async fn stops_a_harness_that_floods_stdout() {
    local(async {
        let fixture = setup(profile(HarnessKind::Claude));
        let result = fixture.run("flood").await;
        assert_eq!(result.outcome, OneShotOutcome::OutputTooLarge);
        assert_eq!(
            result.error,
            Some(format!("stdout exceeded {} bytes", 16 * 1024 * 1024))
        );
        expect_all_dead(&fixture.log).await;
    })
    .await;
}

// it: interrupts on abort and kills the tree
#[tokio::test(flavor = "current_thread")]
async fn interrupts_on_abort_and_kills_the_tree() {
    local(async {
        let fixture = setup(profile(HarnessKind::Claude));
        let signal = Rc::new(AbortSignal::default());
        let mut options = fixture.options("hang-setsid", 10_000);
        options.signal = Some(Rc::clone(&signal));
        let pending = run_one_shot(options);
        let abort = async {
            wait_for(
                || {
                    read_fake_log(&fixture.log)
                        .iter()
                        .any(|entry| entry.get("grandchild").is_some())
                },
                5000,
            )
            .await;
            signal.abort();
        };
        let (result, ()) = tokio::join!(pending, abort);
        assert_eq!(result.expect("run").outcome, OneShotOutcome::Interrupted);
        expect_all_dead(&fixture.log).await;
    })
    .await;
}

// it: survives a harness that exits without reading a 1 MiB prompt
#[tokio::test(flavor = "current_thread")]
async fn survives_a_harness_that_exits_without_reading_a_1_mib_prompt() {
    local(async {
        let fixture = setup(HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: Some(vec!["--fake-exit-early".to_string()]),
            context_limit: None,
        });
        let result = fixture.run(&"x".repeat(1024 * 1024)).await;
        assert_eq!(result.outcome, OneShotOutcome::Error);
        assert_eq!(result.exit_code, Some(1));
        let entries = read_fake_log(&fixture.log);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["early"], true);
    })
    .await;
}

fn node() -> String {
    text(&node_path())
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

// it: resolves with the command's stdout
#[tokio::test(flavor = "current_thread")]
async fn resolves_with_the_commands_stdout() {
    let output = read_command(
        &node(),
        &strings(&["-e", "process.stdout.write('ok')"]),
        5000,
        None,
    )
    .await;
    assert_eq!(output, Ok("ok".to_string()));
}

// it: runs in the given folder with the given environment
#[tokio::test(flavor = "current_thread")]
async fn runs_in_the_given_folder_with_the_given_environment() {
    let dir = temp_dir();
    let real = fs::canonicalize(dir.path()).expect("realpath");
    let options = ReadCommandOptions {
        health: None,
        cwd: Some(real.clone()),
        env: Some(strings_pairs(&[("FLEET_T", "x")])),
        stdin: None,
    };
    let output = read_command(
        &node(),
        &strings(&[
            "-e",
            "process.stdout.write(process.cwd() + ' ' + process.env.FLEET_T)",
        ]),
        5000,
        Some(&options),
    )
    .await;
    assert_eq!(output, Ok(format!("{} x", text(&real))));
}

fn strings_pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

// it: rejects a command that fails
#[tokio::test(flavor = "current_thread")]
async fn rejects_a_command_that_fails() {
    let error = read_command(&node(), &strings(&["-e", "process.exit(3)"]), 5000, None)
        .await
        .expect_err("fails");
    assert!(
        error.contains(&format!("{} failed: Command failed", node())),
        "{error}"
    );
}

// it: cuts each argument of a failed command to its first line and 80 characters
#[tokio::test(flavor = "current_thread")]
async fn cuts_each_argument_of_a_failed_command_to_one_short_line() {
    let dir = temp_dir();
    let long = format!("process.exit(3)//{}\n//second line", "x".repeat(100));
    let cut: String = long.chars().take(80).collect();
    for (name, truncated) in [("node".to_string(), false), ("n".repeat(100), true)] {
        let binary = dir.path().join(name);
        std::os::unix::fs::symlink(node_path(), &binary).expect("link node");
        let binary = text(&binary);
        assert_eq!(binary.chars().count() > 80, truncated, "{binary}");
        let displayed = if truncated {
            format!("{}…", binary.chars().take(80).collect::<String>())
        } else {
            binary.clone()
        };
        let error = read_command(&binary, &strings(&["-e", &long]), 5000, None)
            .await
            .expect_err("fails");
        assert!(
            error.contains(&format!("Command failed: {displayed} -e {cut}…\n")),
            "{error}"
        );
        assert!(!error.contains("second line"), "{error}");
    }
}

// it: rejects and kills a command over its timeout
#[tokio::test(flavor = "current_thread")]
async fn rejects_and_kills_a_command_over_its_timeout() {
    let error = read_command(
        &node(),
        &strings(&["-e", "setTimeout(() => {}, 60000)"]),
        200,
        None,
    )
    .await
    .expect_err("times out");
    assert!(
        error.contains(&format!("{} timed out after 200 ms", node())),
        "{error}"
    );
}

// it: rejects a command that prints over the bound
#[tokio::test(flavor = "current_thread")]
async fn rejects_a_command_that_prints_over_the_bound() {
    let script = format!(
        "process.stdout.write(\"x\".repeat({}))",
        READ_COMMAND_BYTES + 1
    );
    let error = read_command(&node(), &strings(&["-e", &script]), 5000, None)
        .await
        .expect_err("too large");
    assert!(
        error.contains(&format!("printed over {READ_COMMAND_BYTES} bytes")),
        "{error}"
    );
}

fn with_stdin(input: String) -> ReadCommandOptions {
    ReadCommandOptions {
        stdin: Some(input),
        ..ReadCommandOptions::default()
    }
}

// it: writes the input to the command's stdin and closes it at the end
#[tokio::test(flavor = "current_thread")]
async fn writes_the_input_to_stdin_and_closes_it() {
    let output = read_command(
        "/bin/cat",
        &[],
        5000,
        Some(&with_stdin("hello key".to_string())),
    )
    .await;
    assert_eq!(output, Ok("hello key".to_string()));
}

// it: feeds 1 MiB through stdin while the output is read
#[tokio::test(flavor = "current_thread")]
async fn feeds_one_mebibyte_through_stdin() {
    let output = read_command(
        "/usr/bin/wc",
        &strings(&["-c"]),
        10_000,
        Some(&with_stdin("x".repeat(1 << 20))),
    )
    .await
    .expect("wc");
    assert_eq!(output.trim(), (1 << 20).to_string());
}

// it: returns when the command never reads its stdin
#[tokio::test(flavor = "current_thread")]
async fn returns_when_the_command_never_reads_its_stdin() {
    let started = Instant::now();
    let output = read_command(
        "/bin/sh",
        &strings(&["-c", "sleep 0.2; echo ok"]),
        10_000,
        Some(&with_stdin("x".repeat(1 << 20))),
    )
    .await;
    assert_eq!(output, Ok("ok\n".to_string()));
    assert!(started.elapsed() < Duration::from_secs(5));
}

// it: still kills a command over its timeout while it has input to read
#[tokio::test(flavor = "current_thread")]
async fn kills_a_command_over_its_timeout_with_input() {
    let error = read_command(
        "/bin/sh",
        &strings(&["-c", "sleep 60"]),
        200,
        Some(&with_stdin("x".repeat(1 << 20))),
    )
    .await
    .expect_err("times out");
    assert!(error.contains("timed out after 200 ms"), "{error}");
}

#[test]
fn native_snapshot_matches_stable_process_identity() {
    let pid = std::process::id() as i32;
    let snapshot = fleet::peer::native::process_snapshot().expect("batch snapshot");
    assert_eq!(snapshot.get(&pid).copied(), process_info(pid));
    assert!(snapshot.contains_key(&pid));
    assert!(!snapshot.contains_key(&0));
}

#[tokio::test(flavor = "current_thread")]
async fn scan_cadence_stays_fast_with_a_slow_housekeeping_listener() {
    local(async {
        let table = Rc::new(CountingTable {
            lists: Cell::new(0),
        });
        let scanner = ProcessScanner::with_interval(table.clone(), 25);
        let _pane = scanner.add(Rc::new(Tracker::new(
            table.clone(),
            std::process::id() as i32,
        )));
        let calls = Rc::new(Cell::new(0));
        let _housekeeping = scanner.on_scan_every(
            Duration::from_secs(60),
            Rc::new({
                let calls = Rc::clone(&calls);
                move |_| calls.set(calls.get() + 1)
            }),
        );
        wait_for(|| table.lists.get() >= 2, 500).await;
        assert_eq!(calls.get(), 1);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn the_scanner_recovers_after_a_listener_unwinds() {
    local(async {
        let table = Rc::new(CountingTable {
            lists: Cell::new(0),
        });
        let scanner = ProcessScanner::with_interval(table.clone(), 60_000);
        let _tracker = scanner.add(Rc::new(Tracker::new(table, std::process::id() as i32)));
        let broken = scanner.on_scan(Rc::new(|_| panic!("test listener failed")));
        let result = tokio::time::timeout(Duration::from_secs(1), scanner.refresh(None))
            .await
            .expect("waiter is released");
        assert!(result.is_err());
        broken.remove();
        tokio::time::timeout(Duration::from_secs(1), scanner.refresh(None))
            .await
            .expect("next scan completes")
            .expect("next scan succeeds");
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn the_scanner_follows_a_real_orphan_that_left_its_session() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    local(async {
        let table: Rc<dyn ProcessTable> = Rc::new(load_native());
        let scanner = ProcessScanner::with_interval(Rc::clone(&table), 60_000);
        let other = scanner.add(Rc::new(Tracker::new(Rc::clone(&table), i32::MAX)));
        let mut root = Command::new(node_path())
            .args(["-e", ORPHAN])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the tree");
        let mut input = root.stdin.take().expect("stdin");
        let mut lines = BufReader::new(root.stdout.take().expect("stdout")).lines();
        let mut next = || lines.next().expect("a line").expect("text");
        assert_eq!(next(), "ready");
        scanner.refresh(None).await.expect("scan for another tree");

        let tracker = Rc::new(Tracker::new(Rc::clone(&table), root.id() as i32));
        let _pane = scanner.add(Rc::clone(&tracker));
        other.remove();
        scanner.refresh(None).await.expect("scan the tree");
        input.write_all(b"fork\n").expect("ask for the orphan");
        let orphan: i32 = next().parse().expect("a pid");
        scanner.refresh(None).await.expect("scan the new process");
        input.write_all(b"leave\n").expect("end its parent");
        assert_eq!(next(), "left");
        scanner.refresh(None).await.expect("scan the orphan");
        let info = process_info(orphan).expect("the orphan runs");
        assert_ne!(info.ppid, root.id() as i32);
        assert!(tracker.matches(orphan, info.started_at_ms));
        tracker.signal(libc::SIGKILL);
        root.wait().expect("reap the root");
        wait_for(|| !is_alive(orphan.into()), 1000).await;
    })
    .await;
}

struct WorkerTable;

impl ProcessTable for WorkerTable {
    fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
        process_info(pid)
    }

    fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
        panic!("native worker must own the scan")
    }

    fn snapshot_reader(&self) -> Option<fleet::peer::native::SnapshotReader> {
        Some(|| {
            std::thread::sleep(Duration::from_millis(200));
            Ok(Default::default())
        })
    }

    fn snapshot(&self) -> Result<fleet::peer::native::ProcessSnapshot, NativeError> {
        let pid = std::process::id() as i32;
        let root = process_info(pid).expect("current process");
        Ok([
            (pid, root),
            (
                1_000_000,
                ProcessInfo {
                    ppid: pid,
                    started_at_ms: root.started_at_ms + 1.0,
                    ..root
                },
            ),
        ]
        .into())
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_slow_native_read_does_not_block_other_local_work() {
    local(async {
        let table: Rc<dyn ProcessTable> = Rc::new(WorkerTable);
        let scanner = ProcessScanner::new(Rc::clone(&table));
        let tracker = Rc::new(Tracker::new(table, std::process::id() as i32));
        let _pane = scanner.add(Rc::clone(&tracker));
        let scan = scanner.refresh(None);
        tokio::pin!(scan);
        tokio::select! {
            biased;
            result = &mut scan => panic!("scan finished ahead of the local timer: {result:?}"),
            _ = tokio::time::sleep(Duration::from_millis(10)) => {},
        }
        tracker.scan(None);
        let child_birth = tracker.root_started_at_ms().expect("root birth") + 1.0;
        assert!(tracker.matches(1_000_000, child_birth));
        scan.await.expect("worker scan");
        assert!(tracker.matches(1_000_000, child_birth));
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn command_deadline_bounds_inherited_output_pipes() {
    for redirect in ["2>/dev/null", ">/dev/null"] {
        let dir = temp_dir();
        let ready = dir.path().join("ready");
        let script = format!("(sleep 3) {redirect} & touch \"$1\"");
        let args = vec!["-c".into(), script, "fixture".into(), text(&ready)];
        let started = Instant::now();
        let result = read_command("/bin/sh", &args, 750, None).await;
        assert!(ready.exists(), "fixture did not start its descendant");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(result.unwrap_err().contains("timed out"));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn command_preserves_overflow_with_an_inherited_pipe() {
    let script = format!(
        "sleep 3 & exec head -c {} /dev/zero",
        READ_COMMAND_BYTES + 1
    );
    let started = Instant::now();
    let error = read_command("/bin/sh", &strings(&["-c", &script]), 1000, None)
        .await
        .expect_err("over limit");
    assert!(error.contains("printed over"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn indexed_tracker_scan_follows_deep_descendants_exited_leaders_and_rejects_reuse() {
    use std::cell::RefCell;
    use std::collections::HashMap;

    struct FakeTable(RefCell<HashMap<i32, ProcessInfo>>);
    impl ProcessTable for FakeTable {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            self.0.borrow().get(&pid).copied()
        }
        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            Ok(self.0.borrow().keys().copied().collect())
        }
    }

    let table = Rc::new(FakeTable(RefCell::new(HashMap::from([(
        100,
        ProcessInfo {
            ppid: 1,
            pgid: 100,
            sid: 100,
            started_at_ms: 1000.0,
        },
    )]))));
    let tracker = Tracker::new(Rc::clone(&table) as Rc<dyn ProcessTable>, 100);
    // Root 100 exits, leaving session 100; child 200 reparented to init (ppid 1) stays in sid 100;
    // child 200 spawns session leader 300 (sid 300), which spawns grandchild 400 (sid 300);
    // unrelated PID 500 in sid 100 with earlier start time must be rejected.
    *table.0.borrow_mut() = HashMap::from([
        (
            200,
            ProcessInfo {
                ppid: 1,
                pgid: 200,
                sid: 100,
                started_at_ms: 1100.0,
            },
        ),
        (
            300,
            ProcessInfo {
                ppid: 200,
                pgid: 300,
                sid: 300,
                started_at_ms: 1200.0,
            },
        ),
        (
            400,
            ProcessInfo {
                ppid: 1,
                pgid: 400,
                sid: 300,
                started_at_ms: 1300.0,
            },
        ),
        (
            500,
            ProcessInfo {
                ppid: 1,
                pgid: 500,
                sid: 100,
                started_at_ms: 900.0,
            },
        ),
    ]);
    tracker.scan(None);
    assert!(tracker.matches(200, 1100.0));
    assert!(tracker.matches(300, 1200.0));
    assert!(tracker.matches(400, 1300.0));
    assert!(!tracker.matches(500, 900.0));
    assert!(!tracker.matches(200, 1101.0));
}

#[tokio::test]
async fn caller_scan_follows_parent_and_session_edges_without_pruning_other_members() {
    local(async {
        let table = fake_table(&[
            (100, proc(1, 100, 10.0, None)),
            (101, proc(100, 100, 11.0, None)),
        ]);
        let tracker = Rc::new(Tracker::new(table.clone(), 100));
        tracker.scan(None);
        let scanner = ProcessScanner::new(table.clone());
        let _subscription = scanner.add(tracker.clone());
        table.failing.set(true);
        table.processes.borrow_mut().remove(&100);
        table.processes.borrow_mut().extend([
            (102, proc(1, 100, 12.0, None)),
            (103, proc(102, 103, 13.0, None)),
            (104, proc(1, 103, 14.0, None)),
        ]);
        let snapshot = scanner.caller_snapshot(104).unwrap();
        assert_eq!(snapshot.len(), 3);
        let classify = |tracked: bool| {
            fleet::peer::caller::classify_caller(
                104,
                &|pid, birth| (tracked && tracker.matches(pid, birth)).then(|| "s1".into()),
                &|_, _| None,
                &|pid| snapshot.get(&pid).copied(),
                14.0,
            )
        };
        assert_eq!(classify(false), fleet::peer::caller::Caller::Owner);
        assert_eq!(
            classify(true),
            fleet::peer::caller::Caller::Session {
                session_id: "s1".into()
            }
        );
        assert!(tracker.matches(104, 14.0));
        assert!(tracker.matches(101, 11.0));
        table.processes.borrow_mut().extend([
            (100, proc(1, 100, 15.0, None)),
            (105, proc(1, 100, 16.0, None)),
        ]);
        scanner.caller_snapshot(105).unwrap();
        assert!(!tracker.matches(105, 16.0));
    })
    .await;
}

#[tokio::test]
async fn caller_waits_for_discovery_before_classifying_a_reparented_session() {
    struct Overlap;
    impl ProcessTable for Overlap {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            match pid {
                100 => Some(proc(1, 100, 10.0, Some(222))),
                102 => Some(proc(1, 102, 12.0, None)),
                _ => None,
            }
        }
        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            panic!("unexpected full scan")
        }
        fn snapshot_reader(&self) -> Option<fleet::peer::native::SnapshotReader> {
            Some(|| {
                Ok([
                    (100, proc(1, 100, 10.0, None)),
                    (101, proc(100, 101, 11.0, None)),
                    (102, proc(101, 102, 12.0, None)),
                ]
                .into())
            })
        }
    }
    local(async {
        let table: Rc<dyn ProcessTable> = Rc::new(Overlap);
        let scanner = ProcessScanner::with_interval(table.clone(), 60000);
        let tracker = Rc::new(Tracker::new(table, 100));
        let _subscription = scanner.add(tracker.clone());
        let published = Rc::new(Cell::new(0));
        let seen = published.clone();
        let _listener = scanner.on_scan(Rc::new(move |_| seen.set(seen.get() + 1)));
        let scan = scanner.refresh(None);
        tokio::pin!(scan);
        // Poll once to admit the scan without yielding to its publisher.
        tokio::select! {
            biased;
            _ = &mut scan => panic!("worker already published"),
            _ = std::future::ready(()) => {}
        }
        assert!(scanner.caller_snapshot(102).is_err());
        let prepare =
            fleet::daemon::socket::scan_preparer(scanner.clone(), None, Duration::from_secs(2));
        prepare().await.unwrap();
        let snapshot = scanner.caller_snapshot(102).unwrap();
        let caller = fleet::peer::caller::classify_caller(
            102,
            &|pid, birth| tracker.matches(pid, birth).then(|| "tracked".into()),
            &|_, _| None,
            &|pid| snapshot.get(&pid).copied(),
            12.0,
        );
        assert_eq!(
            caller,
            fleet::peer::caller::Caller::Session {
                session_id: "tracked".into()
            }
        );
        scan.await.unwrap();
        assert!(tracker.matches(101, 11.0));
        assert_eq!(published.get(), 1);
    })
    .await;
}
