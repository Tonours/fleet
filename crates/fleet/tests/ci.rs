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

const GATE: &str = "Check the tag and both of its runs on main";
const SIGN: &str = "Sign the APK with the key of the owner";

/// The script of the step that has this name. The gate comes twice in `publish`, and must be the same.
fn script<'a>(steps: &'a [Value], name: &str) -> &'a str {
    let mut named = steps
        .iter()
        .filter(|step| step["name"].as_str() == Some(name));
    let (step, other) = (named.next().expect(name), named.next());
    assert!(other.is_none_or(|other| other == step), "{name}");
    step["run"].as_str().expect(name)
}

/// The kind of each step, by its action or its name.
fn kinds(steps: &[Value]) -> Vec<&str> {
    let kind = |step| match action(step) {
        "" => step["name"].as_str().expect("step kind"),
        action => action,
    };
    steps.iter().map(kind).collect()
}

fn is_pinned(step: &Value) -> bool {
    step["uses"].as_str().is_none_or(|uses| {
        uses.split_once('@').is_some_and(|(_, revision)| {
            revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    })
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
    evaluate_in(expression, &serde_json::json!({ "github": github }))
}

/// The same with more than the event: `needs`, and `cancelled` for the state of the run.
fn evaluate_in(expression: &str, contexts: &serde_json::Value) -> serde_json::Value {
    let expression = expression
        .trim()
        .strip_prefix("${{")
        .and_then(|text| text.strip_suffix("}}"))
        .expect("workflow expression");
    let script = r#"
const vm = require('node:vm');
const {cancelled = false, ...contexts} = JSON.parse(process.argv[2]);
const expression = process.argv[1].replaceAll('needs.*.result', 'Object.values(needs).map(({result}) => result)');
const contains = (all, one) => all.includes(one);
const result = vm.runInNewContext(expression, {...contexts, contains, cancelled: () => cancelled, fromJSON: JSON.parse});
process.stdout.write(JSON.stringify(result));
"#;
    let output = Command::new("node")
        .args(["-e", script, expression, &contexts.to_string()])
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
                "macos-build" => Some("${{ needs.scope.outputs.daemon != 'false' }}"),
                // The Macs give the verdict whatever happened to macos-build.
                "macos-tests" => {
                    Some("${{ !cancelled() && needs.scope.outputs.daemon != 'false' }}")
                }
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
            ("scope", "ubuntu-latest"),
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
    assert_eq!(
        jobs["macos-tests"]["needs"],
        serde_yaml_ng::to_value(["scope", "macos-build"]).expect("needs")
    );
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
        let mut needs = vec![format!("{system}-lint"), format!("{system}-tests")];
        if system == "macos" {
            needs.insert(0, "scope".to_string());
        }
        assert_eq!(
            verdict["needs"],
            serde_yaml_ng::to_value(needs).expect("needs")
        );
        let steps = steps(&workflow, system);
        assert_eq!(steps.len(), 1);
        for key in ["if", "continue-on-error", "shell"] {
            assert!(steps[0][key].is_null(), "{key} on the verdict");
        }
        let command = steps[0]["run"].as_str().expect("verdict command");
        let given = |scope: [&str; 2], lint: &str, tests: &str, signed: &str| {
            let signatures = format!("join(needs.{system}-tests.outputs.*, ' ')");
            let values = [
                ("needs.scope.result", scope[0]),
                ("needs.scope.outputs.daemon", scope[1]),
                (&*format!("needs.{system}-lint.result"), lint),
                (&*format!("needs.{system}-tests.result"), tests),
                (&*signatures, signed),
            ];
            passes(command, &values)
        };
        let passes =
            |lint: &str, tests: &str, signed: &str| given(["success", "true"], lint, tests, signed);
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
        if system == "linux" {
            continue;
        }
        // A change that leaves the daemon alone has no shard.
        let spared = ["success", "false"];
        assert!(given(spared, "success", "skipped", ""));
        for result in ["failure", "cancelled", "skipped"] {
            assert!(!given(spared, result, "skipped", ""), "lint {result}");
            assert!(!given([result, "true"], "success", "success", &all));
            assert!(!given([result, "false"], "success", "skipped", ""));
            assert!(!given([result, ""], "success", "skipped", ""));
        }
        for result in ["failure", "cancelled"] {
            assert!(!given(spared, "success", result, ""), "tests {result}");
        }
        for daemon in ["true", ""] {
            assert!(!given(["success", daemon], "success", "skipped", ""));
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
        serde_yaml_ng::to_value(["scope", "interface", "native", "android"]).expect("needs")
    );
    let step = steps(&desktop, "desktop");
    assert_eq!(step.len(), 1);
    for key in ["if", "continue-on-error", "shell"] {
        assert!(step[0][key].is_null(), "{key} on the verdict");
    }
    let command = step[0]["run"].as_str().expect("verdict command");
    let given = |results: [&str; 4], [daemon, window]: [&str; 2], signed: [&str; 4]| {
        let android = if daemon == "true" || window == "true" {
            "true"
        } else {
            "false"
        };
        let values = [
            ("needs.scope.result", results[0]),
            ("needs.interface.result", results[1]),
            ("needs.native.result", results[2]),
            ("needs.android.result", results[3]),
            ("needs.scope.outputs.daemon", daemon),
            ("needs.scope.outputs.window", window),
            ("needs.scope.outputs.android", android),
            ("needs.interface.outputs.Linux", signed[0]),
            ("needs.interface.outputs.macOS", signed[1]),
            ("needs.native.outputs.Linux", signed[2]),
            ("needs.native.outputs.macOS", signed[3]),
        ];
        passes(command, &values)
    };
    for case in 0..256 {
        let result = |place: u32| {
            ["success", "failure", "cancelled", "skipped"][case / 4_usize.pow(place) % 4]
        };
        let results = [0, 1, 2, 3].map(result);
        let green = results == ["success"; 4];
        assert_eq!(
            given(results, ["true"; 2], ["passed"; 4]),
            green,
            "{results:?}"
        );
    }
    // GitHub gives an empty string for a system that signed nothing. The Macs do not sign for what a change leaves alone.
    for case in 0..144 {
        let answer = |place: u32| ["true", "", "false"][case / 16 / 3_usize.pow(place) % 3];
        let scope @ [daemon, window] = [0, 1].map(answer);
        let android = if daemon == "true" || window == "true" {
            "true"
        } else {
            "false"
        };
        let signed = [0, 1, 2, 3].map(|place| ["passed", ""][case >> place & 1]);
        let [linux, mac, native_linux, native_mac] = signed.map(|name| name == "passed");
        let interface = linux && (mac || window == "false");
        let native = native_linux && (native_mac || scope == ["false"; 2]);
        // When the scope leaves the APK alone, the android job is skipped, not successful.
        let android_result = if android == "false" {
            "skipped"
        } else {
            "success"
        };
        assert_eq!(
            given(
                ["success", "success", "success", android_result],
                scope,
                signed
            ),
            interface && native,
            "scope {scope:?}, signed {signed:?}"
        );
    }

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
        assert!(
            half["continue-on-error"].is_null(),
            "a failed half of {name}"
        );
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
fn a_pull_request_takes_a_mac_only_for_what_it_touches() {
    use serde_json::json;
    let [ci, desktop] = ["ci.yml", "desktop.yml"].map(workflow_file);
    for (workflow, outputs, step_ids) in [
        (&ci, &["daemon"][..], &["scope"][..]),
        (
            &desktop,
            &["daemon", "window", "android"][..],
            &["scope", "android"][..],
        ),
    ] {
        let job = &workflow["jobs"]["scope"];
        for key in ["if", "needs", "continue-on-error", "env", "defaults"] {
            assert!(job[key].is_null(), "{key} on the scope");
        }
        let given = pairs(&job["outputs"]);
        assert!(given.iter().map(|(name, _)| name).eq(outputs));
        for (name, value) in given {
            let step_id = if name == "android" {
                "android"
            } else {
                "scope"
            };
            assert_eq!(value, format!("${{{{ steps.{step_id}.outputs.{name} }}}}"));
        }
        let steps = steps(workflow, "scope");
        assert_eq!(steps.len(), 1 + step_ids.len(), "checkout + {step_ids:?}");
        let checkout = &steps[0];
        assert_eq!(action(checkout), "actions/checkout");
        assert_eq!(checkout["with"]["fetch-depth"].as_u64(), Some(2));
        for (i, id) in step_ids.iter().enumerate() {
            let step = &steps[i + 1];
            assert_eq!(step["id"].as_str(), Some(*id));
        }
        assert_eq!(
            commands(&steps[1]),
            [r#"sh scripts/mac-scope.sh >> "$GITHUB_OUTPUT""#]
        );
    }

    let native = steps(&desktop, "native");
    let half = native
        .iter()
        .find(|step| step["id"].as_str() == Some("other-half"))
        .expect("the other half of the interface tests");
    let systems = |job: &str| &desktop["jobs"][job]["strategy"]["matrix"]["os"];
    // A job reads the answer of another one only when it needs it.
    for (workflow, job) in [
        (&ci, "macos-build"),
        (&desktop, "interface"),
        (&desktop, "native"),
    ] {
        let needs = workflow["jobs"][job]["needs"].as_str();
        assert_eq!(needs, Some("scope"), "{job}");
    }
    // Without an answer, the Macs run it all.
    let answers = ["true", "", "false"];
    for (daemon, window) in answers
        .iter()
        .flat_map(|daemon| answers.map(|window| (*daemon, window)))
    {
        let evaluate = |expression: &Value, outputs: &serde_json::Value, system: &str| {
            let given = json!({
                "needs": { "scope": { "outputs": outputs } },
                "runner": { "os": system },
            });
            evaluate_in(expression.as_str().expect("expression"), &given)
        };
        let [for_daemon, for_window] = [daemon != "false", window != "false"];
        for job in ["macos-build", "macos-tests"] {
            let runs = evaluate(
                &ci["jobs"][job]["if"],
                &json!({ "daemon": daemon }),
                "Linux",
            );
            assert_eq!(runs, json!(for_daemon), "{job}, daemon {daemon:?}");
        }
        let scope = json!({ "daemon": daemon, "window": window });
        for (job, mac) in [
            ("interface", for_window),
            ("native", for_daemon || for_window),
        ] {
            let expected = if mac {
                json!(["ubuntu-24.04", "macos-15"])
            } else {
                json!(["ubuntu-24.04"])
            };
            assert_eq!(
                evaluate(systems(job), &scope, "Linux"),
                expected,
                "{job} {scope}"
            );
        }
        assert_eq!(evaluate(&half["if"], &scope, "Linux"), json!(true));
        assert_eq!(evaluate(&half["if"], &scope, "macOS"), json!(for_window));
    }
}

#[test]
fn releases_only_a_commit_whose_main_ci_run_passed() {
    use serde_json::json;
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
    let before = [
        "macos",
        "linux",
        "desktop-linux",
        "desktop-macos",
        "owner",
        "android",
        "android-signed",
    ];
    assert_eq!(jobs, [&before[..], &["publish"]].concat());
    let publish = &release["jobs"]["publish"];
    assert_eq!(
        publish["needs"],
        serde_yaml_ng::to_value(before).expect("needs"),
        "a release gets every file or none"
    );
    let publishes = |jobs: &[&str], result: &str, cancelled: bool| {
        let result = |name| {
            if jobs.contains(name) {
                result
            } else {
                "success"
            }
        };
        let needs: serde_json::Map<_, _> = before
            .iter()
            .map(|name| (name.to_string(), json!({ "result": result(name) })))
            .collect();
        let contexts = json!({ "needs": needs, "cancelled": cancelled });
        evaluate_in(publish["if"].as_str().expect("condition"), &contexts)
    };
    assert_eq!(publishes(&[], "", false), json!(true));
    assert_eq!(publishes(&[], "", true), json!(false));
    assert_eq!(
        publishes(&["android", "android-signed"], "skipped", false),
        json!(true),
        "the owner has no key yet"
    );
    for job in before {
        for result in ["failure", "cancelled"] {
            assert_eq!(publishes(&[job], result, false), json!(false), "{job}");
        }
    }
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
        for key in ["continue-on-error", "env"] {
            assert!(release["jobs"][name][key].is_null(), "{key} on {name}");
        }
        let optional = ["android", "publish"].contains(&name);
        assert_ne!(release["jobs"][name]["if"].is_null(), optional, "{name}");
    }
    let all = before.iter().flat_map(|name| steps(&release, name));
    let apk = "${{ needs.android-signed.outputs.files }}";
    for step in all.chain(publish_steps.clone()) {
        for key in ["continue-on-error", "shell", "working-directory"] {
            assert!(step[key].is_null(), "{key} on {step:?}");
        }
        let signed = step["with"]["artifact-ids"].as_str() == Some(apk);
        let condition = signed.then_some("${{ needs.owner.outputs.certificate != '' }}");
        assert_eq!(step["if"].as_str(), condition, "{step:?}");
        assert!(is_pinned(&step), "{step:?}");
        assert!(
            !action(&step).contains("cache"),
            "a release compiles everything"
        );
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
        (
            "android",
            "fleet-android-unsigned",
            "${{ runner.temp }}/fleet-android-unsigned.apk",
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
            release["jobs"][name]["outputs"]["files"].as_str(),
            Some("${{ steps.files.outputs.artifact-id }}")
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

    assert_eq!(
        kinds(&publish_steps),
        [
            "actions/download-artifact",
            "actions/download-artifact",
            "actions/download-artifact",
            "actions/download-artifact",
            "actions/download-artifact",
            "Gather the files of the release",
            GATE,
            "actions/attest",
            "Verify the provenance of each file",
            GATE,
            "Publish the release with its files"
        ],
        "publish runs no code from the tagged commit"
    );
    let [downloads @ .., gather, gate, attest, verify, _, create] = publish_steps.as_slice() else {
        panic!("the files are gathered, attested, then published");
    };
    let from = [
        "macos",
        "linux",
        "desktop-macos",
        "desktop-linux",
        "android-signed",
    ];
    for (step, job) in downloads.iter().zip(from) {
        let files = format!("${{{{ needs.{job}.outputs.files }}}}");
        let path = format!("${{{{ runner.temp }}}}/{job}");
        assert_eq!(
            pairs(&step["with"]),
            [("artifact-ids", files.as_str()), ("path", path.as_str())]
        );
    }
    let certificate = "${{ needs.owner.outputs.certificate }}";
    assert_eq!(pairs(&gather["env"]), [("CERTIFICATE", certificate)]);
    assert_eq!(attest["id"].as_str(), Some("provenance"));
    assert_eq!(
        pairs(&attest["with"]),
        [("subject-path", "${{ runner.temp }}/release/*")]
    );
    let token = ("GH_TOKEN", "${{ github.token }}");
    let bundle = ("BUNDLE", "${{ steps.provenance.outputs.bundle-path }}");
    assert_eq!(pairs(&gate["env"]), [token]);
    assert_eq!(pairs(&verify["env"]), [token, bundle]);
    assert_eq!(pairs(&create["env"]), [token]);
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

/// Runs a script as GitHub does. Gives its refusal, empty when it passes. The owner has a key once the folder has its
/// `certificate`.
fn refusal(script: &str, state: &Path) -> String {
    let certificate = fs::read_to_string(state.join("certificate")).unwrap_or_default();
    let output = Command::new("bash")
        .args(["-eo", "pipefail", "-c", &format!("{GH}{script}")])
        .env("LC_ALL", "C")
        .env("STATE", state)
        .env("RUNNER_TEMP", state)
        .env("BUNDLE", "signed.json")
        .env("CERTIFICATE", certificate)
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
    let gate = script(&publish, GATE);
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
    let files = [
        ("android-signed", "fleet-android-arm64.apk"),
        ("desktop-linux", "fleet-desktop-linux-amd64.deb"),
        ("desktop-linux", "fleet-desktop-linux-amd64.tar.gz"),
        ("desktop-macos", "fleet-desktop-macos-arm64.zip"),
        ("linux", "fleet-linux-x86_64.tar.gz"),
        ("macos", "fleet-macos-arm64.tar.gz"),
    ];
    let passes = |state: &Path, scripts: &[&str]| {
        scripts
            .iter()
            .all(|script| refusal(script, state).is_empty())
    };
    let read = |state: &Path, name: &str| fs::read_to_string(state.join(name)).unwrap_or_default();

    // Until the owner has a key, no job signs an APK and the release has none.
    for (certificate, built) in [("c0ffee", &files[..]), ("", &files[1..])] {
        let downloaded = || {
            let state = github(&[("certificate", certificate)]);
            let intruder = ("linux", "fleet-macos-arm64.tar.gz");
            for (job, file) in built.iter().chain([&intruder]) {
                let folder = state.path().join(job);
                fs::create_dir_all(&folder).expect(job);
                fs::write(folder.join(file), format!("from {job}")).expect(file);
            }
            state
        };
        let state = downloaded();
        let state = state.path();
        assert!(passes(state, &scripts));
        let names: Vec<&str> = built.iter().map(|(_, file)| *file).collect();
        assert_eq!(
            read(state, "published"),
            format!("SHA256SUMS\n{}\n", names.join("\n"))
        );
        assert_eq!(read(state, "verified"), read(state, "published"));
        let sums = read(state, "release/SHA256SUMS");
        let named: Vec<&str> = sums.lines().map(|line| &line[66..]).collect();
        assert_eq!(named, names);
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
}

/// The two workflows whose job `android-signed` holds the key of the owner.
fn signers() -> [Value; 2] {
    ["desktop.yml", "release.yml"].map(workflow_file)
}

#[test]
fn signs_the_apk_without_running_anything_of_the_repository() {
    let [desktop, release] = signers();
    for workflow in [&desktop, &release] {
        let job = &workflow["jobs"]["android-signed"];
        for key in [
            "uses",
            "container",
            "services",
            "env",
            "defaults",
            "continue-on-error",
        ] {
            assert!(job[key].is_null(), "{key} on the job that signs");
        }
        assert_eq!(job["runs-on"].as_str(), Some("ubuntu-24.04"));
        let rights = job["permissions"].as_mapping().expect("permissions");
        assert!(rights.values().all(|right| right == "read"), "{rights:?}");
        for step in steps(workflow, "android-signed") {
            assert!(is_pinned(&step), "{step:?}");
            for key in ["if", "continue-on-error", "shell", "working-directory"] {
                assert!(step[key].is_null(), "{key} on {step:?}");
            }
        }
    }
    let mut main = steps(&desktop, "android-signed");
    let tagged = steps(&release, "android-signed");
    let signature = ["actions/download-artifact", SIGN, "actions/upload-artifact"];
    assert_eq!(kinds(&main), signature);
    assert_eq!(kinds(&tagged), [&[GATE], &signature[..]].concat());
    let certificate = |job: &str| format!("${{{{ needs.{job}.outputs.certificate }}}}");
    let read = main[1]["env"]["CERTIFICATE"].as_str();
    assert_eq!(read, Some(certificate("android").as_str()));
    main[1]["env"]["CERTIFICATE"] = certificate("owner").into();
    assert_eq!(main[..2], tagged[1..3], "the same signature");
    assert_eq!(
        pairs(&main[0]["with"]),
        [
            ("artifact-ids", "${{ needs.android.outputs.files }}"),
            ("path", "${{ runner.temp }}")
        ]
    );
    // No APK with this key comes from a commit that failed its checks.
    let verdict = serde_yaml_ng::to_value(["android", "desktop"]).expect("needs");
    assert_eq!(desktop["jobs"]["android-signed"]["needs"], verdict);
    assert_eq!(
        script(&tagged, GATE),
        script(&steps(&release, "publish"), GATE)
    );
}

#[test]
fn lets_no_pull_request_reach_the_key_of_the_owner() {
    use serde_json::json;
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    for file in fs::read_dir(folder).expect("workflows") {
        let name = file.expect("file").file_name();
        let name = name.to_str().expect("name");
        let mut workflow = workflow_file(name);
        // These two run with the rights of main on what a pull request says.
        let on = serde_yaml_ng::to_string(&workflow["on"]).expect("on");
        for trigger in ["pull_request_target", "workflow_run"] {
            assert!(!on.contains(trigger), "{trigger} in {name}");
        }
        let jobs = workflow["jobs"].as_mapping_mut().expect("jobs");
        let signs = jobs.remove("android-signed").is_some();
        assert_eq!(signs, ["desktop.yml", "release.yml"].contains(&name));
        for (job, value) in &*jobs {
            for key in ["environment", "secrets"] {
                assert!(value[key].is_null(), "{key} on {job:?} in {name}");
            }
        }
        let rest = serde_yaml_ng::to_string(&workflow).expect("workflow");
        for expression in rest.split("${{").skip(1) {
            let expression = expression.split("}}").next().unwrap_or_default();
            assert!(!expression.contains("secrets"), "{expression} in {name}");
        }
    }

    let [desktop, release] = signers();
    for workflow in [&desktop, &release] {
        let job = &workflow["jobs"]["android-signed"];
        assert_eq!(job["environment"]["name"].as_str(), Some("android-signing"));
    }
    let runs = |workflow: &Value, job: &str, event: &str, certificate: &str| {
        let outputs = json!({"outputs": {"certificate": certificate}});
        let contexts = json!({
            "github": {"event_name": event},
            "needs": {"android": outputs, "owner": outputs}
        });
        let condition = workflow["jobs"][job]["if"].as_str().expect("condition");
        evaluate_in(condition, &contexts)
    };
    let pull_request = runs(&desktop, "android-signed", "pull_request", "c0ffee");
    assert_eq!(pull_request, json!(false));
    // A release without a key builds no APK, so its signature is skipped too.
    for (workflow, job) in [(&desktop, "android-signed"), (&release, "android")] {
        assert_eq!(runs(workflow, job, "push", "c0ffee"), json!(true));
        assert_eq!(runs(workflow, job, "push", ""), json!(false), "no key yet");
    }
    let built = serde_yaml_ng::to_value(["owner", "android"]).expect("needs");
    assert_eq!(release["jobs"]["android-signed"]["needs"], built);
    // What this key does not sign can still be installed.
    let builds = steps(&desktop, "android");
    let throwaway = builds
        .iter()
        .find(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains("throwaway"))
        })
        .expect("the throwaway key");
    for (event, certificate, signed) in [
        ("pull_request", "c0ffee", true),
        ("pull_request", "", true),
        ("push", "", true),
        ("push", "c0ffee", false),
    ] {
        let contexts = json!({
            "github": {"event_name": event},
            "steps": {"owner": {"outputs": {"certificate": certificate}}}
        });
        let condition = throwaway["if"].as_str().expect("condition");
        assert_eq!(evaluate_in(condition, &contexts), json!(signed), "{event}");
    }
}

#[test]
fn reads_the_certificate_before_the_code_of_any_dependency_runs() {
    let [desktop, release] = signers();
    let [main, tagged] = [(&desktop, "android"), (&release, "owner")].map(|(workflow, job)| {
        let steps = steps(workflow, job);
        assert_eq!(action(&steps[0]), "actions/checkout");
        assert_eq!(steps[1]["id"].as_str(), Some("owner"));
        assert_eq!(
            workflow["jobs"][job]["outputs"]["certificate"].as_str(),
            Some("${{ steps.owner.outputs.certificate }}")
        );
        steps
    });
    assert_eq!(main[1], tagged[1]);
    // GitHub drops an output that a later step has masked: in a release, nothing follows.
    assert_eq!(tagged.len(), 2);
    let read = |text: Option<&str>| {
        let workspace = tempfile::tempdir().expect("tempdir");
        fs::create_dir(workspace.path().join(".github")).expect(".github");
        if let Some(text) = text {
            let file = workspace.path().join(".github/android-certificate.sha256");
            fs::write(file, text).expect("certificate");
        }
        let output = Command::new("bash")
            .args(["-e", "-c", main[1]["run"].as_str().expect("script")])
            .env("GITHUB_WORKSPACE", workspace.path())
            .env("GITHUB_OUTPUT", "/dev/stdout")
            .output()
            .expect("read the certificate");
        let said = String::from_utf8(output.stdout).expect("output");
        output.status.success().then_some(said)
    };
    let digest = "0123456789abcdef".repeat(4);
    assert_eq!(read(None).as_deref(), Some(""));
    assert_eq!(
        read(Some(&format!("{digest}\n"))),
        Some(format!("certificate={digest}\n"))
    );
    for wrong in ["", &digest[1..], &digest.to_uppercase(), "$(id)"] {
        assert_eq!(read(Some(wrong)), None, "{wrong:?} is no certificate");
    }
}

/// Stand for the tools of the runner: each writes in the APK what it did.
const ZIPALIGN: &str = r#"#!/bin/sh
[ "$1 $2 $3" = "-P 16 4" ] && { cat "$4" && echo aligned; } > "$5"
"#;
const APKSIGNER: &str = r#"#!/bin/sh
case "$*" in
  "sign --ks key.p12 --ks-pass env:PASSWORD "*)
    if [ "$(cat key.p12) $PASSWORD" != "the key its password" ]; then echo "wrong password" >&2; exit 1; fi
    echo signed >> "$6" ;;
  "verify --print-certs "*) grep -qx signed "$3" && cat "$ANDROID_HOME/signers" ;;
  *) exit 1 ;;
esac
"#;

#[test]
fn signs_with_the_certificate_of_the_owner_or_stops() {
    use std::os::unix::fs::PermissionsExt;
    let android = tempfile::tempdir().expect("tempdir");
    let tools = [
        ("9.0.0", "exit 1", "exit 1"),
        ("37.0.0", ZIPALIGN, APKSIGNER),
    ];
    for (version, zipalign, apksigner) in tools {
        let folder = android.path().join("build-tools").join(version);
        fs::create_dir_all(&folder).expect("build-tools");
        for (name, text) in [("zipalign", zipalign), ("apksigner", apksigner)] {
            let tool = folder.join(name);
            fs::write(&tool, text).expect(name);
            fs::set_permissions(tool, fs::Permissions::from_mode(0o755)).expect(name);
        }
    }
    let line = |digest: &str| format!("Signer #1 certificate SHA-256 digest: {digest}\n");
    let mine = "Signer #1 certificate DN: CN=Fleet\n".to_string() + &line("c0ffee");
    for (workflow, options) in signers().iter().zip(["-e", "-eo pipefail"]) {
        let steps = steps(workflow, "android-signed");
        let sign = |signers: &str, key: &str, password: &str| {
            let runner = tempfile::tempdir().expect("tempdir");
            let apk = |name: &str| runner.path().join(format!("fleet-android-{name}.apk"));
            fs::write(apk("unsigned"), "built\n").expect("APK");
            fs::write(android.path().join("signers"), signers).expect("signers");
            let output = Command::new("bash")
                .args(options.split(' '))
                .args(["-c", script(&steps, SIGN)])
                .env("RUNNER_TEMP", runner.path())
                .env("ANDROID_HOME", android.path())
                .env("CERTIFICATE", "c0ffee")
                .env("KEY", key)
                .env("PASSWORD", password)
                .output()
                .expect("sign");
            assert!(!runner.path().join("key.p12").exists(), "the key stays");
            let signed = fs::read_to_string(apk("arm64")).unwrap_or_default();
            let said = String::from_utf8(output.stderr).expect("message");
            (output.status.success(), signed, said)
        };
        let key = "dGhlIGtleQ==";
        let (passes, signed, said) = sign(&mine, key, "its password");
        assert!(passes, "{said}");
        assert_eq!(signed, "built\naligned\nsigned\n");
        for (what, signers) in [
            ("another certificate", line("bad")),
            ("one more certificate", mine.clone() + &line("bad")),
            ("no certificate", String::new()),
        ] {
            let (passes, _, said) = sign(&signers, key, "its password");
            assert!(!passes, "{what}");
            assert!(said.contains("instead of c0ffee"), "{what}: {said}");
        }
        assert!(!sign(&mine, key, "").0, "without a password");
        assert!(!sign(&mine, "", "its password").0, "without a key");
    }
}

/// GitHub lets one run of a group go to its end while one waits, and the newest takes the place of the one that waits.
/// On main, a new push also cancels the run in progress, so only the newest commit consumes runners.
#[test]
fn a_new_commit_replaces_the_runs_of_its_pull_request_and_the_one_that_waits_on_main() {
    use serde_json::json;
    let workflow = workflow();
    let group = workflow["concurrency"]["group"].as_str().expect("group");
    let group = &group[group.find("${{").expect("group expression")..];
    let cancel = workflow["concurrency"]["cancel-in-progress"]
        .as_str()
        .expect("cancellation expression");
    assert!(workflow["concurrency"]["queue"].is_null());
    let group = |event| evaluate(group, &event);
    let cancel = |event| evaluate(cancel, &event);
    let push = |sha| json!({"event_name": "push", "sha": sha, "ref_name": "main", "event": {}});
    assert_eq!(group(push("first")), group(push("second")));
    assert_eq!(cancel(push("first")), json!(true));
    let pull = |sha, number| json!({"event_name": "pull_request", "sha": sha, "ref_name": "a merge", "event": {"pull_request": {"number": number}}});
    assert_eq!(group(pull("first", 42)), group(pull("second", 42)));
    assert_ne!(group(pull("first", 42)), group(pull("first", 43)));
    assert_ne!(group(pull("first", 42)), group(push("first")));
    assert_eq!(cancel(pull("second", 42)), json!(true));
}

/// Each action keeps the code that was read, and the checkout leaves no credentials to the others.
fn trusts_no_action(steps: &[Value]) {
    for step in steps {
        assert!(is_pinned(step), "{step:?}");
        if action(step) == "actions/checkout" {
            assert_eq!(step["with"]["persist-credentials"].as_bool(), Some(false));
        }
    }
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
    trusts_no_action(&steps(&contract, "contract"));
    assert!(text.contains("harness-cli-flags.txt"));
}

/// It runs the scripts of a pull request, so it holds nothing worth taking.
#[test]
fn runs_the_android_app_against_fleet_when_their_link_changes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let android = workflow_file("android.yml");
    assert_eq!(pairs(&android["permissions"]), [("contents", "read")]);

    let paths = &android["on"]["pull_request"]["paths"];
    assert_eq!(&android["on"]["push"]["paths"], paths);
    for path in paths.as_sequence().expect("paths") {
        let path = path.as_str().expect("path");
        assert!(
            root.join(path.trim_end_matches("/**")).exists(),
            "{path} has moved, and starts no run any more"
        );
    }

    for job in ["apk", "host", "link"] {
        trusts_no_action(&steps(&android, job));
        let own = &android["jobs"][job]["permissions"];
        assert!(own.is_null(), "{job} takes those of the workflow");
    }
    let link = &android["jobs"]["link"];
    let images =
        serde_yaml_ng::to_value(["android-30", "android-34", "android-36"]).expect("images");
    assert_eq!(link["strategy"]["matrix"]["image"], images);
    let steps = steps(&android, "link");
    let kept = steps.last().expect("a step");
    assert_eq!(action(kept), "actions/upload-artifact");
    assert_eq!(kept["if"].as_str(), Some("failure()"));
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
