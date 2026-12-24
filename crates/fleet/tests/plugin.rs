//! Port of `test/plugin.test.ts`. The launcher runs `<root>/bin/<binary>`;
//! the tests give it a plugin root whose `bin/` holds recorders or copies of
//! the binaries cargo built for this test run.

mod common;

use common::support::{Setup, run};
use common::temp_dir;
use fleet::daemon::daemon::start_daemon;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn launcher() -> PathBuf {
    repo().join("plugin/fleet.sh")
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[derive(Debug, PartialEq, Eq)]
struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

fn ran(code: i32, stdout: &str, stderr: &str) -> Ran {
    Ran {
        code,
        stdout: stdout.to_string(),
        stderr: stderr.to_string(),
    }
}

type Env = Vec<(String, String)>;

fn env_of(pairs: &[(&str, &str)]) -> Env {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn with(env: &Env, extra: &[(&str, &str)]) -> Env {
    let mut merged: Env = env
        .iter()
        .filter(|(key, _)| !extra.iter().any(|(name, _)| name == key))
        .cloned()
        .collect();
    merged.extend(env_of(extra));
    merged
}

/// `sh(args, env, cwd)`: the environment is exactly `env`.
fn sh(args: &[&str], env: &Env, cwd: &Path) -> Ran {
    let output = Command::new("/bin/sh")
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(cwd)
        .output()
        .expect("run sh");
    Ran {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

async fn sh_blocking(args: Vec<String>, env: Env, cwd: PathBuf) -> Ran {
    tokio::task::spawn_blocking(move || {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        sh(&refs, &env, &cwd)
    })
    .await
    .expect("join")
}

fn base() -> (Env, TempDir) {
    let home = temp_dir();
    let env = env_of(&[
        ("PATH", "/usr/bin:/bin"),
        ("HOME", &text(home.path())),
        ("FLEET_CONFIG_DIR", &text(&home.path().join("none"))),
    ]);
    (env, home)
}

fn script(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, format!("#!/bin/sh\n{body}")).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// `recorder(dir, name, then)`: writes its arguments to `<path>.argv`.
fn recorder(dir: &Path, name: &str, then: &str) -> PathBuf {
    let path = dir.join(name);
    script(
        &path,
        &format!("printf '%s\\n' \"$@\" > \"$0.argv\"\n{then}"),
    );
    path
}

fn argv(path: &Path) -> Vec<String> {
    fs::read_to_string(format!("{}.argv", path.display()))
        .expect("argv")
        .trim()
        .split('\n')
        .map(str::to_string)
        .collect()
}

/// A plugin root with the launcher and a recorder for each named binary.
fn root_with_recorders(names: &[(&str, &str)]) -> (TempDir, Vec<PathBuf>) {
    let root = temp_dir();
    fs::create_dir_all(root.path().join("plugin")).expect("mkdir");
    fs::copy(launcher(), root.path().join("plugin/fleet.sh")).expect("copy launcher");
    let recorders = names
        .iter()
        .map(|(name, then)| recorder(&root.path().join("bin"), name, then))
        .collect();
    (root, recorders)
}

/// A plugin root with the launcher and real copies of the built binaries.
fn root_with_binaries(names: &[(&str, &str)]) -> TempDir {
    let root = temp_dir();
    fs::create_dir_all(root.path().join("plugin")).expect("mkdir");
    fs::create_dir_all(root.path().join("bin")).expect("mkdir");
    fs::copy(launcher(), root.path().join("plugin/fleet.sh")).expect("copy launcher");
    for (name, source) in names {
        fs::copy(source, root.path().join("bin").join(name)).expect("copy binary");
    }
    root
}

const FLEET: &str = env!("CARGO_BIN_EXE_fleet");

// it: names fleet at the package version, with unique ids and commands that only call the launcher with a verb it knows
#[test]
fn names_fleet_at_the_package_version_with_unique_ids_and_commands_that_only_call_the_launcher_with_a_verb_it_knows()
 {
    let manifest: toml::Value =
        toml::from_str(&fs::read_to_string(repo().join("herdr-plugin.toml")).expect("manifest"))
            .expect("parse manifest");
    let cargo: toml::Value =
        toml::from_str(&fs::read_to_string(repo().join("Cargo.toml")).expect("Cargo.toml"))
            .expect("parse Cargo.toml");
    let version = cargo["workspace"]["package"]["version"]
        .as_str()
        .expect("version");
    let string = |value: &toml::Value| value.as_str().expect("string").to_string();
    assert_eq!(string(&manifest["id"]), "fleet");
    assert_eq!(string(&manifest["name"]), "fleet");
    assert_eq!(string(&manifest["version"]), version);
    assert_eq!(string(&manifest["min_herdr_version"]), "0.9.0");
    let platforms = manifest["platforms"].as_array().expect("platforms");
    assert_eq!(
        platforms.iter().map(string).collect::<Vec<_>>(),
        ["macos", "linux"]
    );
    assert!(manifest.get("panes").is_none());
    let actions = manifest["actions"].as_array().expect("actions");
    let ids: Vec<String> = actions.iter().map(|action| string(&action["id"])).collect();
    assert_eq!(
        ids,
        [
            "fleet-pause",
            "fleet-resume",
            "fleet-jump",
            "fleet-fresh",
            "fleet-restart",
            "fleet-setup",
            "fleet-update",
            "fleet-remove-service",
        ]
    );
    for action in actions {
        let contexts: Vec<String> = action["contexts"]
            .as_array()
            .expect("contexts")
            .iter()
            .map(string)
            .collect();
        assert_eq!(contexts, ["pane", "workspace"]);
    }
    let build: Vec<Vec<String>> = manifest["build"]
        .as_array()
        .expect("build")
        .iter()
        .map(|entry| {
            entry["command"]
                .as_array()
                .expect("command")
                .iter()
                .map(string)
                .collect()
        })
        .collect();
    assert_eq!(build, [["sh", "plugin/fleet.sh", "build"]]);
    let pattern =
        regex::Regex::new(r#"^exec "\$HERDR_PLUGIN_ROOT/plugin/fleet\.sh" ([a-z-]+)$"#).unwrap();
    let mut verbs = Vec::new();
    for section in ["startup", "actions"] {
        for entry in manifest[section].as_array().expect("section") {
            let command: Vec<String> = entry["command"]
                .as_array()
                .expect("command")
                .iter()
                .map(string)
                .collect();
            assert_eq!(command.len(), 3);
            assert_eq!(&command[..2], ["sh", "-c"]);
            verbs.push(
                pattern
                    .captures(&command[2])
                    .map(|found| found[1].to_string())
                    .expect("verb"),
            );
        }
    }
    assert_eq!(
        verbs,
        [
            "startup",
            "pause",
            "resume",
            "jump",
            "fresh",
            "restart",
            "setup",
            "update",
            "remove-service",
        ]
    );
    let source = fs::read_to_string(launcher()).expect("launcher");
    let known: Vec<String> = regex::Regex::new(r"(?m)^([a-z| -]+)\)")
        .unwrap()
        .captures_iter(&source)
        .flat_map(|found| {
            found[1]
                .split(" | ")
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    for verb in verbs.iter().map(String::as_str).chain(["build"]) {
        assert!(known.iter().any(|name| name == verb), "{verb}");
    }
    let status = Command::new("/bin/sh")
        .args(["-n", &text(&launcher())])
        .status()
        .expect("sh -n");
    assert!(status.success());
}

// it: runs the service entry for setup and remove-service and shows its last line, without sound on success and with one on failure
#[test]
fn runs_the_service_entry_for_setup_and_remove_service_and_shows_its_last_line_without_sound_on_success_and_with_one_on_failure()
 {
    let bin = temp_dir();
    let herdr = recorder(bin.path(), "herdr", "");
    let (root, recorders) = root_with_recorders(&[(
        "fleet-service",
        "echo first\necho \"last $1\"\n[ \"$1\" = setup ] || exit 3\n",
    )]);
    let (env, home) = base();
    let env = with(
        &env,
        &[
            ("HERDR_BIN_PATH", &text(&herdr)),
            ("HERDR_PLUGIN_ROOT", &text(root.path())),
        ],
    );
    let ok = sh(&[&text(&launcher()), "setup"], &env, home.path());
    assert_eq!(ok, ran(0, "first\nlast setup\n", ""));
    assert_eq!(argv(&recorders[0]), ["setup"]);
    assert_eq!(
        argv(&herdr),
        [
            "notification",
            "show",
            "fleet: setup",
            "--body",
            "last setup",
            "--sound",
            "none"
        ]
    );
    let failed = sh(&[&text(&launcher()), "remove-service"], &env, home.path());
    assert_eq!(failed, ran(3, "first\nlast remove\n", ""));
    assert_eq!(
        argv(&herdr),
        [
            "notification",
            "show",
            "fleet: remove service",
            "--body",
            "last remove",
            "--sound",
            "request"
        ]
    );
}

// it: builds with corepack pnpm from the checkout herdr runs it in, the resolved node first on PATH, and says when corepack is missing
// changed: the Rust build runs cargo release into <root>/bin from a target outside the root, and says when cargo is missing
#[test]
fn builds_with_cargo_release_into_the_root_bin_from_a_target_outside_the_root_and_says_when_cargo_is_missing()
 {
    let names = BINARIES;
    let tools = temp_dir();
    let cargo = tools.path().join("cargo");
    script(
        &cargo,
        &format!(
            "printf '%s\\n' \"$@\" > \"$0.argv\"\nprintf '%s\\n%s\\n' \"$PWD\" \"$CARGO_TARGET_DIR\" > \"$0.env\"\nmkdir -p \"$CARGO_TARGET_DIR/release\"\nfor n in {}; do printf '#!/bin/sh\\necho %s\\n' \"$n\" > \"$CARGO_TARGET_DIR/release/$n\"; chmod +x \"$CARGO_TARGET_DIR/release/$n\"; done\n",
            names.join(" ")
        ),
    );
    let root = temp_dir();
    fs::create_dir_all(root.path().join("plugin")).expect("mkdir");
    fs::copy(launcher(), root.path().join("plugin/fleet.sh")).expect("copy");
    let tmp = temp_dir();
    let (env, home) = base();
    let on_path = with(
        &env,
        &[
            ("PATH", &format!("{}:/usr/bin:/bin", tools.path().display())),
            ("TMPDIR", &format!("{}/", tmp.path().display())),
            ("HERDR_PLUGIN_ROOT", &text(root.path())),
        ],
    );
    assert_eq!(
        sh(&["plugin/fleet.sh", "build"], &on_path, root.path()).code,
        0
    );
    assert_eq!(argv(&cargo), ["build", "--release", "--locked"]);
    let recorded = fs::read_to_string(format!("{}.env", cargo.display())).expect("env");
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(
        fs::canonicalize(lines[0]).expect("cwd"),
        fs::canonicalize(root.path()).expect("root")
    );
    let caches = if cfg!(target_os = "macos") {
        "Library/Caches"
    } else {
        ".cache"
    };
    assert_eq!(
        lines[1],
        format!("{}/{caches}/fleet/target", home.path().display())
    );
    assert!(!lines[1].starts_with(&text(root.path())));
    for name in names {
        let path = root.path().join("bin").join(name);
        assert_eq!(
            fs::read_to_string(&path).expect("binary"),
            format!("#!/bin/sh\necho {name}\n")
        );
        assert_eq!(
            fs::metadata(&path).expect("meta").permissions().mode() & 0o111,
            0o111
        );
    }
    assert!(!root.path().join("bin").join(".fleet.new").exists());

    // The plugin state dir, when herdr gives one, holds the build tree.
    let state = temp_dir();
    let with_state = with(&on_path, &[("HERDR_PLUGIN_STATE_DIR", &text(state.path()))]);
    assert_eq!(
        sh(&[&text(&launcher()), "build"], &with_state, root.path()).code,
        0
    );
    let recorded = fs::read_to_string(format!("{}.env", cargo.display())).expect("env");
    assert_eq!(
        recorded.lines().nth(1),
        Some(format!("{}/target", state.path().display()).as_str())
    );

    // With HOME unset or empty, the target stays in $TMPDIR.
    for no_home in [
        on_path
            .iter()
            .filter(|(key, _)| key != "HOME")
            .cloned()
            .collect(),
        with(&on_path, &[("HOME", "")]),
    ] {
        assert_eq!(
            sh(&[&text(&launcher()), "build"], &no_home, root.path()).code,
            0
        );
        let recorded = fs::read_to_string(format!("{}.env", cargo.display())).expect("env");
        assert_eq!(
            recorded.lines().nth(1),
            Some(format!("{}/fleet-target", tmp.path().display()).as_str())
        );
    }

    // cargo found only under ~/.cargo/bin.
    let dotcargo = home.path().join(".cargo/bin");
    fs::create_dir_all(&dotcargo).expect("mkdir");
    fs::copy(&cargo, dotcargo.join("cargo")).expect("copy cargo");
    let home_only = with(
        &env,
        &[
            ("HERDR_PLUGIN_ROOT", &text(root.path())),
            ("TMPDIR", &text(tmp.path())),
        ],
    );
    assert_eq!(
        sh(&[&text(&launcher()), "build"], &home_only, root.path()).code,
        0
    );
    assert!(Path::new(&format!("{}.argv", dotcargo.join("cargo").display())).exists());

    let (bare, bare_home) = base();
    assert_eq!(
        sh(
            &[&text(&launcher()), "build"],
            &with(&bare, &[("HERDR_PLUGIN_ROOT", &text(root.path()))]),
            bare_home.path()
        ),
        ran(
            1,
            "",
            &format!(
                "fleet build: no published binaries ({} is not a git checkout) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)\n",
                root.path().display()
            )
        )
    );
    let homeless: Env = bare.into_iter().filter(|(key, _)| key != "HOME").collect();
    assert_eq!(
        sh(
            &[&text(&launcher()), "build"],
            &with(&homeless, &[("HERDR_PLUGIN_ROOT", &text(root.path()))]),
            bare_home.path()
        ),
        ran(
            1,
            "",
            &format!(
                "fleet build: no published binaries ({} is not a git checkout) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)\n",
                root.path().display()
            )
        )
    );
}

const BINARIES: [&str; 5] = [
    "fleet",
    "fleet-daemon",
    "fleet-service",
    "fleet-context-size",
    "fleet-smoke-herdr",
];

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .args([
            "-c",
            "user.name=fleet",
            "-c",
            "user.email=fleet@test",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A clean clone holding the launcher, its bare `origin`, and the clone's commit.
fn clone_with_origin(base: &Path) -> (PathBuf, PathBuf, String) {
    let origin = base.join("origin.git");
    let root = base.join("root");
    fs::create_dir_all(&root).expect("mkdir");
    git(base, &["init", "--quiet", "--bare", &text(&origin)]);
    git(&root, &["init", "--quiet"]);
    fs::create_dir_all(root.join("plugin")).expect("mkdir");
    fs::copy(launcher(), root.join("plugin/fleet.sh")).expect("copy launcher");
    fs::write(root.join("README.md"), "fleet\n").expect("write");
    fs::write(root.join(".gitignore"), "/bin/\n").expect("write");
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "init"]);
    git(&root, &["remote", "add", "origin", &text(&origin)]);
    git(
        &root,
        &["push", "--quiet", "origin", "HEAD:refs/heads/main"],
    );
    let head = git(&root, &["rev-parse", "HEAD"]);
    (root, origin, head)
}

/// Force-pushes to `origin`'s dist branch an orphan commit like CI's: `COMMIT`
/// and `bin/<binary>`, each echoing its name, `fleet` exiting with `fleet_exit`.
fn publish(base: &Path, origin: &Path, commit: &str, fleet_exit: i32) {
    let work = base.join("dist");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).expect("mkdir");
    git(&work, &["init", "--quiet"]);
    fs::write(work.join("COMMIT"), format!("{commit}\n")).expect("write");
    for name in BINARIES {
        let exit = if name == "fleet" { fleet_exit } else { 0 };
        script(
            &work.join("bin").join(name),
            &format!("echo dist {name}\nexit {exit}\n"),
        );
    }
    git(&work, &["add", "."]);
    git(&work, &["commit", "--quiet", "-m", "dist"]);
    git(
        &work,
        &[
            "push",
            "--quiet",
            "--force",
            &text(origin),
            "HEAD:refs/heads/dist",
        ],
    );
}

/// A fake cargo that records its arguments and builds binaries echoing `cargo <name>`.
fn fake_cargo(dir: &Path) -> PathBuf {
    let cargo = dir.join("cargo");
    script(
        &cargo,
        &format!(
            "printf '%s\\n' \"$@\" > \"$0.argv\"\nmkdir -p \"$CARGO_TARGET_DIR/release\"\nfor n in {}; do printf '#!/bin/sh\\necho cargo %s\\n' \"$n\" > \"$CARGO_TARGET_DIR/release/$n\"; chmod +x \"$CARGO_TARGET_DIR/release/$n\"; done\n",
            BINARIES.join(" ")
        ),
    );
    cargo
}

fn installed(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join("bin").join(name)).expect("binary")
}

/// The published binaries are macOS ones: `env` on a Mac.
fn on_a_mac(tools: &Path, env: &Env) -> Env {
    script(&tools.join("uname"), "echo Darwin\n");
    with(
        env,
        &[("PATH", &format!("{}:/usr/bin:/bin", tools.display()))],
    )
}

fn no_dist_left(tmp: &Path) -> bool {
    fs::read_dir(tmp)
        .expect("tmp")
        .all(|entry| !text(&entry.expect("entry").path()).contains("fleet-dist."))
}

// it: an install over a bin/ holding the six old binaries leaves the five current ones and no fleet-board
#[test]
fn an_install_removes_the_retired_fleet_board_binary_and_keeps_the_current_ones() {
    let root = temp_dir();
    fs::create_dir_all(root.path().join("plugin")).expect("mkdir");
    fs::copy(launcher(), root.path().join("plugin/fleet.sh")).expect("copy");
    for name in BINARIES.iter().chain(&["fleet-board"]) {
        script(&root.path().join("bin").join(name), "echo old\n");
    }
    let tools = temp_dir();
    fake_cargo(tools.path());
    let tmp = temp_dir();
    let (env, _home) = base();
    let env = with(
        &env,
        &[
            ("PATH", &format!("{}:/usr/bin:/bin", tools.path().display())),
            ("TMPDIR", &text(tmp.path())),
            ("HERDR_PLUGIN_ROOT", &text(root.path())),
        ],
    );
    assert_eq!(sh(&["plugin/fleet.sh", "build"], &env, root.path()).code, 0);
    let mut left: Vec<String> = fs::read_dir(root.path().join("bin"))
        .expect("bin")
        .map(|entry| text(Path::new(&entry.expect("entry").file_name())))
        .collect();
    left.sort();
    let mut current: Vec<String> = BINARIES.iter().map(ToString::to_string).collect();
    current.sort();
    assert_eq!(left, current);
    assert!(!root.path().join("bin/fleet-board").exists());
}

#[test]
fn installs_the_binaries_ci_published_for_this_commit_without_cargo() {
    let fixture = temp_dir();
    let (root, origin, head) = clone_with_origin(fixture.path());
    publish(fixture.path(), &origin, &head, 2);
    let (tmp, tools) = (temp_dir(), temp_dir());
    let (env, _home) = base();
    let env = with(
        &env,
        &[
            ("TMPDIR", &text(tmp.path())),
            ("HERDR_PLUGIN_ROOT", &text(&root)),
        ],
    );
    assert_eq!(
        sh(
            &["plugin/fleet.sh", "build"],
            &on_a_mac(tools.path(), &env),
            &root
        ),
        ran(0, "", "")
    );
    for name in BINARIES {
        let path = root.join("bin").join(name);
        assert!(installed(&root, name).contains(&format!("echo dist {name}")));
        assert_eq!(
            fs::metadata(&path).expect("meta").permissions().mode() & 0o111,
            0o111
        );
    }
    assert!(!root.join("bin").join(".fleet.new").exists());
    assert!(no_dist_left(tmp.path()));
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn builds_with_cargo_off_macos_even_when_the_published_binaries_seem_to_run() {
    let fixture = temp_dir();
    let (root, origin, head) = clone_with_origin(fixture.path());
    publish(fixture.path(), &origin, &head, 2);
    let tools = temp_dir();
    fake_cargo(tools.path());
    script(&tools.path().join("uname"), "echo Linux\n");
    let (env, _home) = base();
    let env = with(&env, &[("HERDR_PLUGIN_ROOT", &text(&root))]);
    let path = format!("{}:/usr/bin:/bin", tools.path().display());
    let build = || {
        sh(
            &["plugin/fleet.sh", "build"],
            &with(&env, &[("PATH", &path)]),
            &root,
        )
    };
    assert_eq!(build().code, 0);
    assert_eq!(installed(&root, "fleet"), "#!/bin/sh\necho cargo fleet\n");
    fs::remove_file(tools.path().join("cargo")).expect("no cargo");
    assert!(
        build()
            .stderr
            .contains("no published binaries (dist holds macOS binaries only)")
    );
}

#[test]
fn builds_with_cargo_when_the_published_binaries_are_not_for_this_clean_commit_or_do_not_run() {
    let fixture = temp_dir();
    let (root, origin, head) = clone_with_origin(fixture.path());
    let (tools, mac) = (temp_dir(), temp_dir());
    let cargo = fake_cargo(tools.path());
    let tmp = temp_dir();
    let (env, _home) = base();
    let env = on_a_mac(mac.path(), &env);
    let bare = with(
        &env,
        &[
            ("TMPDIR", &text(tmp.path())),
            ("HERDR_PLUGIN_ROOT", &text(&root)),
        ],
    );
    let on_path = on_a_mac(tools.path(), &bare);
    let build = |env: &Env| {
        let _ = fs::remove_file(format!("{}.argv", cargo.display()));
        let result = sh(&["plugin/fleet.sh", "build"], env, &root);
        assert!(no_dist_left(tmp.path()));
        result
    };
    let by_cargo = |env: &Env| {
        assert_eq!(build(env).code, 0);
        assert_eq!(argv(&cargo), ["build", "--release", "--locked"]);
        assert_eq!(installed(&root, "fleet"), "#!/bin/sh\necho cargo fleet\n");
    };

    // No dist branch yet.
    assert_eq!(
        build(&bare),
        ran(
            1,
            "",
            "fleet build: no published binaries (cannot fetch dist from origin) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)\n"
        )
    );

    // Built from another commit.
    let other = "0".repeat(40);
    publish(fixture.path(), &origin, &other, 2);
    by_cargo(&on_path);
    assert_eq!(
        build(&bare),
        ran(
            1,
            "",
            &format!(
                "fleet build: no published binaries (dist holds {other}, not {head}; it is not published for this commit yet) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)\n"
            )
        )
    );

    // For this commit, but not runnable here.
    publish(fixture.path(), &origin, &head, 0);
    by_cargo(&on_path);
    assert!(
        build(&bare)
            .stderr
            .contains("(the dist binaries do not run here)")
    );

    // Runnable, but the owner asks for a source build or the tree has changes.
    publish(fixture.path(), &origin, &head, 2);
    by_cargo(&with(&on_path, &[("FLEET_BUILD", "source")]));
    fs::write(root.join("README.md"), "changed\n").expect("write");
    by_cargo(&on_path);
    assert!(
        build(&bare)
            .stderr
            .contains(&format!("({} has local changes)", root.display()))
    );
}

#[test]
fn fetches_dist_over_ssh_without_ever_prompting() {
    let fixture = temp_dir();
    let (root, _origin, _head) = clone_with_origin(fixture.path());
    git(
        &root,
        &[
            "remote",
            "set-url",
            "origin",
            "ssh://git@example.invalid/fleet.git",
        ],
    );
    let tools = temp_dir();
    let ssh = recorder(tools.path(), "ssh", "exit 255\n");
    let (tmp, mac) = (temp_dir(), temp_dir());
    let (env, _home) = base();
    let env = on_a_mac(mac.path(), &env);
    let env = with(
        &env,
        &[
            ("TMPDIR", &text(tmp.path())),
            ("HERDR_PLUGIN_ROOT", &text(&root)),
        ],
    );
    let refused = "fleet build: no published binaries (cannot fetch dist from origin) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)\n";
    let batch = |args: Vec<String>| {
        args.windows(2)
            .any(|pair| pair[0] == "-o" && pair[1] == "BatchMode=yes")
    };

    // The owner's GIT_SSH_COMMAND, made non-interactive.
    let with_env = with(&env, &[("GIT_SSH_COMMAND", &text(&ssh))]);
    assert_eq!(
        sh(&["plugin/fleet.sh", "build"], &with_env, &root),
        ran(1, "", refused)
    );
    assert!(batch(argv(&ssh)));

    // Their GIT_SSH program, likewise, its path quoted.
    let program = recorder(&tools.path().join("o'connor"), "ssh", "exit 255\n");
    let with_program = with(&env, &[("GIT_SSH", &text(&program))]);
    assert_eq!(
        sh(&["plugin/fleet.sh", "build"], &with_program, &root),
        ran(1, "", refused)
    );
    assert!(batch(argv(&program)));

    // Their core.sshCommand, which comes before GIT_SSH.
    fs::remove_file(format!("{}.argv", ssh.display())).expect("rm");
    let unused = recorder(tools.path(), "unused-ssh", "exit 255\n");
    git(&root, &["config", "core.sshCommand", &text(&ssh)]);
    let with_both = with(&env, &[("GIT_SSH", &text(&unused))]);
    assert_eq!(
        sh(&["plugin/fleet.sh", "build"], &with_both, &root),
        ran(1, "", refused)
    );
    assert!(batch(argv(&ssh)));
    assert!(!Path::new(&format!("{}.argv", unused.display())).exists());
}

// it: reaches the daemon as the owner from any cwd, finds node from FLEET_NODE, fleet.toml or PATH, and refuses an unknown verb
#[test]
fn reaches_the_daemon_as_the_owner_from_any_cwd_finds_node_from_fleet_node_fleet_toml_or_path_and_refuses_an_unknown_verb()
 {
    // not ported: the node lookup; the launcher runs `<root>/bin/*` and
    // needs no node.
    run(async {
        let setup = Setup::new();
        let data_dir = setup.data_dir();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let root = root_with_binaries(&[("fleet", FLEET)]);
        let (env, home) = base();
        let env = with(
            &env,
            &[
                ("FLEET_DATA_DIR", &text(&data_dir)),
                ("FLEET_SESSION_ID", "s-claimed"),
                ("HERDR_PLUGIN_ROOT", &text(root.path())),
            ],
        );
        let run_verb = |verb: &'static str, env: Env| {
            let cwd = home.path().to_path_buf();
            sh_blocking(vec![text(&launcher()), verb.to_string()], env, cwd)
        };
        assert_eq!(run_verb("pause", env.clone()).await.code, 0);
        assert_eq!(
            run_verb("jump", env.clone()).await,
            ran(1, "", "fleet: no pane session needs you\n")
        );
        assert_eq!(
            run_verb("fresh", env.clone()).await,
            ran(
                1,
                "",
                "fleet: no interlocutor: add agents/chief-of-staff.md\n"
            )
        );
        assert_eq!(
            run_verb("restart", env.clone()).await,
            ran(
                1,
                "",
                &format!(
                    "fleet: restart needs the {}; restart the daemon yourself\n",
                    if cfg!(target_os = "macos") {
                        "launchd agent com.tonours.fleet"
                    } else {
                        "systemd unit com.tonours.fleet.service"
                    }
                )
            )
        );
        for retired in ["board", "board-tab", "line", "open-board", "answer"] {
            assert_eq!(
                run_verb(retired, env.clone()).await,
                ran(2, "", &format!("fleet.sh: unknown verb {retired}\n"))
            );
        }
        let shell = sh_blocking(
            vec![
                "-c".into(),
                format!("exec \"{}\" resume", launcher().display()),
            ],
            env.clone(),
            home.path().to_path_buf(),
        )
        .await;
        assert_eq!(shell.code, 0);
        assert_eq!(
            run_verb("nope", env.clone()).await,
            ran(2, "", "fleet.sh: unknown verb nope\n")
        );
        let none = sh_blocking(vec![text(&launcher())], env, home.path().to_path_buf()).await;
        assert_eq!(none.code, 2);
        daemon.stop().await.expect("stop");
    });
}

// it: runs the manifest's commands from the plugin root herdr gives, and its startup link from anywhere
#[test]
fn runs_the_manifest_s_commands_from_the_plugin_root_herdr_gives_and_its_startup_link_from_anywhere()
 {
    run(async {
        let setup = Setup::new();
        let data_dir = setup.data_dir();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let (plugin, through_recorders) = root_with_recorders(&[("fleet-service", "")]);
        let copy = plugin.path().join("plugin/fleet.sh");
        let (env, home) = base();
        let env = with(
            &env,
            &[
                ("HERDR_PLUGIN_ROOT", &text(plugin.path())),
                ("FLEET_DATA_DIR", &text(&data_dir)),
            ],
        );
        let exec = |verb: &str| {
            vec![
                "-c".to_string(),
                format!("exec \"$HERDR_PLUGIN_ROOT/plugin/fleet.sh\" {verb}"),
            ]
        };
        let (recorded_root, recorders) =
            root_with_recorders(&[("fleet", ""), ("fleet-service", "")]);
        let recording = with(&env, &[("HERDR_PLUGIN_ROOT", &text(recorded_root.path()))]);
        sh_blocking(exec("pause"), recording.clone(), home.path().to_path_buf()).await;
        assert_eq!(argv(&recorders[0]), ["pause"]);

        let state = temp_dir();
        let recorded_copy = recorded_root.path().join("plugin/fleet.sh");
        for _ in 0..2 {
            let startup = with(
                &recording,
                &[("HERDR_PLUGIN_STATE_DIR", &text(state.path()))],
            );
            assert_eq!(
                sh_blocking(exec("startup"), startup, home.path().to_path_buf()).await,
                ran(0, "", "")
            );
        }
        assert_eq!(argv(&recorders[1]), ["activate"]);
        assert_eq!(
            fs::read_link(state.path().join("fleet.sh")).expect("link"),
            recorded_copy
        );

        let missing = temp_dir();
        let bare = root_with_binaries(&[]);
        let failing = with(
            &env,
            &[
                ("HERDR_PLUGIN_ROOT", &text(bare.path())),
                ("HERDR_PLUGIN_STATE_DIR", &text(missing.path())),
            ],
        );
        let failed = sh_blocking(exec("startup"), failing, home.path().to_path_buf()).await;
        assert_ne!(failed.code, 0);
        assert_eq!(
            fs::read_link(missing.path().join("fleet.sh")).expect("link"),
            bare.path().join("plugin/fleet.sh")
        );
        // Through the state link, with no HERDR_PLUGIN_ROOT at all.
        let outside: Env = env
            .iter()
            .filter(|(k, _)| k != "HERDR_PLUGIN_ROOT")
            .cloned()
            .collect();
        let link_root = fs::canonicalize(plugin.path()).expect("root");
        assert!(link_root.join("bin/fleet-service").exists());
        std::os::unix::fs::symlink(&copy, state.path().join("through.sh")).expect("symlink");
        let through_state = temp_dir();
        let outside = with(
            &outside,
            &[("HERDR_PLUGIN_STATE_DIR", &text(through_state.path()))],
        );
        let through = sh_blocking(
            vec![
                text(&state.path().join("through.sh")),
                "startup".to_string(),
            ],
            outside,
            home.path().to_path_buf(),
        )
        .await;
        assert_eq!(through, ran(0, "", ""));
        assert_eq!(argv(&through_recorders[0]), ["activate"]);
        daemon.stop().await.expect("stop");
    });
}
