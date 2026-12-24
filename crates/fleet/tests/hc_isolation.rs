mod common;
#[path = "common/hc.rs"]
mod hc;
#[path = "common/platform.rs"]
mod platform;

use common::{temp_dir, text};
use fleet::runtime::hc::{HcOptions, create_hc};
use fleet::runtime::{AgentStart, PaneRuntime};
use hc::IsolatedHc;
use platform::{is_alive, read_fake_log, wait_for_sync};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::SystemTime;

#[cfg(not(target_os = "linux"))]
const LAUNCHD_PREFIX: &str = "dev.herdr.core.";

/// The user units a core starts for itself (systemd).
#[cfg(target_os = "linux")]
fn launchd_jobs() -> BTreeSet<String> {
    let units = [
        "list-units",
        "--user",
        "--all",
        "--plain",
        "--no-legend",
        "hc-*",
    ];
    Command::new("systemctl")
        .args(units)
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| line.split_whitespace().next())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(not(target_os = "linux"))]
fn launchd_jobs() -> BTreeSet<String> {
    let output = Command::new("/bin/launchctl")
        .arg("list")
        .output()
        .expect("launchctl list");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .filter(|label| label.starts_with(LAUNCHD_PREFIX))
        .map(str::to_string)
        .collect()
}

fn launchd_dirs() -> BTreeSet<String> {
    fs::read_dir("/tmp")
        .expect("read /tmp")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("hc-launchd-"))
        .collect()
}

fn parent_of(pid: u32) -> Option<u32> {
    let output = Command::new("/bin/ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

fn pane_env(path: &Path) -> Vec<(String, String)> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn value_of<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn owner_hc_dirs() -> Vec<(PathBuf, Option<SystemTime>)> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    [".local/state/herdr-core", ".config/herdr-core"]
        .iter()
        .map(|dir| {
            let path = home.join(dir);
            let modified = fs::metadata(&path).and_then(|meta| meta.modified()).ok();
            (path, modified)
        })
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn runs_the_core_and_its_agents_inside_a_scratch_root_only() {
    let owner_dirs_before = owner_hc_dirs();
    let jobs_before = launchd_jobs();
    let dirs_before = launchd_dirs();
    let Some(mut core) = IsolatedHc::start() else {
        return;
    };
    let root = core.root.clone();
    let core_pid = core.core_pid().expect("core pid");
    assert_eq!(parent_of(core_pid), Some(std::process::id()));
    assert!(core.socket().starts_with(&root));
    core.install_agent("claude");
    let herdr: Rc<dyn PaneRuntime> = Rc::new(create_hc(HcOptions {
        health: None,
        binary: text(&core.binary),
        env: core.env(),
        notifier: "/usr/bin/true".to_string(),
        app: None,
    }));
    let cwd = temp_dir();
    let agent_log = root.join("agent.jsonl");
    let created = herdr
        .workspace_create(
            &text(cwd.path()),
            "fleet:iso",
            &[("FAKE_AGENT_LOG".to_string(), text(&agent_log))],
        )
        .await
        .expect("workspace create");
    let shell_env = root.join("shell.env");
    core.cli(&[
        "send",
        "--json",
        "--force",
        &created.pane_id,
        &format!("env > {}", shell_env.display()),
    ])
    .expect("send env");
    wait_for_sync(|| !pane_env(&shell_env).is_empty(), 10_000);
    let env = pane_env(&shell_env);
    for (key, wanted) in core.env() {
        if key == hc::LAUNCHD_BYPASS.0 {
            continue;
        }
        assert_eq!(
            value_of(&env, &key),
            Some(wanted.as_str()),
            "{key} in the pane"
        );
    }
    herdr
        .agent_start(AgentStart {
            name: "iso",
            kind: "claude",
            pane_id: &created.pane_id,
            timeout_ms: Some(15_000),
            args: &[],
        })
        .await
        .expect("agent start");
    let agent_pid = read_fake_log(&agent_log)[0]["pid"]
        .as_i64()
        .expect("agent pid");
    assert!(is_alive(agent_pid));

    core.stop();
    assert!(!is_alive(core_pid as i64), "the core stopped");
    wait_for_sync(|| !is_alive(agent_pid), 5_000);

    core.cli(&["server", "status", "--json"])
        .expect("an accidental client call starts a scratch core");
    let jobs = launchd_jobs();
    core.cli(&["server", "stop", "--json"])
        .expect("stop the scratch core");
    assert_eq!(jobs, jobs_before, "no launchd job, even on autostart");
    wait_for_sync(
        || std::os::unix::net::UnixStream::connect(core.socket()).is_err(),
        5_000,
    );

    drop(core);
    assert!(!root.exists(), "the scratch root is removed");
    assert_eq!(launchd_jobs(), jobs_before, "no launchd job left");
    assert_eq!(launchd_dirs(), dirs_before, "no launchd handshake dir left");
    assert_eq!(
        owner_hc_dirs(),
        owner_dirs_before,
        "the owner's hc dirs are untouched"
    );
}
