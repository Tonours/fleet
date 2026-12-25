mod common;
#[path = "common/platform.rs"]
mod platform;

use fleet::peer::native;
use platform::{TrackedChild, fake_herdr, read_fake_log, wait_for_sync};
use serde_json::{Value, json};
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use tempfile::TempDir;

#[test]
#[ignore = "subprocess fixture owner, invoked by the lifetime test"]
fn fixture_owner_child() {
    let ready = std::env::var_os("FLEET_OWNER_READY").expect("child coordination path");
    let fake = fake_herdr();
    fs::write(
        &ready,
        json!({"binary": fake.binary, "dir": fake.dir}).to_string(),
    )
    .expect("publish fixture");
    loop {
        if fake.dir.join("drop").exists() {
            drop(fake);
            fs::write(PathBuf::from(&ready).with_extension("dropped"), "done")
                .expect("signal drop");
            return;
        }
        if fake.dir.join("exhaust").exists() {
            wait_for_sync(|| fake.owner_connections() > 0, 5000);
            let mut ready = fs::File::create(fake.dir.join("exhausted")).expect("pressure signal");
            let mut limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            // Only this disposable owner subprocess changes its own descriptor limit.
            unsafe {
                assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit), 0);
            }
            let low = libc::rlimit {
                rlim_cur: 64.min(limit.rlim_cur),
                rlim_max: limit.rlim_max,
            };
            unsafe {
                assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &low), 0);
            }
            let mut files = Vec::new();
            while let Ok(file) = fs::File::open("/dev/null") {
                files.push(file);
            }
            ready.write_all(b"ready").expect("signal pressure");
            std::thread::sleep(Duration::from_millis(1000));
            drop(files);
            unsafe {
                assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &limit), 0);
            }
            fs::remove_file(fake.dir.join("exhaust")).expect("clear pressure");
            fs::write(fake.dir.join("recovered"), "ready").expect("signal recovery");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Owner {
    runner: TrackedChild,
    root: TempDir,
    binary: PathBuf,
    dir: PathBuf,
}

impl Owner {
    fn start() -> Self {
        let root = common::temp_dir();
        let ready = root.path().join("ready.json");
        let runner = TrackedChild(
            Command::new(std::env::current_exe().expect("test binary"))
                .args(common::again::only(module_path!(), "fixture_owner_child"))
                .args(["--ignored", "--nocapture"])
                .env("FLEET_OWNER_READY", &ready)
                .env("FLEET_TEST_TMP", root.path())
                .stdout(Stdio::null())
                .spawn()
                .expect("start fixture owner"),
        );
        let mut config = None;
        wait_for_sync(
            || {
                config = fs::read_to_string(&ready)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok());
                config.is_some()
            },
            5000,
        );
        let config = config.expect("fixture paths");
        Self {
            runner,
            root,
            binary: PathBuf::from(config["binary"].as_str().expect("binary")),
            dir: PathBuf::from(config["dir"].as_str().expect("dir")),
        }
    }

    fn command(&mut self, args: &[&str]) {
        let output = Command::new(&self.binary)
            .args(args)
            .env("FAKE_HERDR_DIR", &self.dir)
            .env("FLEET_SOCKET", self.root.path().join("absent.sock"))
            .output()
            .expect("run fake CLI");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn kill(&mut self) {
        self.runner.0.kill().expect("SIGKILL owner");
        self.runner.0.wait().expect("reap owner");
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.runner.0.kill();
        let _ = self.runner.0.wait();
        // This private directory also lets the legacy watchdog clean up a failing baseline.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn detached_roles_survive_cli_exit_and_die_with_the_test_runner() {
    let mut owner = Owner::start();
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    owner.command(&[
        "agent",
        "start",
        "a",
        "--kind",
        "claude",
        "--pane",
        "w1:p1",
        "--timeout",
        "5000",
    ]);
    owner.command(&[
        "agent",
        "prompt",
        "a",
        "linger ignore",
        "--wait",
        "--timeout",
        "5000",
    ]);
    owner.command(&[
        "agent",
        "prompt",
        "a",
        "orphan status",
        "--wait",
        "--timeout",
        "5000",
    ]);
    let pids: Vec<i32> = ["__shell", "__agent", "__linger", "__orphan-grandchild"]
        .into_iter()
        .map(|role| {
            read_fake_log(&owner.dir.join("pids.jsonl"))
                .into_iter()
                .find(|entry| entry["role"] == role)
                .expect("long-lived role")["pid"]
                .as_i64()
                .expect("pid") as i32
        })
        .collect();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(
        pids.iter().all(|pid| native::process_info(*pid).is_some()),
        "a live owner must outlive the immediate CLI parents"
    );
    assert!(
        owner.dir.join("w1_p1/orphan.json").exists(),
        "the intentional orphan must still perform its request"
    );
    let path = owner.dir.join("owner.sock");
    fs::remove_file(&path).expect("unlink the original owner endpoint");
    let replacement = UnixListener::bind(&path).expect("replacement owner endpoint");
    replacement
        .set_nonblocking(true)
        .expect("nonblocking replacement");
    owner.kill();
    wait_for_sync(
        || pids.iter().all(|pid| native::process_info(*pid).is_none()),
        10_000,
    );
    assert_eq!(
        replacement
            .accept()
            .expect_err("fixtures must not reconnect to a replacement owner")
            .kind(),
        ErrorKind::WouldBlock
    );
    assert!(
        owner.dir.exists(),
        "runner death must work even while the fixture directory remains"
    );
}

#[test]
fn missing_or_invalid_owner_channel_does_not_leave_a_hanging_role() {
    for malformed in [false, true] {
        let fake = fake_herdr();
        let path = fake.dir.join("owner.sock");
        let _ = fs::remove_file(&path);
        if malformed {
            fs::write(&path, "not a socket").expect("invalid owner channel");
        }
        let mut child = TrackedChild(
            Command::new(&fake.pane)
                .arg("__hang")
                .env("FAKE_HERDR_DIR", &fake.dir)
                .spawn()
                .expect("spawn hanging role"),
        );
        wait_for_sync(|| child.0.try_wait().expect("child status").is_some(), 2000);
    }
}

fn busy_command(owner: &mut Owner) -> Vec<i32> {
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    owner.command(&[
        "agent",
        "start",
        "busy",
        "--kind",
        "claude",
        "--pane",
        "w1:p1",
        "--timeout",
        "5000",
    ]);
    let ready = owner.root.path().join("command.json");
    let script = format!(
        "const child = require('node:child_process').spawn('/bin/sleep', ['15']); require('node:fs').writeFileSync({}, JSON.stringify([process.pid, child.pid])); child.on('exit', () => process.exit(0));",
        serde_json::to_string(&ready).expect("path")
    );
    let command = json!([platform::node_path(), "-e", script]);
    owner.command(&["agent", "prompt", "busy", &format!("exec 0 {command}")]);
    let mut command_pids = None;
    wait_for_sync(
        || {
            command_pids = fs::read_to_string(&ready)
                .ok()
                .and_then(|text| serde_json::from_str::<Vec<i32>>(&text).ok());
            command_pids.is_some()
        },
        5000,
    );
    let mut pids = command_pids.expect("running command and child");
    let agent = read_fake_log(&owner.dir.join("pids.jsonl"))
        .into_iter()
        .find(|entry| entry["role"] == "__agent")
        .expect("agent")["pid"]
        .as_i64()
        .expect("agent pid") as i32;
    assert!(
        pids.iter()
            .all(|pid| native::process_info(*pid).is_some_and(|info| info.pgid == agent)),
        "commands must keep the agent ancestry and process group"
    );
    pids.push(agent);
    pids
}

#[test]
fn owner_death_stops_a_busy_agent_and_its_command_group() {
    let mut owner = Owner::start();
    let pids = busy_command(&mut owner);
    owner.kill();
    wait_for_sync(
        || pids.iter().all(|pid| native::process_info(*pid).is_none()),
        10_000,
    );
}

#[test]
fn accept_resource_errors_preserve_existing_fixtures_and_recover() {
    let mut owner = Owner::start();
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    let first = read_fake_log(&owner.dir.join("pids.jsonl"))[0]["pid"]
        .as_i64()
        .expect("shell pid") as i32;
    std::thread::sleep(Duration::from_millis(100));
    fs::write(owner.dir.join("exhaust"), "now").expect("request fd pressure");
    wait_for_sync(
        || fs::read(owner.dir.join("exhausted")).is_ok_and(|bytes| bytes == b"ready"),
        5000,
    );
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    wait_for_sync(|| owner.dir.join("recovered").exists(), 5000);
    assert!(
        native::process_info(first).is_some(),
        "accept errors must preserve already-connected fixtures"
    );
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    let last = read_fake_log(&owner.dir.join("pids.jsonl"))
        .last()
        .expect("new shell")["pid"]
        .as_i64()
        .expect("pid") as i32;
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        native::process_info(last).is_some(),
        "new fixtures must connect after descriptor pressure ends"
    );
}

#[test]
fn hanging_cli_exits_with_its_owner() {
    let mut owner = Owner::start();
    fs::write(owner.dir.join("output-mode.json"), r#"{"mode":"hang"}"#).expect("hang mode");
    let mut hanging = TrackedChild(
        Command::new(&owner.binary)
            .args(["workspace", "list"])
            .env("FAKE_HERDR_DIR", &owner.dir)
            .stdout(Stdio::null())
            .spawn()
            .expect("hanging CLI"),
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(hanging.0.try_wait().expect("CLI status").is_none());
    owner.kill();
    wait_for_sync(|| hanging.0.try_wait().expect("CLI exit").is_some(), 2000);
}

#[test]
fn normal_drop_stops_a_busy_agent_and_its_command_group() {
    let mut owner = Owner::start();
    let pids = busy_command(&mut owner);
    fs::write(owner.dir.join("drop"), "now").expect("request normal fixture drop");
    wait_for_sync(|| owner.root.path().join("ready.dropped").exists(), 10_000);
    wait_for_sync(
        || pids.iter().all(|pid| native::process_info(*pid).is_none()),
        2000,
    );
}

#[test]
fn command_completion_does_not_finish_the_next_work_or_disable_escape() {
    let mut owner = Owner::start();
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    owner.command(&[
        "agent",
        "start",
        "busy",
        "--kind",
        "claude",
        "--pane",
        "w1:p1",
        "--timeout",
        "5000",
    ]);
    let ready = owner.root.path().join("executing");
    let script = format!(
        "require('node:fs').writeFileSync({}, 'started'); setTimeout(() => process.exit(0), 500);",
        serde_json::to_string(&ready).expect("path")
    );
    let argv = json!([platform::node_path(), "-e", script]);
    owner.command(&["agent", "prompt", "busy", &format!("exec 0 {argv}")]);
    wait_for_sync(|| ready.exists(), 5000);
    owner.command(&["agent", "prompt", "busy", "work 10000"]);
    let screen = owner.dir.join("w1_p1/screen.txt");
    wait_for_sync(
        || fs::read_to_string(&screen).is_ok_and(|text| text.contains("status")),
        5000,
    );
    std::thread::sleep(Duration::from_millis(100));
    let state: Value = serde_json::from_str(
        &fs::read_to_string(owner.dir.join("w1_p1/agent.json")).expect("agent state"),
    )
    .expect("json");
    assert_eq!(
        state["status"], "working",
        "old completion must not finish subsequent work"
    );
    owner.command(&["agent", "send-keys", "w1:p1", "esc"]);
    wait_for_sync(
        || fs::read_to_string(&screen).is_ok_and(|text| text.contains("interrupted")),
        2000,
    );
}

#[test]
fn commands_in_one_inbox_batch_serialize_and_retire_earlier_completion() {
    let mut owner = Owner::start();
    owner.command(&["workspace", "create", "--cwd", "/tmp"]);
    owner.command(&[
        "agent",
        "start",
        "busy",
        "--kind",
        "claude",
        "--pane",
        "w1:p1",
        "--timeout",
        "5000",
    ]);
    let command = |name: &str| {
        let started = owner.root.path().join(format!("{name}.started"));
        let release = owner.root.path().join(format!("{name}.release"));
        let script = format!(
            "const fs=require('node:fs'); fs.writeFileSync({}, 'started'); setInterval(()=>{{if(fs.existsSync({}))process.exit(0)}},5);",
            serde_json::to_string(&started).expect("path"),
            serde_json::to_string(&release).expect("path")
        );
        format!("exec 0 {}", json!([platform::node_path(), "-e", script]))
    };
    let batch = ["work 50".to_string(), command("first"), command("second")]
        .iter()
        .map(|prompt| format!("{}\n", json!({"prompt":prompt})))
        .collect::<String>();
    fs::write(owner.dir.join("w1_p1/inbox.jsonl"), batch).expect("one inbox batch");
    wait_for_sync(|| owner.root.path().join("first.started").exists(), 5000);
    std::thread::sleep(Duration::from_millis(100));
    let state: Value = serde_json::from_str(
        &fs::read_to_string(owner.dir.join("w1_p1/agent.json")).expect("state"),
    )
    .expect("json");
    assert_eq!(
        state["status"], "working",
        "earlier timer must not finish the active command"
    );
    assert!(
        !owner.root.path().join("second.started").exists(),
        "a second command cannot start before the first releases"
    );
    fs::write(owner.root.path().join("first.release"), "now").expect("release first");
    wait_for_sync(|| owner.root.path().join("second.started").exists(), 5000);
    owner.command(&["agent", "prompt", "busy", "work 10000"]);
    fs::write(owner.root.path().join("second.release"), "now").expect("release second");
    let screen = owner.dir.join("w1_p1/screen.txt");
    wait_for_sync(
        || fs::read_to_string(&screen).is_ok_and(|text| text.matches("status").count() == 2),
        5000,
    );
    std::thread::sleep(Duration::from_millis(100));
    let state: Value = serde_json::from_str(
        &fs::read_to_string(owner.dir.join("w1_p1/agent.json")).expect("state"),
    )
    .expect("json");
    assert_eq!(state["status"], "working");
    owner.command(&["agent", "send-keys", "w1:p1", "esc"]);
    wait_for_sync(
        || fs::read_to_string(&screen).is_ok_and(|text| text.contains("interrupted")),
        2000,
    );
}
