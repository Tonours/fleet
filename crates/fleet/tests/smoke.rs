//! Port of `test/smoke.test.ts` (`scripts/smoke-herdr.ts`).

mod common;
#[path = "common/platform.rs"]
mod platform;

use common::temp_dir;
use platform::{fake_herdr, is_alive, wait_for_sync};
use serde_json::json;
use std::path::Path;
use std::process::{Command, Output};

const SMOKE: &str = env!("CARGO_BIN_EXE_fleet-smoke-herdr");

fn smoke(args: &[&str], fake_dir: Option<&Path>) -> Output {
    let mut command = Command::new(SMOKE);
    command.args(args);
    if let Some(dir) = fake_dir {
        command.env("FAKE_HERDR_DIR", dir);
    }
    command.output().expect("run smoke")
}

// it: refuses to run without a named session
#[test]
fn refuses_to_run_without_a_named_session() {
    for args in [vec![], vec!["--session", "default"]] {
        let output = smoke(&args, None);
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("session"), "{stderr}");
    }
}

// it: passes every scenario against the fake herdr and leaves nothing behind
#[test]
fn passes_every_scenario_against_the_fake_herdr_and_leaves_nothing_behind() {
    let fake = fake_herdr();
    let cwd = temp_dir();
    let output = smoke(
        &[
            "--session",
            "fleet-smoke",
            "--herdr",
            &common::text(&fake.binary),
            "--cwd",
            &common::text(cwd.path()),
        ],
        Some(&fake.dir),
    );
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let lines: Vec<&str> = stdout.trim().split('\n').collect();
    assert_eq!(
        lines,
        [
            "PASS start",
            "PASS agent descends from the registered shell",
            "PASS pane shell environment",
            "PASS prompt",
            "PASS read",
            "PASS pause and resume while working",
            "PASS sidebar tokens and focus",
            "PASS end",
        ],
        "{stdout}"
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(fake.focused().len(), 1);
    let thread_token = regex::Regex::new(r"^smoke-\d+$").expect("pattern");
    assert!(
        fake.metadata().iter().any(|entry| {
            entry["source"] == json!("fleet")
                && entry["tokens"]["fleet_thread"]
                    .as_str()
                    .is_some_and(|token| thread_token.is_match(token))
                && entry["tokens"]
                    .as_object()
                    .is_some_and(|map| map.len() == 1)
        }),
        "{:?}",
        fake.metadata()
    );
    assert!(
        fake.calls()
            .iter()
            .all(|call| call[0] == "--session" && call[1] == "fleet-smoke")
    );
    wait_for_sync(|| fake.pids().into_iter().all(|pid| !is_alive(pid)), 10_000);
}

// it: reports a failure, cleans up and exits 1
#[test]
fn reports_a_failure_cleans_up_and_exits_1() {
    let fake = fake_herdr();
    fake.set("start-mode.json", &json!({"mode": "blocked"}));
    let cwd = temp_dir();
    let output = smoke(
        &[
            "--session",
            "fleet-smoke",
            "--herdr",
            &common::text(&fake.binary),
            "--cwd",
            &common::text(cwd.path()),
        ],
        Some(&fake.dir),
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let has_line = |prefix: &str| stdout.lines().any(|line| line.starts_with(prefix));
    assert!(has_line("FAIL start: the agent shows a dialog"), "{stdout}");
    assert!(has_line("FAIL end: skipped"), "{stdout}");
    assert!(!stdout.contains("LEFTOVER"), "{stdout}");
    let calls: Vec<String> = fake
        .calls()
        .iter()
        .map(|call| call[2..].join(" "))
        .collect();
    assert!(
        calls.contains(&"workspace close w1".to_string()),
        "{calls:?}"
    );
    wait_for_sync(|| fake.pids().into_iter().all(|pid| !is_alive(pid)), 10_000);
}
