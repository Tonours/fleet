//! Port of `test/ci.test.ts`, against the cargo workflow.

use serde_yaml_ng::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn workflow_file(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.github/workflows")
        .join(name);
    serde_yaml_ng::from_str(&fs::read_to_string(path).expect(name)).expect(name)
}

fn workflow() -> Value {
    workflow_file("ci.yml")
}

fn pairs(mapping: &Value) -> Vec<(&str, &str)> {
    mapping
        .as_mapping()
        .expect("mapping")
        .iter()
        .map(|(key, value)| {
            (
                key.as_str().expect("key"),
                value.as_str().expect("string value"),
            )
        })
        .collect()
}

fn steps(workflow: &Value, job: &str) -> Vec<Value> {
    workflow["jobs"][job]["steps"]
        .as_sequence()
        .expect("steps")
        .clone()
}

/// The action of a step without its revision, or an empty string.
fn action(step: &Value) -> &str {
    let uses = step["uses"].as_str().unwrap_or_default();
    uses.split('@').next().unwrap_or_default()
}

/// The commands of a step, without the comments.
fn commands(step: &Value) -> Vec<&str> {
    let run = step["run"].as_str().unwrap_or_default();
    run.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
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
                assert!(step["with"]["ref"].is_null(), "test the commit of the run");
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
            let condition = match name {
                "linux" | "macos" => Some("${{ always() }}"),
                // The Macs give the verdict whatever happened to macos-build.
                "macos-tests" => Some("${{ !cancelled() }}"),
                _ => None,
            };
            assert_eq!(job["if"].as_str(), condition, "{name} runs for every event");
            (name, job["runs-on"].as_str().expect("runs-on"))
        })
        .collect();
    assert_eq!(
        runners,
        [
            ("node", "ubuntu-latest"),
            ("format", "ubuntu-latest"),
            ("linux-lint", "ubuntu-latest"),
            ("linux-tests", "ubuntu-latest"),
            ("linux", "ubuntu-latest"),
            ("macos-lint", "ubuntu-latest"),
            ("macos-build", "ubuntu-24.04-arm"),
            ("macos-tests", "macos-15"),
            ("macos", "ubuntu-latest"),
            ("gitleaks", "ubuntu-latest"),
        ]
    );
}

#[test]
fn keeps_rust_out_of_the_quick_jobs_and_publishes_no_binaries() {
    let workflow = workflow();
    let jobs = workflow["jobs"].as_mapping().expect("jobs");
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
    let format = steps(&workflow, "format");
    let uploads: Vec<(&str, Value)> = jobs
        .keys()
        .map(|name| name.as_str().expect("job name"))
        .flat_map(|name| {
            steps(&workflow, name)
                .into_iter()
                .map(move |step| (name, step))
        })
        .filter(|(_, step)| action(step) == "actions/upload-artifact")
        .collect();
    let [("macos-build", suite)] = uploads.as_slice() else {
        panic!("publish binaries in the release workflow, not in CI: {uploads:?}");
    };
    assert_eq!(suite["with"]["name"].as_str(), Some("macos-suite"));
    assert_eq!(
        suite["with"]["path"].as_str(),
        Some("target/suite.tar.zst"),
        "hand only the test suite to the Macs of the run"
    );
    assert_eq!(suite["with"]["retention-days"].as_u64(), Some(1));
    for step in node.iter().chain(&format) {
        for command in step["run"].as_str().unwrap_or_default().lines() {
            let command = command.trim();
            assert!(
                !command.starts_with("cargo ") || command == "cargo fmt --check",
                "keep Rust compilation in the jobs of each system: {command}"
            );
        }
    }
    assert_eq!(workflow["on"]["push"]["branches"][0].as_str(), Some("main"));
}

#[test]
fn scans_the_checked_out_history_with_a_pinned_gitleaks() {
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
        run.contains("git --no-banner -v --redact -c .gitleaks.toml --log-opts=HEAD ."),
        "scan only the checked-out history, name each finding and never print a secret"
    );
}

/// The commands of a job that nothing can skip, soften or redirect.
fn plain_commands(workflow: &Value, job: &str) -> Vec<String> {
    for key in ["continue-on-error", "env", "if", "needs", "defaults"] {
        assert!(workflow["jobs"][job][key].is_null(), "{key} on {job}");
    }
    let steps = steps(workflow, job);
    for step in &steps {
        for key in [
            "if",
            "continue-on-error",
            "shell",
            "env",
            "working-directory",
        ] {
            assert!(step[key].is_null(), "{key} on {step:?}");
        }
    }
    let rust = steps
        .iter()
        .position(|step| action(step) == "dtolnay/rust-toolchain");
    let cargo = steps.iter().position(|step| {
        commands(step)
            .iter()
            .any(|command| command.starts_with("cargo "))
    });
    assert!(
        rust.expect("a toolchain") < cargo.expect("a cargo step"),
        "set up Rust before cargo in {job}"
    );
    steps
        .iter()
        .flat_map(commands)
        .map(str::to_string)
        .collect()
}

/// Node runs the fakes of the tests and `scripts/test-crates.mjs`.
fn sets_up_node_first(steps: &[Value]) {
    let node = steps
        .iter()
        .position(|step| action(step) == "actions/setup-node")
        .expect("Node");
    assert_eq!(steps[node]["with"]["node-version"].as_u64(), Some(24));
    let used = steps.iter().position(|step| {
        commands(step)
            .iter()
            .any(|command| command.contains("node ") || command.contains("nextest run"))
    });
    assert!(node < used.expect("a step that needs Node"));
}

/// The shards of a system's test job: `1..=n`, each on its own machine, which signs once its tests passed.
fn shards(workflow: &Value, tests: &str) -> Vec<u64> {
    let strategy = &workflow["jobs"][tests]["strategy"];
    assert_eq!(strategy["fail-fast"].as_bool(), Some(false));
    let matrix = strategy["matrix"].as_mapping().expect("matrix");
    assert_eq!(matrix.len(), 1, "no include or exclude can drop a shard");
    let shards: Vec<u64> = strategy["matrix"]["shard"]
        .as_sequence()
        .expect("shards")
        .iter()
        .map(|shard| shard.as_u64().expect("shard number"))
        .collect();
    assert!(shards.iter().copied().eq(1..=shards.len() as u64));
    let signed: Vec<(&str, &str)> = pairs(&workflow["jobs"][tests]["outputs"]);
    assert_eq!(signed.len(), shards.len());
    for (shard, (name, value)) in shards.iter().zip(signed) {
        assert_eq!(name, format!("shard-{shard}"));
        assert_eq!(
            value,
            format!("${{{{ steps.suite.outputs.shard-{shard} }}}}")
        );
    }
    shards
}

/// The crates that hold the suite, the same on every machine: a slice is cut from the list of all tests, so a machine
/// with other crates would leave some out.
const CRATES: &str = r#"targets="$(node scripts/test-crates.mjs 4)""#;

/// How a shard runs its slice, twice as many tests at a time as it has cores, then signs.
fn run_and_sign(suite: &str, shards: &[u64], test_threads: u8) -> [String; 2] {
    let slice = format!("slice:${{{{ matrix.shard }}}}/{}", shards.len());
    [
        format!("cargo nextest run {suite} --partition {slice} --test-threads {test_threads}"),
        "echo \"shard-${{ matrix.shard }}=passed\" >> \"$GITHUB_OUTPUT\"".to_string(),
    ]
}

#[test]
fn runs_clippy_and_the_full_suite_on_linux() {
    let workflow = workflow();
    assert!(workflow["env"].is_null());
    assert_eq!(workflow["defaults"]["run"]["shell"].as_str(), Some("bash"));
    assert_eq!(
        plain_commands(&workflow, "linux-lint"),
        [
            "cargo check --locked -p fleet --lib",
            "cargo clippy --locked --all-targets -- -D warnings"
        ]
    );
    let shards = shards(&workflow, "linux-tests");
    sets_up_node_first(&steps(&workflow, "linux-tests"));
    let [run, sign] = run_and_sign(
        "--config .github/cargo.toml --locked --no-fail-fast $targets",
        &shards,
        8,
    );
    assert_eq!(
        plain_commands(&workflow, "linux-tests"),
        [
            "sh scripts/install-nextest.sh",
            "ubuntu=/etc/apt/sources.list.d/ubuntu.sources",
            r#"if [[ ! -s "$ubuntu" ]]; then ubuntu=/etc/apt/sources.list; fi"#,
            r#"test -s "$ubuntu""#,
            r#"sources=(-o "Dir::Etc::sourcelist=$ubuntu" -o Dir::Etc::sourceparts=-)"#,
            r#"sudo apt-get "${sources[@]}" update"#,
            r#"sudo apt-get "${sources[@]}" install -y bubblewrap"#,
            "sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0",
            "sudo mount -t tmpfs -o size=6g,mode=1777,nr_inodes=0 tmpfs /tmp",
            CRATES,
            run.as_str(),
            "cargo test --config .github/cargo.toml --locked --no-fail-fast --doc",
            sign.as_str(),
        ]
    );
}

#[test]
fn lints_the_macos_code_on_linux() {
    assert_eq!(
        plain_commands(&workflow(), "macos-lint"),
        [
            r#"sh scripts/macos-from-linux.sh >> "$GITHUB_ENV""#,
            "cargo clippy --locked --all-targets --target aarch64-apple-darwin -- -D warnings"
        ]
    );
}

#[test]
fn runs_the_full_suite_on_macs_whether_or_not_linux_could_compile_it() {
    let workflow = workflow();
    let jobs = &workflow["jobs"];
    assert_eq!(
        jobs["macos-build"]["continue-on-error"].as_bool(),
        Some(true)
    );
    assert_eq!(
        jobs["macos-build"]["outputs"]["suite"].as_str(),
        Some("${{ steps.upload.outputs.artifact-id }}")
    );
    let build = steps(&workflow, "macos-build");
    let step = |id: &str| {
        build
            .iter()
            .find(|step| step["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("the step {id}"))
    };
    assert_eq!(
        commands(step("compile")),
        [
            CRATES,
            "cargo nextest archive --config .github/cargo.toml --locked --target aarch64-apple-darwin $targets --archive-file target/suite.tar.zst"
        ]
    );
    assert_eq!(
        step("upload")["if"].as_str(),
        Some("steps.compile.outcome == 'success'")
    );

    let shards = shards(&workflow, "macos-tests");
    for key in ["continue-on-error", "env", "defaults"] {
        assert!(jobs["macos-tests"][key].is_null(), "{key} on macos-tests");
    }
    assert_eq!(jobs["macos-tests"]["needs"].as_str(), Some("macos-build"));
    let steps = steps(&workflow, "macos-tests");
    sets_up_node_first(&steps);
    let given = Some("needs.macos-build.outputs.suite");
    let missing = Some("steps.linux-suite.outcome != 'success'");
    let brought = |found: &Value| match action(found) {
        "" => commands(found).join("\n"),
        action => action.to_string(),
    };
    let outline: Vec<(Option<&str>, String)> = steps
        .iter()
        .map(|step| (step["if"].as_str(), brought(step)))
        .collect();
    let [run, sign] = run_and_sign(
        "--archive-file target/suite.tar.zst --extract-to . --extract-overwrite --workspace-remap . --no-fail-fast",
        &shards,
        6,
    );
    let expected = [
        (None, "actions/checkout"),
        (None, "actions/setup-node"),
        (None, "sh scripts/install-nextest.sh"),
        (given, "actions/download-artifact"),
        (missing, "dtolnay/rust-toolchain"),
        (
            missing,
            &format!(
                "sudo mdutil -a -i off\n\
                 {CRATES}\n\
                 cargo nextest archive --config .github/cargo.toml --locked $targets --archive-file target/suite.tar.zst"
            ),
        ),
        (
            Some("steps.linux-suite.outcome != 'success' && matrix.shard == 1"),
            "sh scripts/apple-files.sh target/apple",
        ),
        (
            Some("steps.record.outcome == 'success' && needs.macos-build.outputs.apple-files"),
            "actions/cache/save",
        ),
        (None, &format!("{run}\n{sign}")),
    ]
    .map(|(condition, text)| (condition, text.to_string()));
    assert_eq!(outline, expected);
    for step in &steps {
        for key in ["shell", "env", "working-directory"] {
            assert!(step[key].is_null(), "{key} on {step:?}");
        }
        let soft = step["continue-on-error"].as_bool() == Some(true);
        let id = step["id"].as_str().unwrap_or_default();
        assert_eq!(soft, ["linux-suite", "record"].contains(&id), "{step:?}");
    }
}

#[test]
fn restores_compiled_dependencies_but_never_fleet_itself() {
    let workflow = workflow();
    let cached: Vec<(String, String)> = workflow["jobs"]
        .as_mapping()
        .expect("jobs")
        .keys()
        .map(|name| name.as_str().expect("job name"))
        .flat_map(|name| {
            steps(&workflow, name)
                .into_iter()
                .filter(|step| action(step).contains("cache"))
                .map(move |step| {
                    let path = step["with"]["path"].as_str().expect("path");
                    (name.to_string(), path.to_string())
                })
        })
        .collect();
    let paths = |job: &str, paths: &str| (job.to_string(), paths.to_string());
    assert_eq!(
        cached,
        [
            paths(
                "linux-tests",
                "target/debug/build/*\n!target/debug/build/fleet\n"
            ),
            paths("macos-build", "target/apple"),
            paths(
                "macos-build",
                "target/debug/build/*\ntarget/aarch64-apple-darwin/debug/build/*\n\
                 !target/debug/build/fleet\n!target/aarch64-apple-darwin/debug/build/fleet\n"
            ),
            paths("macos-tests", "target/apple"),
        ]
    );
}

/// Whether the command of a verdict passes once GitHub gave each expression this value.
fn passes(command: &str, values: &[(&str, &str)]) -> bool {
    let mut filled = command.to_string();
    for (name, value) in values {
        filled = filled.replace(&format!("${{{{ {name} }}}}"), value);
    }
    assert!(!filled.contains("${{"), "{filled}");
    Command::new("bash")
        .args(["-e", "-c", &filled])
        .status()
        .expect("run the verdict")
        .success()
}

#[test]
fn gives_one_verdict_per_system_from_its_lint_and_every_shard() {
    let workflow = workflow();
    for system in ["linux", "macos"] {
        let verdict = &workflow["jobs"][system];
        assert!(verdict["continue-on-error"].is_null());
        assert_eq!(
            verdict["needs"],
            serde_yaml_ng::to_value([format!("{system}-lint"), format!("{system}-tests")])
                .expect("needs")
        );
        let steps = steps(&workflow, system);
        assert_eq!(steps.len(), 1);
        for key in ["if", "continue-on-error", "shell"] {
            assert!(steps[0][key].is_null(), "{key} on the verdict");
        }
        let command = steps[0]["run"].as_str().expect("verdict command");
        let passes = |lint: &str, tests: &str, signed: &str| {
            let signatures = format!("join(needs.{system}-tests.outputs.*, ' ')");
            let values = [
                (&*format!("needs.{system}-lint.result"), lint),
                (&*format!("needs.{system}-tests.result"), tests),
                (&*signatures, signed),
            ];
            passes(command, &values)
        };
        let shards = shards(&workflow, &format!("{system}-tests"));
        let all = vec!["passed"; shards.len()].join(" ");
        assert!(passes("success", "success", &all));
        // GitHub gives an empty string for a machine that signed nothing.
        for missing in 0..shards.len() {
            let mut signed = vec!["passed"; shards.len()];
            signed[missing] = "";
            let signed = signed.join(" ");
            assert!(!passes("success", "success", &signed), "signed {signed:?}");
        }
        assert!(!passes("success", "success", ""));
        assert!(!passes(
            "success",
            "success",
            &all.replacen("passed ", "", 1)
        ));
        for result in ["failure", "cancelled", "skipped"] {
            assert!(!passes(result, "success", &all), "lint {result}");
            assert!(!passes("success", result, &all), "tests {result}");
        }
    }
}

#[test]
fn gives_one_desktop_verdict_from_both_jobs_on_both_systems() {
    let desktop = workflow_file("desktop.yml");
    // With a filter, the check of a pull request that it leaves out waits for ever.
    assert_eq!(desktop["on"].get("pull_request"), Some(&Value::Null));
    let main = serde_yaml_ng::from_str::<Value>("branches: [main]").expect("trigger");
    assert_eq!(desktop["on"]["push"], main);

    let verdict = &desktop["jobs"]["desktop"];
    assert_eq!(verdict["if"].as_str(), Some("${{ always() }}"));
    assert!(verdict["continue-on-error"].is_null());
    let jobs = ["interface", "native"];
    assert_eq!(
        verdict["needs"],
        serde_yaml_ng::to_value(["interface", "native", "android"]).expect("needs")
    );
    let step = steps(&desktop, "desktop");
    assert_eq!(step.len(), 1);
    for key in ["if", "continue-on-error", "shell"] {
        assert!(step[0][key].is_null(), "{key} on the verdict");
    }
    let command = step[0]["run"].as_str().expect("verdict command");
    let results = ["success", "failure", "cancelled", "skipped"];
    // GitHub gives an empty string for a system that signed nothing.
    let signed = ["passed passed", "passed ", " passed", " "];
    let mut green = Vec::new();
    for case in 0..1024 {
        let at = |place: usize| case / 4_usize.pow(u32::try_from(place).expect("place")) % 4;
        let values = [
            ("needs.interface.result", results[at(0)]),
            ("needs.native.result", results[at(1)]),
            ("join(needs.interface.outputs.*, ' ')", signed[at(2)]),
            ("join(needs.native.outputs.*, ' ')", signed[at(3)]),
            ("needs.android.result", results[at(4)]),
        ];
        if passes(command, &values) {
            green.push(values);
        }
    }
    let all = [
        ("needs.interface.result", "success"),
        ("needs.native.result", "success"),
        ("join(needs.interface.outputs.*, ' ')", "passed passed"),
        ("join(needs.native.outputs.*, ' ')", "passed passed"),
        ("needs.android.result", "success"),
    ];
    assert_eq!(green, [all]);

    for name in jobs {
        let job = &desktop["jobs"][name];
        for key in ["if", "continue-on-error"] {
            assert!(job[key].is_null(), "{key} on {name}");
        }
        assert_eq!(job["strategy"]["fail-fast"].as_bool(), Some(false));
        let steps = steps(&desktop, name);
        // Both come last: a half of the tests that runs in the background has ended by then.
        let [before @ .., kept, signature] = steps.as_slice() else {
            panic!("{name} has no step");
        };
        let half = before.iter().find(|step| {
            let run = step["run"].as_str().unwrap_or_default();
            run.contains("npm run test:built")
        });
        let half = half.expect("a half of the tests");
        if half["background"].as_bool() == Some(true) {
            assert!(before.iter().any(|step| step["wait"] == half["id"]));
        }
        assert_eq!(kept["if"].as_str(), Some("failure()"));
        assert_eq!(action(kept), "actions/upload-artifact");
        assert_eq!(
            kept["with"]["path"].as_str(),
            Some("app/desktop/test-results")
        );
        for key in ["if", "continue-on-error", "shell"] {
            assert!(signature[key].is_null(), "{key} on the signature");
        }
        let id = signature["id"].as_str().expect("id");
        for (system, output) in pairs(&job["outputs"]) {
            assert_eq!(output, format!("${{{{ steps.{id}.outputs.{system} }}}}"));
            let written = Command::new("bash")
                .args(["-e", "-c", signature["run"].as_str().expect("signature")])
                .envs([("RUNNER_OS", system), ("GITHUB_OUTPUT", "/dev/stdout")])
                .output()
                .expect("sign");
            assert_eq!(
                String::from_utf8_lossy(&written.stdout),
                format!("{system}=passed\n")
            );
        }
        let systems: Vec<&str> = pairs(&job["outputs"])
            .iter()
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(systems, ["Linux", "macOS"]);
    }
}

#[test]
fn releases_only_a_commit_whose_main_ci_run_passed() {
    let release = workflow_file("release.yml");
    let triggers: Vec<&str> = release["on"]
        .as_mapping()
        .expect("on")
        .keys()
        .map(|key| key.as_str().expect("trigger"))
        .collect();
    assert_eq!(triggers, ["push"]);
    assert_eq!(
        release["on"]["push"],
        serde_yaml_ng::from_str::<serde_yaml_ng::Value>("tags: ['v[0-9]+.[0-9]+.[0-9]+']")
            .expect("tags")
    );
    assert_eq!(pairs(&release["permissions"]), [("contents", "read")]);
    assert!(release["env"].is_null());
    assert_eq!(release["defaults"]["run"]["shell"].as_str(), Some("bash"));
    let jobs: Vec<&str> = release["jobs"]
        .as_mapping()
        .expect("jobs")
        .keys()
        .map(|name| name.as_str().expect("job name"))
        .collect();
    let builds = ["macos", "linux", "desktop-linux", "desktop-macos"];
    assert_eq!(jobs, [&builds[..], &["publish"]].concat());
    let publish = &release["jobs"]["publish"];
    assert_eq!(
        publish["needs"],
        serde_yaml_ng::to_value(builds).expect("needs"),
        "a release gets every file or none"
    );
    assert_eq!(publish["runs-on"].as_str(), Some("ubuntu-latest"));
    assert_eq!(
        pairs(&publish["permissions"]),
        [
            ("contents", "write"),
            ("actions", "read"),
            ("checks", "read"),
            ("id-token", "write"),
            ("attestations", "write")
        ]
    );
    let publish_steps = steps(&release, "publish");
    for name in jobs {
        for key in ["if", "continue-on-error", "env"] {
            assert!(release["jobs"][name][key].is_null(), "{key} on {name}");
        }
    }
    let all = builds.iter().flat_map(|name| steps(&release, name));
    for step in all.chain(publish_steps.clone()) {
        for key in ["if", "continue-on-error", "shell", "working-directory"] {
            assert!(step[key].is_null(), "{key} on {step:?}");
        }
        if let Some(action) = step["uses"].as_str() {
            let (_, sha) = action.split_once('@').expect("pinned action");
            assert!(
                sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
                "{action}"
            );
            assert!(!action.contains("cache"), "a release compiles everything");
        }
    }
    for (name, artifact, path) in [
        (
            "macos",
            "fleet-macos-arm64",
            "${{ runner.temp }}/fleet-macos-arm64.tar.gz",
        ),
        (
            "linux",
            "fleet-linux-x86_64",
            "${{ runner.temp }}/fleet-linux-x86_64.tar.gz",
        ),
        (
            "desktop-linux",
            "fleet-desktop-linux",
            "${{ runner.temp }}/desktop",
        ),
        (
            "desktop-macos",
            "fleet-desktop-macos",
            "${{ runner.temp }}/desktop",
        ),
    ] {
        assert!(
            release["jobs"][name]["permissions"].is_null(),
            "{name} builds with read-only contents"
        );
        let build_steps = steps(&release, name);
        let checkout = &build_steps[0];
        assert!(
            checkout["uses"]
                .as_str()
                .is_some_and(|action| action.starts_with("actions/checkout@"))
        );
        assert_eq!(checkout["with"]["ref"].as_str(), Some("${{ github.sha }}"));
        assert_eq!(
            checkout["with"]["persist-credentials"].as_bool(),
            Some(false)
        );
        assert!(
            build_steps.iter().all(|step| step["env"].is_null()
                && !step["run"].as_str().unwrap_or_default().contains("gh ")),
            "{name} runs the tagged commit's code, so it never touches the release"
        );
        let stored = build_steps.last().expect("artifact upload");
        assert!(
            stored["uses"]
                .as_str()
                .is_some_and(|action| action.starts_with("actions/upload-artifact@"))
        );
        assert_eq!(stored["with"]["name"].as_str(), Some(artifact));
        assert_eq!(stored["with"]["path"].as_str(), Some(path));
        assert_eq!(stored["with"]["if-no-files-found"].as_str(), Some("error"));
        assert_eq!(stored["id"].as_str(), Some("files"));
        assert_eq!(
            pairs(&release["jobs"][name]["outputs"]),
            [("files", "${{ steps.files.outputs.artifact-id }}")]
        );
    }

    let linux = steps(&release, "linux");
    let [.., packaged, checked, _] = linux.as_slice() else {
        panic!("the archive is packaged, checked, then uploaded");
    };
    let archive = "\"$RUNNER_TEMP/fleet-linux-x86_64.tar.gz\"";
    let packaged = packaged["run"].as_str().expect("package script");
    assert!(
        packaged
            .trim_end()
            .ends_with(&format!("tar -czf {archive} -C \"$stage\" COMMIT bin"))
    );
    let checked = checked["run"].as_str().expect("check script");
    for line in [
        format!("tar --same-permissions -xzf {archive} -C \"$unpacked\"").as_str(),
        r#"test "$(cat "$unpacked/COMMIT")" = "$GITHUB_SHA""#,
        "expected=\"d 755 bin\nf 644 COMMIT\nf 755 bin/fleet\nf 755 bin/fleet-context-size\nf 755 bin/fleet-daemon\nf 755 bin/fleet-service\nf 755 bin/fleet-smoke-herdr\"\n",
        r#"if [ "$packed" != "$expected" ]; then"#,
        "for name in fleet fleet-daemon fleet-service fleet-context-size fleet-smoke-herdr; do\n  cmp \"target/release/$name\" \"$unpacked/bin/$name\"\ndone\n",
        r#""$unpacked/bin/fleet" </dev/null"#,
    ] {
        assert!(checked.contains(line), "{line}");
    }

    let kinds: Vec<&str> = publish_steps
        .iter()
        .map(|step| {
            step["uses"]
                .as_str()
                .map(|action| action.split('@').next().expect("action"))
                .or(step["name"].as_str())
                .expect("step kind")
        })
        .collect();
    let gate = "Check the tag and both of its runs on main";
    assert_eq!(
        kinds,
        [
            "actions/download-artifact",
            "actions/download-artifact",
            "actions/download-artifact",
            "actions/download-artifact",
            "Gather the files of the release",
            gate,
            "actions/attest",
            "Verify the provenance of each file",
            gate,
            "Publish the release with its files"
        ],
        "publish runs no code from the tagged commit"
    );
    assert_eq!(publish_steps[5], publish_steps[8], "the same gate twice");
    let from = ["macos", "linux", "desktop-macos", "desktop-linux"];
    for (step, job) in publish_steps.iter().zip(from) {
        let files = format!("${{{{ needs.{job}.outputs.files }}}}");
        let path = format!("${{{{ runner.temp }}}}/{job}");
        assert_eq!(
            pairs(&step["with"]),
            [("artifact-ids", files.as_str()), ("path", path.as_str())]
        );
    }
    assert_eq!(publish_steps[6]["id"].as_str(), Some("provenance"));
    assert_eq!(
        pairs(&publish_steps[6]["with"]),
        [("subject-path", "${{ runner.temp }}/release/*")]
    );
    let token = ("GH_TOKEN", "${{ github.token }}");
    let bundle = ("BUNDLE", "${{ steps.provenance.outputs.bundle-path }}");
    assert_eq!(pairs(&publish_steps[5]["env"]), [token]);
    assert_eq!(pairs(&publish_steps[7]["env"]), [token, bundle]);
    assert_eq!(pairs(&publish_steps[9]["env"]), [token]);
}

/// Answers as GitHub would from the files of a folder, and plays `after-<key>` once a call is served.
const GH: &str = r#"
after() { if [ -f "$STATE/after-$1" ]; then (cd "$STATE" && . "./after-$1"); fi; }
sleep() { after sleep; }
sha256sum() { shasum -a 256 "$@"; }
gh() {
  case "$*" in
    "run list --repo Tonours/fleet --workflow $6 --branch main --event push --commit c0ffee --limit 1 --json databaseId --jq "*)
      jq -r "${18}" "$STATE/$6" ;;
    "run watch --repo Tonours/fleet $5 --interval 30") after "watch-$5" ;;
    "run view --repo Tonours/fleet $5 --json attempt --jq .attempt") jq -r .attempt "$STATE/$5" ;;
    "run view --repo Tonours/fleet $5 --attempt $7 --json conclusion,jobs --jq "*)
      jq -r "${11}" "$STATE/$5.$7"
      after "view-$5" ;;
    "api repos/Tonours/fleet/commits/refs/tags/v1.2.3 --jq .sha") cat "$STATE/tag" ;;
    "attestation verify $3 --bundle signed.json --repo Tonours/fleet --signer-workflow Tonours/fleet/.github/workflows/release.yml --source-ref refs/tags/v1.2.3 --source-digest c0ffee")
      echo "${3##*/}" >> "$STATE/verified"
      if [ -f "$STATE/unsigned" ]; then echo "no attestation" >&2; return 1; fi ;;
    "release create --repo Tonours/fleet --verify-tag --generate-notes -- v1.2.3 "*)
      shift 8
      (cd "$STATE" && printf '%s\n' "${@##*/}" > published) ;;
    *) echo "unexpected: gh $*" >&2; return 1 ;;
  esac
}
"#;

fn attempt(conclusion: &str, jobs: &[(&str, &str)]) -> String {
    let jobs: Vec<_> = jobs
        .iter()
        .map(|(name, conclusion)| serde_json::json!({"name": name, "conclusion": conclusion}))
        .collect();
    serde_json::json!({"conclusion": conclusion, "jobs": jobs}).to_string()
}

/// The folder of `GH`: a green run of both workflows, then what the test changes.
fn github(changes: &[(&str, &str)]) -> tempfile::TempDir {
    let ci = ["node", "macos", "linux"].map(|name| (name, "success"));
    let desktop = ["native (macos-15)", "desktop"].map(|name| (name, "success"));
    let state = tempfile::tempdir().expect("tempdir");
    let green = [
        ("ci.yml", r#"[{"databaseId": 11}]"#),
        ("11", r#"{"attempt": 1}"#),
        ("11.1", &attempt("success", &ci)),
        ("desktop.yml", r#"[{"databaseId": 21}]"#),
        ("21", r#"{"attempt": 1}"#),
        ("21.1", &attempt("success", &desktop)),
        ("tag", "c0ffee"),
    ];
    for (name, text) in green.iter().chain(changes) {
        fs::write(state.path().join(name), text).expect(name);
    }
    state
}

/// Runs a script as GitHub does. Gives its refusal, empty when it passes.
fn refusal(script: &str, state: &Path) -> String {
    let output = Command::new("bash")
        .args(["-eo", "pipefail", "-c", &format!("{GH}{script}")])
        .env("LC_ALL", "C")
        .env("STATE", state)
        .env("RUNNER_TEMP", state)
        .env("BUNDLE", "signed.json")
        .env("GITHUB_REPOSITORY", "Tonours/fleet")
        .env("GITHUB_SHA", "c0ffee")
        .env("GITHUB_REF", "refs/tags/v1.2.3")
        .env("GITHUB_REF_NAME", "v1.2.3")
        .output()
        .expect("run the script");
    let said = String::from_utf8(output.stderr).expect("message");
    assert_eq!(output.status.success(), said.is_empty(), "{said}");
    said
}

#[test]
fn releases_only_after_the_newest_runs_of_both_workflows_passed() {
    let publish = steps(&workflow_file("release.yml"), "publish");
    let gate = publish[5]["run"].as_str().expect("gate script");
    let refusal = |changes: &[(&str, &str)]| refusal(gate, github(changes).path());

    assert_eq!(refusal(&[]), "");
    let late = r#"echo x >> tries; if [ "$(wc -l < tries)" -eq 9 ]; then echo '[{"databaseId": 21}]' > desktop.yml; fi"#;
    assert_eq!(refusal(&[("desktop.yml", "[]"), ("after-sleep", late)]), "");
    let again = r#"{"attempt": 2}"#;
    let both = attempt("success", &[("linux", "success"), ("macos", "success")]);
    assert_eq!(refusal(&[("11", again), ("11.2", &both)]), "");

    for (workflow, run, names) in [
        ("ci.yml", "11", &["linux", "macos"][..]),
        ("desktop.yml", "21", &["desktop"]),
    ] {
        let refused = |what: &str, changes: &[(&str, &str)]| {
            let said = refusal(changes);
            assert!(said.contains(workflow), "{workflow}, {what}: {said:?}");
        };
        refused("no run", &[(workflow, "[]")]);
        let read = |what: &str, conclusion: &str, jobs: &[(&str, &str)]| {
            refused(what, &[(&format!("{run}.1"), &attempt(conclusion, jobs))]);
        };
        let passed: Vec<_> = names.iter().map(|name| (*name, "success")).collect();
        for result in ["failure", "cancelled", "skipped", ""] {
            read("a run", result, &passed);
            for at in 0..names.len() {
                let mut jobs = passed.clone();
                jobs[at].1 = result;
                read("a verdict", "success", &jobs);
            }
        }
        for at in 0..names.len() {
            let mut jobs = passed.clone();
            jobs.push(jobs[at]);
            read("a verdict twice", "success", &jobs);
            jobs.retain(|job| *job != passed[at]);
            read("a verdict gone", "success", &jobs);
        }
        let failed = attempt("failure", &passed);
        refused(
            "a second attempt that failed",
            &[(run, again), (&format!("{run}.2"), &failed)],
        );
    }
    for read in ["11", "21"] {
        for (moved, change) in [
            ("11 2, 21 1", r#"echo '{"attempt": 2}' > 11"#),
            ("99 1, 21 1", r#"echo '[{"databaseId": 99}]' > ci.yml"#),
            ("11 1, 21 2", r#"echo '{"attempt": 2}' > 21"#),
            ("11 1, 99 1", r#"echo '[{"databaseId": 99}]' > desktop.yml"#),
        ] {
            let said = refusal(&[
                ("99", r#"{"attempt": 1}"#),
                (&format!("after-view-{read}"), change),
            ]);
            let now = format!("were 11 1, 21 1 and are {moved} now");
            assert!(
                said.contains(&now),
                "{change} once {read} is read: {said:?}"
            );
        }
    }

    let twice = attempt("success", &[("linux", "success"); 2]);
    let said = refusal(&[("11.1", &twice)]);
    assert!(said.contains("linux=success linux=success instead of"));
    let said = refusal(&[
        ("after-watch-21", r#"echo '{"attempt": 2}' > 11"#),
        ("11.2", &attempt("", &[])),
    ]);
    assert!(said.contains("ci.yml run 11 attempt 2"), "{said:?}");
}

#[test]
fn publishes_the_file_of_each_job_and_their_digests_or_nothing() {
    let publish = steps(&workflow_file("release.yml"), "publish");
    let scripts: Vec<&str> = publish
        .iter()
        .filter_map(|step| step["run"].as_str())
        .collect();
    let built = [
        ("desktop-linux", "fleet-desktop-linux-amd64.deb"),
        ("desktop-linux", "fleet-desktop-linux-amd64.tar.gz"),
        ("desktop-macos", "fleet-desktop-macos-arm64.zip"),
        ("linux", "fleet-linux-x86_64.tar.gz"),
        ("macos", "fleet-macos-arm64.tar.gz"),
    ];
    let downloaded = || {
        let state = github(&[]);
        let intruder = ("linux", "fleet-macos-arm64.tar.gz");
        for (job, file) in built.into_iter().chain([intruder]) {
            let folder = state.path().join(job);
            fs::create_dir_all(&folder).expect(job);
            fs::write(folder.join(file), format!("from {job}")).expect(file);
        }
        state
    };
    let passes = |state: &Path, scripts: &[&str]| {
        scripts
            .iter()
            .all(|script| refusal(script, state).is_empty())
    };
    let read = |state: &Path, name: &str| fs::read_to_string(state.join(name)).unwrap_or_default();

    let state = downloaded();
    let state = state.path();
    assert!(passes(state, &scripts));
    let files = built.map(|(_, file)| format!("{file}\n")).concat();
    assert_eq!(read(state, "published"), format!("SHA256SUMS\n{files}"));
    assert_eq!(read(state, "verified"), read(state, "published"));
    let sums = read(state, "release/SHA256SUMS");
    let named: Vec<&str> = sums.lines().map(|line| &line[66..]).collect();
    assert_eq!(named, built.map(|(_, file)| file));
    for (job, file) in built {
        assert_eq!(
            read(state, &format!("release/{file}")),
            format!("from {job}")
        );
    }

    for (job, file) in built {
        let state = downloaded();
        let state = state.path();
        fs::create_dir(state.join(job).join("lower")).expect("lower");
        fs::rename(
            state.join(job).join(file),
            state.join(job).join("lower").join(file),
        )
        .expect(file);
        assert!(!passes(state, &scripts), "{file} is one folder lower");
        assert_eq!(read(state, "published"), "");
    }
    for (what, name, text) in [
        ("the tag moved", "tag", "bad"),
        ("a run started again", "21", r#"{"attempt": 2}"#),
        ("a file is not the one that was signed", "unsigned", ""),
    ] {
        let state = downloaded();
        let state = state.path();
        let (before, after) = scripts.split_at(2);
        assert!(passes(state, before));
        fs::write(state.join(name), text).expect(name);
        assert!(!passes(state, after), "{what} during the signature");
        assert_eq!(read(state, "published"), "", "{what}");
    }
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

#[test]
fn checks_the_harness_cli_contract_daily_without_a_secret() {
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/cli-contract.yml"),
    )
    .expect("cli-contract.yml");
    assert!(!text.contains("secrets."), "no secret reaches the job");
    let contract = workflow_file("cli-contract.yml");
    let triggers: Vec<&str> = contract["on"]
        .as_mapping()
        .expect("on")
        .keys()
        .map(|key| key.as_str().expect("key"))
        .collect();
    assert_eq!(triggers, ["schedule", "workflow_dispatch"]);
    assert_eq!(pairs(&contract["permissions"]), [("contents", "read")]);
    assert_eq!(
        contract["jobs"]["contract"]["runs-on"].as_str(),
        Some("ubuntu-latest")
    );
    for step in steps(&contract, "contract") {
        if let Some(uses) = step["uses"].as_str() {
            let (_, version) = uses.split_once('@').expect("pinned action");
            assert!(
                version.len() == 40 && version.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "{uses} is pinned to a commit SHA"
            );
        }
        if step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("actions/checkout@"))
        {
            assert_eq!(step["with"]["persist-credentials"].as_bool(), Some(false));
        }
    }
    assert!(text.contains("harness-cli-flags.txt"));
}

/// The groups of `scripts/test-crates.mjs` ignore the settings of a declared test, and would never
/// run one with `harness = false`. Cargo finds the files of `tests/` without any table.
#[test]
fn declares_no_test_whose_settings_a_group_would_ignore() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let manifest: toml::Table =
        toml::from_str(&fs::read_to_string(path).expect("manifest")).expect("TOML");
    assert_eq!(manifest.get("test"), None);
}
