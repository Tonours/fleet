//! Port of `test/ci.test.ts`, against the cargo workflow.

use serde_yaml_ng::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn workflow() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml");
    serde_yaml_ng::from_str(&fs::read_to_string(path).expect("ci.yml")).expect("parse ci.yml")
}

fn steps(workflow: &Value, job: &str) -> Vec<Value> {
    workflow["jobs"][job]["steps"]
        .as_sequence()
        .expect("steps")
        .clone()
}

// it: runs on push and pull request
#[test]
fn runs_on_push_and_pull_request() {
    let triggers: Vec<String> = workflow()["on"]
        .as_mapping()
        .expect("on")
        .keys()
        .map(|key| key.as_str().expect("key").to_string())
        .collect();
    assert_eq!(triggers, ["push", "pull_request"]);
}

#[test]
fn checks_the_format_on_a_hosted_runner() {
    let workflow = workflow();
    assert_eq!(
        workflow["jobs"]["format"]["runs-on"].as_str(),
        Some("ubuntu-latest")
    );
    let steps = steps(&workflow, "format");
    assert!(steps.iter().any(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("dtolnay/rust-toolchain@"))
    }));
    let commands: Vec<&str> = steps
        .iter()
        .filter_map(|step| step["run"].as_str())
        .filter(|command| command.starts_with("cargo "))
        .collect();
    assert_eq!(commands, ["cargo fmt --check"]);
}

#[test]
fn publishes_no_dist_branch() {
    let workflow = workflow();
    assert_eq!(workflow["permissions"]["contents"].as_str(), Some("read"));
    for job in workflow["jobs"].as_mapping().expect("jobs").values() {
        assert!(job["permissions"].is_null());
        for step in job["steps"].as_sequence().expect("steps") {
            if let Some(action) = step["uses"].as_str() {
                let (_, revision) = action.rsplit_once('@').expect("action revision");
                assert_eq!(revision.len(), 40, "pin {action} to a commit");
                assert!(revision.bytes().all(|byte| byte.is_ascii_hexdigit()));
            }
            let command = step["run"].as_str().unwrap_or_default();
            assert!(!command.contains("git push"));
            assert!(!command.contains("refs/heads/dist"));
            if step["uses"]
                .as_str()
                .is_some_and(|action| action.starts_with("actions/checkout@"))
            {
                assert_eq!(step["with"]["persist-credentials"].as_bool(), Some(false));
            }
        }
    }
}

// These fixtures evaluate workflow expressions with canonical GitHub names.
// Actions compares strings case-insensitively, while JavaScript does not.
fn evaluate(expression: &str, github: &serde_json::Value) -> serde_json::Value {
    let expression = expression
        .trim()
        .strip_prefix("${{")
        .and_then(|text| text.strip_suffix("}}"))
        .expect("workflow expression");
    let script = r#"
const vm = require('node:vm');
const github = JSON.parse(process.argv[2]);
const result = vm.runInNewContext(process.argv[1], {github, fromJSON: JSON.parse});
process.stdout.write(JSON.stringify(result));
"#;
    let output = Command::new("node")
        .args(["-e", script, expression, &github.to_string()])
        .output()
        .expect("Node is required by the Fleet test fixtures");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("expression result")
}

#[test]
fn runs_every_job_on_a_hosted_runner_for_every_event() {
    let workflow = workflow();
    let runners: Vec<(&str, &str)> = workflow["jobs"]
        .as_mapping()
        .expect("jobs")
        .iter()
        .map(|(name, job)| {
            let name = name.as_str().expect("job name");
            assert!(job["if"].is_null(), "{name} runs for every event");
            (name, job["runs-on"].as_str().expect("runs-on"))
        })
        .collect();
    assert_eq!(
        runners,
        [
            ("node", "ubuntu-latest"),
            ("format", "ubuntu-latest"),
            ("linux-library", "ubuntu-latest"),
            ("macos", "macos-15"),
            ("gitleaks", "ubuntu-latest"),
        ]
    );
}

#[test]
fn compiles_on_linux_and_publishes_no_artifacts() {
    let workflow = workflow();
    let jobs = workflow["jobs"].as_mapping().expect("jobs");
    assert_eq!(
        jobs.len(),
        5,
        "keep Node tests, Rust formatting, the Linux library check, the macOS suite and gitleaks"
    );
    assert_eq!(
        workflow["jobs"]["node"]["runs-on"].as_str(),
        Some("ubuntu-latest")
    );
    let node = steps(&workflow, "node");
    assert!(
        node.iter().any(|step| step["run"].as_str()
            == Some("node --test scripts/*.test.mjs scripts/daily-improvement/*.test.mjs")),
        "keep the Node regression suite in CI"
    );
    let linux = steps(&workflow, "linux-library");
    let (_, setup) = linux.split_last().expect("Linux library job steps");
    assert!(
        setup.iter().any(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|action| action.starts_with("actions/setup-node@"))
                && step["with"]["node-version"].as_u64() == Some(24)
        }),
        "install Node 24 before Linux policy tests"
    );
    let mut linux_commands = Vec::new();
    for step in &linux {
        linux_commands.extend(
            step["run"]
                .as_str()
                .unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|command| command.starts_with("cargo ")),
        );
    }
    assert_eq!(
        linux_commands,
        [
            "cargo check --locked -p fleet --lib",
            "cargo test --locked --test architecture --test ci"
        ]
    );
    let format = steps(&workflow, "format");
    let macos = steps(&workflow, "macos");
    let gitleaks = steps(&workflow, "gitleaks");
    let every_step = node.iter().chain(&format).chain(&linux).chain(&macos);
    for step in every_step.chain(&gitleaks) {
        assert!(
            !step["uses"]
                .as_str()
                .unwrap_or_default()
                .starts_with("actions/upload-artifact@"),
            "remove artifact uploads from CI and publish binaries in the release workflow"
        );
    }
    for step in node.iter().chain(&format) {
        for command in step["run"].as_str().unwrap_or_default().lines() {
            let command = command.trim();
            assert!(
                !command.starts_with("cargo ") || command == "cargo fmt --check",
                "keep Rust compilation in the linux-library job: {command}"
            );
        }
    }
    assert_eq!(workflow["on"]["push"]["branches"][0].as_str(), Some("main"));
}

#[test]
fn scans_the_full_history_with_a_pinned_gitleaks() {
    let workflow = workflow();
    let steps = steps(&workflow, "gitleaks");
    assert_eq!(steps[0]["with"]["fetch-depth"].as_u64(), Some(0));
    let scan = &steps[1];
    let env = &scan["env"];
    assert_eq!(env["GITLEAKS_VERSION"].as_str(), Some("8.30.1"));
    assert_eq!(env["GITLEAKS_SHA256"].as_str().map(str::len), Some(64));
    let run = scan["run"].as_str().expect("scan script");
    assert!(run.contains("sha256sum -c -"), "verify the download");
    assert!(
        run.contains("git --no-banner -v --redact -c .gitleaks.toml --log-opts=--all ."),
        "scan the fetched history, name each finding and never print a secret"
    );
}

#[test]
fn runs_clippy_and_the_full_suite_on_macos() {
    let workflow = workflow();
    assert!(workflow["jobs"]["macos"]["continue-on-error"].is_null());
    let macos = steps(&workflow, "macos");
    assert_eq!(workflow["defaults"]["run"]["shell"].as_str(), Some("bash"));
    for step in &macos {
        for key in ["if", "continue-on-error", "shell"] {
            assert!(step[key].is_null(), "{key} on {step:?}");
        }
    }
    let position = |prefix: &str| {
        macos
            .iter()
            .position(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|action| action.starts_with(prefix))
            })
            .unwrap_or_else(|| panic!("{prefix} step in the macOS job"))
    };
    let node = position("actions/setup-node@");
    assert_eq!(macos[node]["with"]["node-version"].as_u64(), Some(24));
    let rust = position("dtolnay/rust-toolchain@");
    assert_eq!(macos[rust]["with"]["components"].as_str(), Some("clippy"));
    let cargo = macos
        .iter()
        .position(|step| {
            step["run"]
                .as_str()
                .is_some_and(|command| command.contains("cargo "))
        })
        .expect("cargo step in the macOS job");
    assert!(
        node < cargo && rust < cargo,
        "set up Node and Rust before cargo"
    );
    let commands: Vec<&str> = macos
        .iter()
        .flat_map(|step| step["run"].as_str().unwrap_or_default().lines())
        .map(str::trim)
        .filter(|command| command.starts_with("cargo "))
        .collect();
    assert_eq!(
        commands,
        [
            "cargo clippy --locked --all-targets -- -D warnings",
            "cargo test --locked --no-fail-fast"
        ]
    );
}

#[test]
fn cancels_superseded_prs_without_dropping_other_main_commits() {
    use serde_json::json;
    let workflow = workflow();
    let group = workflow["concurrency"]["group"].as_str().expect("group");
    let group = &group[group.find("${{").expect("group expression")..];
    let cancel = workflow["concurrency"]["cancel-in-progress"]
        .as_str()
        .expect("cancellation expression");
    let first = json!({"event_name": "push", "sha": "first", "event": {}});
    let second = json!({"event_name": "push", "sha": "second", "event": {}});
    assert_ne!(evaluate(group, &first), evaluate(group, &second));
    assert_eq!(evaluate(cancel, &first), json!(false));
    let first = json!({"event_name": "pull_request", "sha": "first", "event": {"pull_request": {"number": 42}}});
    let second = json!({"event_name": "pull_request", "sha": "second", "event": {"pull_request": {"number": 42}}});
    assert_eq!(evaluate(group, &first), evaluate(group, &second));
    assert_eq!(evaluate(cancel, &second), json!(true));
}
