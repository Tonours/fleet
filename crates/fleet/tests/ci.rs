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
            if ["linux", "macos"].contains(&name) {
                assert_eq!(job["if"].as_str(), Some("${{ always() }}"));
            } else {
                assert!(job["if"].is_null(), "{name} runs for every event");
            }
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
            ("macos-lint", "macos-15"),
            ("macos-tests", "macos-15"),
            ("macos", "ubuntu-latest"),
            ("gitleaks", "ubuntu-latest"),
        ]
    );
}

#[test]
fn keeps_rust_out_of_the_quick_jobs_and_publishes_no_artifacts() {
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
    let jobs = jobs.keys().map(|name| name.as_str().expect("job name"));
    for step in jobs.flat_map(|name| steps(&workflow, name)) {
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
    let position = |prefix: &str| {
        steps
            .iter()
            .position(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|action| action.starts_with(prefix))
            })
            .unwrap_or_else(|| panic!("{prefix} step in {job}"))
    };
    let node = position("actions/setup-node@");
    assert_eq!(steps[node]["with"]["node-version"].as_u64(), Some(24));
    let rust = position("dtolnay/rust-toolchain@");
    let cargo = steps
        .iter()
        .position(|step| {
            step["run"]
                .as_str()
                .is_some_and(|command| command.contains("cargo "))
        })
        .unwrap_or_else(|| panic!("cargo step in {job}"));
    assert!(
        node < cargo && rust < cargo,
        "set up Node and Rust before cargo in {job}"
    );
    steps
        .iter()
        .flat_map(|step| step["run"].as_str().unwrap_or_default().lines())
        .map(str::trim)
        .filter(|command| !command.is_empty())
        .map(str::to_string)
        .collect()
}

/// What each system runs besides clippy and its share of the suite.
struct System {
    name: &'static str,
    lint_first: &'static [&'static str],
    tests_first: &'static [&'static str],
    /// How many crates hold the integration tests: one per core of the machine.
    crates: u8,
    test_threads: u8,
    tests_last: &'static [&'static str],
}

const SYSTEMS: [System; 2] = [
    System {
        name: "linux",
        lint_first: &["cargo check --locked -p fleet --lib"],
        tests_first: &[
            "sh scripts/install-nextest.sh",
            "# Only from Ubuntu. Avoid unrelated vendor feeds on the runner.",
            "ubuntu=/etc/apt/sources.list.d/ubuntu.sources",
            r#"if [[ ! -s "$ubuntu" ]]; then ubuntu=/etc/apt/sources.list; fi"#,
            r#"test -s "$ubuntu""#,
            r#"sources=(-o "Dir::Etc::sourcelist=$ubuntu" -o Dir::Etc::sourceparts=-)"#,
            r#"sudo apt-get "${sources[@]}" update"#,
            r#"sudo apt-get "${sources[@]}" install -y bubblewrap"#,
            "sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0",
            "sudo mount -t tmpfs -o size=6g,mode=1777,nr_inodes=0 tmpfs /tmp",
        ],
        crates: 4,
        test_threads: 8,
        tests_last: &["cargo test --config .github/cargo.toml --locked --no-fail-fast --doc"],
    },
    System {
        name: "macos",
        lint_first: &[],
        tests_first: &["sudo mdutil -a -i off", "sh scripts/install-nextest.sh"],
        crates: 3,
        test_threads: 6,
        tests_last: &[],
    },
];

/// The shards of a system's test job: `1..=n`, each in its own machine.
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
    shards
}

#[test]
fn runs_clippy_and_the_full_suite_on_each_system() {
    let workflow = workflow();
    assert!(workflow["env"].is_null());
    assert_eq!(workflow["defaults"]["run"]["shell"].as_str(), Some("bash"));
    for system in SYSTEMS {
        let (lint, tests) = (
            format!("{}-lint", system.name),
            format!("{}-tests", system.name),
        );
        let rust = steps(&workflow, &lint)
            .into_iter()
            .find(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|action| action.starts_with("dtolnay/rust-toolchain@"))
            })
            .expect("a toolchain in the lint job");
        assert_eq!(rust["with"]["components"].as_str(), Some("clippy"));
        assert_eq!(
            plain_commands(&workflow, &lint),
            [
                system.lint_first,
                &["cargo clippy --locked --all-targets -- -D warnings"]
            ]
            .concat()
        );

        let shards = shards(&workflow, &tests);
        let targets = format!(
            "targets=\"$(node scripts/test-crates.mjs {})\"",
            system.crates
        );
        // Every machine compiles the same suite, so the slices leave no test out.
        let run = format!(
            "cargo nextest run --config .github/cargo.toml --locked --no-fail-fast $targets \
             --partition slice:${{{{ matrix.shard }}}}/{} --test-threads {}",
            shards.len(),
            system.test_threads
        );
        assert_eq!(
            plain_commands(&workflow, &tests),
            [
                system.tests_first,
                &[&targets, &run],
                system.tests_last,
                &["echo \"shard-${{ matrix.shard }}=passed\" >> \"$GITHUB_OUTPUT\""]
            ]
            .concat()
        );
        let signed: Vec<(&str, &str)> = pairs(&workflow["jobs"][tests.as_str()]["outputs"]);
        assert_eq!(signed.len(), shards.len());
        for (shard, (name, value)) in shards.iter().zip(signed) {
            assert_eq!(name, format!("shard-{shard}"));
            assert_eq!(
                value,
                format!("${{{{ steps.suite.outputs.shard-{shard} }}}}")
            );
        }
    }
}

#[test]
fn restores_compiled_dependencies_but_never_fleet_itself() {
    let workflow = workflow();
    let cached: Vec<(&str, Value)> = workflow["jobs"]
        .as_mapping()
        .expect("jobs")
        .iter()
        .flat_map(|(name, job)| {
            let name = name.as_str().expect("job name");
            let steps = job["steps"].as_sequence().expect("steps").clone();
            steps.into_iter().map(move |step| (name, step))
        })
        .filter(|(_, step)| {
            step["uses"]
                .as_str()
                .is_some_and(|action| action.contains("cache"))
        })
        .collect();
    assert_eq!(
        cached.iter().map(|(job, _)| *job).collect::<Vec<_>>(),
        ["linux-tests", "macos-tests"]
    );
    for (job, step) in cached {
        assert_eq!(
            step["with"]["path"].as_str(),
            Some("target/debug/build/*\n!target/debug/build/fleet\n"),
            "{job} compiles fleet from the checkout"
        );
    }
}

#[test]
fn gives_one_verdict_per_system_from_its_lint_and_every_shard() {
    let workflow = workflow();
    for System { name: system, .. } in SYSTEMS {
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
            let filled = command
                .replace(&format!("${{{{ needs.{system}-lint.result }}}}"), lint)
                .replace(&format!("${{{{ needs.{system}-tests.result }}}}"), tests)
                .replace(
                    &format!("${{{{ join(needs.{system}-tests.outputs.*, ' ') }}}}"),
                    signed,
                );
            assert!(!filled.contains("${{"), "{filled}");
            Command::new("bash")
                .args(["-e", "-c", &filled])
                .status()
                .expect("run the verdict")
                .success()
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
            ("checks", "read")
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
    assert_eq!(
        kinds,
        [
            "actions/download-artifact",
            "Wait for the main CI run of the tagged commit",
            "Publish the release with its files"
        ],
        "publish runs no code from the tagged commit and checks CI right before the upload"
    );
    assert!(
        publish_steps[0]["with"]["name"].is_null(),
        "publish takes every build"
    );
    assert_eq!(
        publish_steps[0]["with"]["merge-multiple"].as_bool(),
        Some(true)
    );
    assert_eq!(
        publish_steps[0]["with"]["path"].as_str(),
        Some("${{ runner.temp }}/release")
    );
    let gate = &publish_steps[1];
    assert_eq!(pairs(&gate["env"]), [("GH_TOKEN", "${{ github.token }}")]);
    let lines: Vec<&str> = gate["run"]
        .as_str()
        .expect("gate script")
        .lines()
        .map(str::trim)
        .collect();
    assert_eq!(
        lines,
        [
            "find_run() {",
            r#"gh run list --repo "$GITHUB_REPOSITORY" --workflow ci.yml --branch main --event push --commit "$GITHUB_SHA" --limit 1 --json databaseId --jq '.[0].databaseId // empty'"#,
            "}",
            "for _ in $(seq 10); do",
            r#"run="$(find_run)""#,
            r#"[ -n "$run" ] && break"#,
            "sleep 30",
            "done",
            r#"if [ -z "$run" ]; then"#,
            r#"echo "No CI run on main for $GITHUB_SHA. Release a commit that was the tip of a push to main, once its CI run has started." >&2"#,
            "exit 1",
            "fi",
            r#"gh run watch --repo "$GITHUB_REPOSITORY" "$run" --exit-status --interval 30"#,
            r#"attempt="$(gh run view --repo "$GITHUB_REPOSITORY" "$run" --json attempt --jq .attempt)""#,
            r#"verdict="$(gh run view --repo "$GITHUB_REPOSITORY" "$run" --attempt "$attempt" --json conclusion,jobs --jq '"\(.conclusion) \([.jobs[] | select(.name == "macos" or .name == "linux").conclusion] | join(" "))"')""#,
            r#"latest="$(gh run view --repo "$GITHUB_REPOSITORY" "$run" --json attempt --jq .attempt)""#,
            r#"newest="$(find_run)""#,
            r#"if [ "$verdict" != "success success success" ] || [ "$latest" != "$attempt" ] || [ "$newest" != "$run" ]; then"#,
            r#"echo "CI run $run attempt $attempt: run, linux and macos jobs $verdict, latest attempt $latest, newest run $newest. Re-run all jobs of the newest CI run, then of this workflow." >&2"#,
            "exit 1",
            "fi",
        ],
        "the release gate, line by line"
    );
    let upload = &publish_steps[2];
    assert_eq!(pairs(&upload["env"]), [("GH_TOKEN", "${{ github.token }}")]);
    let lines: Vec<&str> = upload["run"]
        .as_str()
        .expect("publish script")
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .collect();
    assert_eq!(
        lines,
        [
            r#"cd "$RUNNER_TEMP/release""#,
            "files=(fleet-macos-arm64.tar.gz fleet-linux-x86_64.tar.gz fleet-desktop-macos-arm64.zip fleet-desktop-linux-amd64.deb fleet-desktop-linux-amd64.tar.gz)",
            r#"sha256sum "${files[@]}" > SHA256SUMS"#,
            r#"tagged="$(gh api "repos/$GITHUB_REPOSITORY/commits/$GITHUB_REF" --jq .sha)""#,
            r#"if [ "$tagged" != "$GITHUB_SHA" ]; then"#,
            r#"echo "The tag $GITHUB_REF_NAME moved to $tagged since this build of $GITHUB_SHA." >&2"#,
            "exit 1",
            "fi",
            r#"gh release create --repo "$GITHUB_REPOSITORY" --verify-tag --generate-notes -- "$GITHUB_REF_NAME" "${files[@]}" SHA256SUMS"#,
        ],
        "one command creates the release with every file"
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
