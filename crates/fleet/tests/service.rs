//! Port of `test/service.test.ts` plus the AC-10 cases (health check with
//! rollback, label override).
//!
//! The fake `launchctl` starts no process, so a thread (`Responder`) plays
//! the daemon: it serves `status` on `<data>/fleet.sock` while the fake's
//! `loaded` flag exists (its content is the pid), unless `no-socket` is set.
//! The fake's `bootstrap` creates the flag and `bootout` removes it. The
//! fake `systemctl` of the systemd cases shares these flags.

mod common;

use common::support::run;
use common::temp_dir;
use fleet::config::load::load_config_dir;
use fleet::config::schema::HarnessKind;
use fleet::daemon::shows::chief_rules;
use fleet::paths::LABEL;
use fleet::service::setup::{
    Definition, Manager, ServiceOptions, activate, detect, remove, render_plist, run_service,
    service_options, setup, starter_toml, update,
};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

const LAUNCHCTL: &str = r#"#!/bin/sh
d=$(dirname "$0")
printf '%s\n' "$*" >> "$d/launchctl.calls"
case "$1" in print|bootout) t=$2 ;; bootstrap) t=$3 ;; *) t= ;; esac
case "$t" in *.watchdog|*.watchdog.plist) l="$d/loaded-watchdog" ;; *) l="$d/loaded" ;; esac
case "$1" in
print)
	if [ -f "$d/fail-print" ]; then echo 'Bad request.' >&2; exit 1; fi
	[ -f "$l" ] || { echo 'Could not find service' >&2; exit 113; }
	printf 'gui/501/x = {\n\tstate = running\n\tpid = %s\n\t\tpid = 1\n}\n' "$(cat "$l")"
	;;
bootout)
	[ -f "$d/sticky" ] || rm -f "$l"
	if [ -f "$d/fail-bootout" ]; then echo 'Boot-out failed: 5: Input/output error' >&2; exit 5; fi
	;;
bootstrap)
	if [ -f "$d/fail-bootstrap" ]; then echo "bootstrap failed: 5: Input/output error" >&2; exit 5; fi
	if [ -f "$d/fail-bootstrap-after-load-for" ] && grep -Fq "$(cat "$d/fail-bootstrap-after-load-for")" "$3"; then
		printf 1 > "$l"
		: > "$d/sticky"
		: > "$d/fail-bootout"
		echo "bootstrap failed after registration" >&2
		exit 5
	fi
	if [ -f "$d/silent-for" ]; then
		if grep -Fq "$(cat "$d/silent-for")" "$3"; then : > "$d/no-socket"; else rm -f "$d/no-socket"; fi
	fi
	if [ -f "$d/fail-bootstrap-for" ] && grep -Fq "$(cat "$d/fail-bootstrap-for")" "$3"; then
		echo "bootstrap failed for the previous agent" >&2
		exit 5
	fi
	if [ -f "$d/bootstrap-pid" ]; then cat "$d/bootstrap-pid" > "$l"; else printf 1 > "$l"; fi
	if [ -f "$d/fail-bootout-after-bootstrap" ]; then
		: > "$d/sticky"
		: > "$d/fail-bootout"
	fi
	;;
*)
	if [ -f "$d/fail-$1" ]; then echo "$1 failed: 5: Input/output error" >&2; exit 5; fi
	;;
esac
"#;

const GIT: &str = "/usr/bin/git";

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn env_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn executable(dir: &Path, name: &str, body: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("mkdir");
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}")).expect("write");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new(GIT)
        .args(args)
        .current_dir(root)
        .status()
        .expect("git");
    assert!(status.success());
}

fn checkout(base: &Path, generation: &str, content: &str) -> PathBuf {
    let root = base
        .join("plugins")
        .join("github-installations")
        .join("fleet")
        .join(generation)
        .join("checkout");
    for dir in ["bin", "plugin", "skills/fleet", "node_modules/.pnpm/zod"] {
        fs::create_dir_all(root.join(dir)).expect("mkdir");
    }
    fs::write(root.join("bin/fleet-daemon"), content).expect("write");
    fs::write(root.join("plugin/fleet.sh"), content).expect("write");
    fs::write(root.join("skills/fleet/SKILL.md"), content).expect("write");
    fs::write(root.join("node_modules/.pnpm/zod/index.js"), content).expect("write");
    symlink(".pnpm/zod", root.join("node_modules/zod")).expect("symlink");
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(
        &root,
        &[
            "-c",
            "user.email=a@b.c",
            "-c",
            "user.name=a",
            "commit",
            "-qm",
            content,
        ],
    );
    root
}

fn commit(root: &Path) -> String {
    let output = Command::new(GIT)
        .args(["-C", &text(root), "rev-parse", "HEAD"])
        .output()
        .expect("git");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A thread that answers `status` like the daemon launchd would start.
struct Responder {
    stop: Arc<AtomicBool>,
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn spawn_responder(data_dir: PathBuf, tools: PathBuf) -> Responder {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    std::thread::spawn(move || {
        let socket = data_dir.join("fleet.sock");
        let mut listener: Option<UnixListener> = None;
        while !flag.load(Ordering::SeqCst) {
            let pid = fs::read_to_string(tools.join("loaded")).ok();
            let serving = pid.is_some() && !tools.join("no-socket").exists();
            if serving && listener.is_none() {
                let _ = fs::create_dir_all(&data_dir);
                if let Ok(bound) = UnixListener::bind(&socket) {
                    bound.set_nonblocking(true).expect("nonblocking");
                    listener = Some(bound);
                }
            } else if !serving && listener.is_some() {
                listener = None;
                let _ = fs::remove_file(&socket);
            }
            if let Some(bound) = &listener {
                while let Ok((mut stream, _)) = bound.accept() {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut chunk = [0u8; 256];
                    let _ = stream.read(&mut chunk);
                    let number: i64 = pid
                        .as_deref()
                        .and_then(|value| value.trim().parse().ok())
                        .unwrap_or(1);
                    let body = json!({"ok": true, "result": {"pid": number}});
                    let _ = writeln!(stream, "{body}");
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if listener.is_some() {
            let _ = fs::remove_file(&socket);
        }
    });
    Responder { stop }
}

struct Machine {
    root: TempDir,
    home: PathBuf,
    bin: PathBuf,
    tools: PathBuf,
    options: ServiceOptions,
    lines: Rc<RefCell<Vec<String>>>,
    plist: PathBuf,
    _responder: Responder,
}

fn machine(names: &[&str]) -> Machine {
    let root = temp_dir();
    let base = root.path().to_path_buf();
    let home = base.join("home");
    let bin = base.join("bin");
    let tools = base.join("tools");
    fs::create_dir(&home).expect("mkdir");
    fs::create_dir(&bin).expect("mkdir");
    for name in names {
        executable(&bin, name, "");
    }
    executable(&base.join("nodebin"), "node", "");
    let launchctl = executable(&tools, "launchctl", &LAUNCHCTL["#!/bin/sh\n".len()..]);
    let lines = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&lines);
    let data_dir = base.join("data");
    let options = ServiceOptions {
        home: home.clone(),
        uid: 501,
        env: env_of(&[("PATH", &text(&bin))]),
        root: PathBuf::from("/opt/fleet & co"),
        exec_path: text(&base.join("nodebin").join("node")),
        timezone: "Europe/Paris".to_string(),
        config_dir: home.join(".config").join("fleet"),
        data_dir: data_dir.clone(),
        manager: Manager::Launchd(text(&launchctl)),
        git: GIT.to_string(),
        state_dir: base.join("state"),
        system_dirs: vec![],
        settle_ms: 300,
        label: LABEL.to_string(),
        health_ms: 3000,
        out: Rc::new(move |line| sink.borrow_mut().push(line.to_string())),
    };
    let plist = home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist"));
    Machine {
        _responder: spawn_responder(data_dir, tools.clone()),
        root,
        home,
        bin,
        tools,
        options,
        lines,
        plist,
    }
}

fn default_machine() -> Machine {
    machine(&["herdr", "git", "claude"])
}

impl Machine {
    fn write_existing_plist(&self) {
        fs::create_dir_all(self.plist.parent().expect("plist directory")).expect("mkdir");
        let log = self.home.join("fleet.log");
        fs::write(
            &self.plist,
            render_plist(&Definition {
                label: &self.options.label,
                root: &self.options.root,
                working_dir: &self.options.data_dir,
                log: &log,
                env: &[],
            }),
        )
        .expect("write plist for the loaded agent");
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.tools.join("launchctl.calls"))
            .map(|text| text.trim().split('\n').map(str::to_string).collect())
            .unwrap_or_default()
    }

    fn flag(&self, name: &str, value: &str) {
        fs::write(self.tools.join(name), value).expect("flag");
    }

    fn unflag(&self, name: &str) {
        let _ = fs::remove_file(self.tools.join(name));
        if name == "loaded" {
            // The responder drops its socket within its 10 ms loop: a probe
            // before that connects, then reads a hang-up.
            let socket = self.options.data_dir.join("fleet.sock");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while socket.exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn lines(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }

    fn has_line(&self, line: &str) -> bool {
        self.lines.borrow().iter().any(|seen| seen == line)
    }
}

/// `serve(dataDir, reply)` of the TS test: a fixed `status` answer.
enum Reply {
    Pid(i64),
    Null,
    HangUp,
}

fn serve(data_dir: &Path, reply: Reply) {
    fs::create_dir_all(data_dir).expect("mkdir");
    let listener = UnixListener::bind(data_dir.join("fleet.sock")).expect("bind");
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut chunk = [0u8; 256];
            let _ = stream.read(&mut chunk);
            match &reply {
                Reply::HangUp => drop(stream),
                Reply::Null => {
                    let _ = writeln!(stream, "null");
                }
                Reply::Pid(pid) => {
                    let _ = writeln!(stream, "{}", json!({"ok": true, "result": {"pid": pid}}));
                }
            }
        }
    });
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read")
}

fn matches(pattern: &str, value: &str) -> bool {
    regex::Regex::new(pattern).expect("regex").is_match(value)
}

fn err_of<T: std::fmt::Debug>(result: Result<T, fleet::service::setup::ServiceError>) -> String {
    result.expect_err("expected a refusal").to_string()
}

fn daemon_of(root: &Path) -> String {
    text(&root.join("bin").join("fleet-daemon"))
}

// it: writes a starter config and agents on a fresh machine, then the plist, and bootstraps the agent
#[test]
fn writes_a_starter_config_and_agents_on_a_fresh_machine_then_the_plist_and_bootstraps_the_agent() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("setup");
        let config = load_config_dir(&m.options.config_dir).expect("config loads");
        assert_eq!(config.timezone, "Europe/Paris");
        assert_eq!(
            config.binaries.node.as_deref(),
            Some(m.options.exec_path.as_str())
        );
        assert_eq!(config.binaries.herdr, Some(text(&m.bin.join("herdr"))));
        assert_eq!(config.binaries.git, text(&m.bin.join("git")));
        assert_eq!(config.binaries.claude, Some(text(&m.bin.join("claude"))));
        assert_eq!(config.binaries.gh, None);
        let mut names: Vec<&str> = config
            .agents
            .iter()
            .map(|agent| agent.name.as_str())
            .collect();
        names.sort();
        assert_eq!(names, ["chief-of-staff", "pr-shepherd"]);
        let harness_of = |name: &str| {
            config
                .agents
                .iter()
                .find(|agent| agent.name == name)
                .expect("agent")
                .harness
                .clone()
        };
        let with_tools = |tools: Vec<String>| {
            let mut args: Vec<String> = [
                "--effort",
                "medium",
                "--permission-mode",
                "default",
                "--allowedTools",
            ]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
            args.extend(tools);
            Some(args)
        };
        let allow_of = |name: &str| {
            config
                .agents
                .iter()
                .find(|agent| agent.name == name)
                .expect("agent")
                .allow
                .clone()
        };
        assert_eq!(allow_of("chief-of-staff"), chief_rules());
        assert_eq!(allow_of("pr-shepherd"), ["Bash(fleet:*)"]);
        let chief = harness_of("chief-of-staff");
        assert_eq!(chief.kind, HarnessKind::Claude);
        assert_eq!(chief.model.as_deref(), Some("sonnet"));
        assert_eq!(chief.args, with_tools(chief_rules()));
        let tools = chief.args.expect("args");
        for command in [
            "context",
            "approve",
            "answer-question",
            "settle",
            "escalate",
            "topo",
        ] {
            assert!(
                tools.contains(&format!("Bash(fleet {command}:*)")),
                "{command}"
            );
        }
        assert!(!tools.contains(&"Bash(fleet:*)".to_string()));
        for tool in [
            "mcp__claude_ai_Linear__get_issue",
            "mcp__linear__list_comments",
            "Bash(gh pr view:*)",
            "Bash(gh pr diff:*)",
            "Bash(gh issue view:*)",
        ] {
            assert!(tools.contains(&tool.to_string()), "{tool}");
        }
        assert!(
            tools
                .iter()
                .filter(|tool| tool.starts_with("Bash(gh "))
                .all(|tool| tool.ends_with(" view:*)")
                    || tool.ends_with(" diff:*)")
                    || tool.ends_with(" checks:*)"))
        );
        assert!(
            tools
                .iter()
                .filter(|tool| tool.starts_with("mcp__"))
                .all(|tool| ["get_", "list_"].iter().any(|read| tool
                    .rsplit("__")
                    .next()
                    .unwrap()
                    .starts_with(read)))
        );
        assert_eq!(
            harness_of("pr-shepherd").args,
            with_tools(vec!["Bash(fleet:*)".to_string()])
        );
        assert!(read(&m.options.config_dir.join("fleet.toml")).contains("# [host]"));
        assert_eq!(
            m.calls(),
            [
                format!("print gui/501/{LABEL}"),
                format!("bootstrap gui/501 {}", m.plist.display()),
                format!("print gui/501/{LABEL}"),
            ]
        );
        assert!(m.home.join("Library/Logs/fleet").exists());
        let plist = read(&m.plist);
        let log = text(&m.home.join("Library/Logs/fleet/daemon.log"));
        let path_dirs = [text(&m.root.path().join("nodebin")), text(&m.bin)];
        for part in [
            "<key>ProgramArguments</key>\n  <array>\n    <string>/opt/fleet &amp; co/bin/fleet-daemon</string>\n  </array>".to_string(),
            format!(
                "<key>WorkingDirectory</key><string>{}</string>",
                text(&m.options.data_dir)
            ),
            format!(
                "<key>PATH</key><string>{}:/usr/bin:/bin:/usr/sbin:/sbin</string>",
                path_dirs.join(":")
            ),
            "<key>ProcessType</key><string>Interactive</string>".to_string(),
            "<key>RunAtLoad</key><true/>".to_string(),
            "<key>KeepAlive</key><true/>".to_string(),
            "<key>ExitTimeOut</key><integer>20</integer>".to_string(),
            format!("<key>StandardOutPath</key><string>{log}</string>"),
            format!("<key>StandardErrorPath</key><string>{log}</string>"),
        ] {
            assert!(plist.contains(&part), "{part}\n{plist}");
        }
        for (name, path) in [
            ("FLEET_CONFIG_DIR", &m.options.config_dir),
            ("FLEET_DATA_DIR", &m.options.data_dir),
        ] {
            let binding = format!("<key>{name}</key><string>{}</string>", path.display());
            assert!(plist.contains(&binding), "{binding}");
        }
        if Path::new("/usr/bin/plutil").exists() {
            let status = Command::new("/usr/bin/plutil")
                .args(["-lint", &text(&m.plist)])
                .status()
                .expect("plutil");
            assert!(status.success());
        }
        assert_eq!(
            m.lines().last().expect("line"),
            &format!("fleet setup: {LABEL} started; log {log}")
        );
    });
}

// it: passes FLEET_CONFIG_DIR and FLEET_DATA_DIR to the agent when they are set
#[test]
fn passes_fleet_config_dir_and_fleet_data_dir_to_the_agent_when_they_are_set() {
    run(async {
        let mut m = default_machine();
        m.options
            .env
            .insert("FLEET_CONFIG_DIR".into(), text(&m.options.config_dir));
        m.options
            .env
            .insert("FLEET_DATA_DIR".into(), text(&m.options.data_dir));
        setup(&m.options).await.expect("setup");
        let plist = read(&m.plist);
        assert!(plist.contains(&format!(
            "<key>FLEET_CONFIG_DIR</key><string>{}</string>",
            m.options.config_dir.display()
        )));
        assert!(plist.contains(&format!(
            "<key>FLEET_DATA_DIR</key><string>{}</string>",
            m.options.data_dir.display()
        )));
    });
}

// it: keeps an existing config and agent file byte for byte, and writes no agent while one exists
#[test]
fn keeps_an_existing_config_and_agent_file_byte_for_byte_and_writes_no_agent_while_one_exists() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("setup");
        let toml = m.options.config_dir.join("fleet.toml");
        let custom = format!("{}# mine\n", read(&toml));
        fs::write(&toml, &custom).expect("write");
        let shepherd = m.options.config_dir.join("agents/pr-shepherd.md");
        let chief = m.options.config_dir.join("agents/chief-of-staff.md");
        let kept = read(&chief);
        fs::remove_file(&shepherd).expect("rm");
        m.flag("loaded", "4242");
        let before = m.calls().len();
        setup(&m.options).await.expect("setup again");
        assert_eq!(read(&toml), custom);
        assert_eq!(read(&chief), kept);
        assert!(!shepherd.exists());
        assert_eq!(
            m.calls()[before..],
            [
                format!("print gui/501/{LABEL}"),
                format!("bootout gui/501/{LABEL}"),
                format!("print gui/501/{LABEL}"),
                format!("bootstrap gui/501 {}", m.plist.display()),
                format!("print gui/501/{LABEL}"),
            ]
        );
    });
}

// it: writes the starter agents when agents/ holds only a folder named like a Markdown file
#[test]
fn writes_the_starter_agents_when_agents_holds_only_a_folder_named_like_a_markdown_file() {
    run(async {
        let m = default_machine();
        fs::create_dir_all(m.options.config_dir.join("agents/old.md")).expect("mkdir");
        fs::write(m.options.config_dir.join("agents/.draft.md"), "x").expect("write");
        setup(&m.options).await.expect("setup");
        assert!(
            m.options
                .config_dir
                .join("agents/chief-of-staff.md")
                .is_file()
        );
        assert!(m.options.config_dir.join("agents/pr-shepherd.md").is_file());
    });
}

// it: writes no agent without claude and says so
#[test]
fn writes_no_agent_without_claude_and_says_so() {
    run(async {
        let m = machine(&["herdr"]);
        setup(&m.options).await.expect("setup");
        assert!(!m.options.config_dir.join("agents").exists());
        assert!(m.has_line("no agent files written (claude not found)"));
    });
}

// it: takes herdr from HERDR_BIN_PATH first, and refuses before any write when herdr cannot be found
#[test]
fn takes_herdr_from_herdr_bin_path_first_and_refuses_before_any_write_when_herdr_cannot_be_found() {
    run(async {
        let m = machine(&["claude"]);
        assert_eq!(
            err_of(setup(&m.options).await),
            "fleet setup: cannot find herdr or hc; set [binaries] herdr or hc by hand"
        );
        assert!(!m.options.config_dir.exists());
        assert!(!m.plist.exists());
        let herdr = executable(&m.root.path().join("elsewhere"), "herdr", "");
        let mut options = m.options.clone();
        options.env.insert("HERDR_BIN_PATH".into(), text(&herdr));
        let found = detect(&options).expect("detect");
        let herdr_entry = found
            .iter()
            .find(|(name, _)| name == "herdr")
            .expect("herdr");
        assert_eq!(herdr_entry.1, text(&herdr));
    });
}

#[test]
fn sets_up_without_node_when_fnm_only_has_a_per_shell_install() {
    run(async {
        let m = machine(&["hc", "git"]);
        let shell = m.root.path().join("fnm_multishells/1_2/bin");
        executable(&shell, "claude", "");
        let node = executable(&shell, "node", "");
        let mut options = m.options.clone();
        options.env = env_of(&[
            ("PATH", &format!("{}:{}", shell.display(), m.bin.display())),
            ("FNM_DIR", &text(&m.root.path().join("nofnm"))),
        ]);
        options.exec_path = text(&node);
        setup(&options).await.expect("setup without stable node");
        let config = load_config_dir(&options.config_dir).expect("config loads");
        assert_eq!(config.runtime, fleet::config::schema::Runtime::Hc);
        assert_eq!(config.binaries.claude, None);
        assert_eq!(config.binaries.node, None);
        assert!(!read(&m.plist).contains("fnm_multishells"));
    });
}

#[test]
fn keeps_the_installed_node_on_launchd_path_when_setup_no_longer_finds_it() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("first setup");
        let mut options = m.options.clone();
        options.exec_path.clear();
        let node_path = m.root.path().join("nodebin");
        let configured = options.config_dir.join("fleet.toml");
        let contents = read(&configured).replace(&m.options.exec_path, "/missing/node");
        fs::write(&configured, contents).expect("write legacy configuration");
        m.flag("loaded", "4242");
        setup(&options).await.expect("setup with existing service");
        assert!(
            read(&m.plist).contains(&format!("<key>PATH</key><string>{}:", node_path.display()))
        );
    });
}

#[test]
fn keeps_configured_node_on_launchd_path_when_rebuilding_the_plist() {
    run(async {
        let m = default_machine();
        let binaries = detect(&m.options).expect("legacy binaries");
        fs::create_dir_all(&m.options.config_dir).expect("config directory");
        fs::write(
            m.options.config_dir.join("fleet.toml"),
            starter_toml(&m.options.timezone, &binaries, &m.options.env),
        )
        .expect("existing configuration");
        assert!(!m.plist.exists());
        let mut options = m.options.clone();
        options.exec_path.clear();

        setup(&options).await.expect("setup without previous plist");

        let node_dir = m.root.path().join("nodebin");
        assert!(
            read(&m.plist).contains(&format!("<key>PATH</key><string>{}:", node_dir.display()))
        );
    });
}

#[test]
fn keeps_configured_node_on_launchd_path_when_the_shell_finds_a_different_node() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("first setup");
        let mut options = m.options.clone();
        let shell_node = executable(&m.root.path().join("other-node"), "node", "");
        options.exec_path = text(&shell_node);
        m.flag("loaded", "4242");

        setup(&options).await.expect("update existing service");

        let node_dir = m.root.path().join("nodebin");
        assert!(
            read(&m.plist).contains(&format!("<key>PATH</key><string>{}:", node_dir.display()))
        );
    });
}

// it: maps a node inside fnm to fnm's default alias
#[test]
fn maps_a_node_inside_fnm_to_fnm_s_default_alias() {
    let m = default_machine();
    let fnm = m.root.path().join("fnm");
    let node = executable(&fnm.join("aliases/default/bin"), "node", "");
    let mut options = m.options.clone();
    options.env.insert("FNM_DIR".into(), text(&fnm));
    options.exec_path = "/x/fnm_multishells/123_456/bin/node".to_string();
    let node_of = |options: &ServiceOptions| {
        detect(options)
            .expect("detect")
            .into_iter()
            .find(|(name, _)| name == "node")
            .expect("node")
            .1
    };
    assert_eq!(node_of(&options), text(&node));
    options.exec_path = "/usr/local/bin/node".to_string();
    assert_eq!(node_of(&options), "/usr/local/bin/node");
}

// it: refuses when a daemon outside launchd serves the socket, and proceeds when it is the agent's
#[test]
fn refuses_when_a_daemon_outside_launchd_serves_the_socket_and_proceeds_when_it_is_the_agent_s() {
    run(async {
        let m = default_machine();
        serve(&m.options.data_dir, Reply::Pid(4242));
        assert_eq!(
            err_of(setup(&m.options).await),
            format!(
                "fleet setup: a fleet daemon outside launchd already serves {} (pid 4242); stop it first",
                m.options.data_dir.join("fleet.sock").display()
            )
        );
        assert!(!m.options.config_dir.exists());
        m.flag("loaded", "4243");
        assert!(err_of(setup(&m.options).await).contains("(pid 4242)"));
        m.write_existing_plist();
        m.flag("loaded", "4242");
        m.flag("bootstrap-pid", "4242");
        setup(&m.options).await.expect("setup");
        let calls = m.calls();
        assert_eq!(
            calls[calls.len() - 4..],
            [
                format!("bootout gui/501/{LABEL}"),
                format!("print gui/501/{LABEL}"),
                format!("bootstrap gui/501 {}", m.plist.display()),
                format!("print gui/501/{LABEL}"),
            ]
        );
    });
}

// it: refuses when it cannot tell what serves the socket, or the answer has no pid
#[test]
fn refuses_when_it_cannot_tell_what_serves_the_socket_or_the_answer_has_no_pid() {
    run(async {
        let m = default_machine();
        serve(&m.options.data_dir, Reply::HangUp);
        assert!(matches(
            r"^fleet setup: cannot tell whether a daemon serves .*fleet\.sock: ",
            &err_of(setup(&m.options).await)
        ));
        let n = default_machine();
        serve(&n.options.data_dir, Reply::Null);
        assert!(matches(
            r"^fleet setup: .*fleet\.sock answered status without a pid$",
            &err_of(setup(&n.options).await)
        ));
        assert!(!n.options.config_dir.exists());
    });
}

// it: stops on a bootstrap failure, on a bootout failure that leaves the agent loaded, and on an agent still loaded after the wait
#[test]
fn stops_on_a_bootstrap_failure_on_a_bootout_failure_that_leaves_the_agent_loaded_and_on_an_agent_still_loaded_after_the_wait()
 {
    run(async {
        let m = default_machine();
        m.flag("fail-bootstrap", "");
        assert!(matches(
            r"(?s)^fleet setup: launchctl bootstrap: .*bootstrap failed: 5: Input/output error",
            &err_of(setup(&m.options).await)
        ));
        assert!(!m.lines().iter().any(|line| line.contains("started")));
        m.unflag("fail-bootstrap");
        m.write_existing_plist();
        let previous = read(&m.plist);
        m.flag("loaded", "1");
        m.flag("sticky", "");
        m.flag("fail-bootout", "");
        assert!(matches(
            r"(?s)^fleet setup: launchctl bootout: .*Boot-out failed",
            &err_of(setup(&m.options).await)
        ));
        assert_eq!(read(&m.plist), previous);
        m.unflag("fail-bootout");
        assert_eq!(
            err_of(setup(&m.options).await),
            format!("fleet setup: gui/501/{LABEL} is still loaded 300 ms after bootout")
        );
    });
}

#[test]
fn restores_the_previous_plist_without_bootstrapping_when_bootout_fails() {
    run(async {
        let mut m = default_machine();
        setup(&m.options).await.expect("first setup");
        let previous = read(&m.plist);
        let before = m.calls().len();
        m.options.root = PathBuf::from("/opt/replacement");
        m.flag("sticky", "");
        m.flag("fail-bootout", "");

        let message = err_of(setup(&m.options).await);

        assert!(message.contains("Boot-out failed"), "{message}");
        assert_eq!(read(&m.plist), previous);
        assert!(
            m.calls()[before..]
                .iter()
                .all(|call| !call.starts_with("bootstrap"))
        );
    });
}

// it: goes on when bootout fails but the agent is gone, and stops on a print failure that is not a missing service
#[test]
fn goes_on_when_bootout_fails_but_the_agent_is_gone_and_stops_on_a_print_failure_that_is_not_a_missing_service()
 {
    run(async {
        let m = default_machine();
        m.write_existing_plist();
        m.flag("loaded", "1");
        m.flag("fail-bootout", "");
        setup(&m.options).await.expect("setup");
        assert!(m.calls().ends_with(&[
            format!("bootstrap gui/501 {}", m.plist.display()),
            format!("print gui/501/{LABEL}"),
        ]));
        assert!(m.has_line(&format!("stopped gui/501/{LABEL}")));
        m.flag("fail-print", "");
        assert!(matches(
            r"(?s)^fleet setup: launchctl print: .*Bad request",
            &err_of(setup(&m.options).await)
        ));
        assert!(err_of(remove(&m.options).await).contains("launchctl print"));
        assert!(m.plist.exists());
    });
}

// it: refuses a config that does not load, and a configured node below 24.10 or that does not run, before the plist
#[test]
fn refuses_a_config_that_does_not_load_and_a_configured_node_below_24_10_or_that_does_not_run_before_the_plist()
 {
    // not ported: the node version and run checks; the daemon is a native
    // binary and nothing runs `[binaries] node`, so `setup` no longer checks it.
    run(async {
        let m = default_machine();
        fs::create_dir_all(&m.options.config_dir).expect("mkdir");
        fs::write(
            m.options.config_dir.join("fleet.toml"),
            "timezone = \"Nowhere/City\"\n",
        )
        .expect("write");
        assert!(matches(
            r"^fleet setup: the configuration does not load: fleet\.toml: [^\n]+$",
            &err_of(setup(&m.options).await)
        ));
        assert!(!m.plist.exists());
        assert_eq!(m.calls(), [format!("print gui/501/{LABEL}")]);
    });
}

// it: removes a loaded agent and its plist, and a missing one is not an error
#[test]
fn removes_a_loaded_agent_and_its_plist_and_a_missing_one_is_not_an_error() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("setup");
        m.flag("loaded", "7");
        remove(&m.options).await.expect("remove");
        assert!(!m.plist.exists());
        let calls = m.calls();
        assert_eq!(
            calls[calls.len() - 3..],
            [
                format!("print gui/501/{LABEL}"),
                format!("bootout gui/501/{LABEL}"),
                format!("print gui/501/{LABEL}"),
            ]
        );
        remove(&m.options).await.expect("remove again");
        assert_eq!(
            m.calls().last().expect("call"),
            &format!("print gui/501/{LABEL}")
        );
        assert_eq!(
            m.lines().last().expect("line"),
            &format!("fleet setup: {LABEL} removed")
        );
    });
}

// it: reports a plist removal error without claiming the service was removed
#[test]
fn removing_a_service_reports_plist_unlink_errors() {
    run(async {
        let m = default_machine();
        fs::create_dir_all(&m.plist).expect("directory at the plist path");

        let error = err_of(remove(&m.options).await);

        assert!(error.contains("cannot remove"), "{error}");
        assert!(error.contains(&m.plist.display().to_string()), "{error}");
        assert!(m.plist.is_dir());
        assert!(!m.lines().iter().any(|line| line.ends_with(" removed")));
    });
}

// it: copies an installed root into a snapshot on its commit, links current, the tab bar and the skills, and restarts only a plist elsewhere or an unloaded agent
#[test]
fn copies_an_installed_root_into_a_snapshot_on_its_commit_links_current_the_tab_bar_and_the_skills_and_restarts_only_a_plist_elsewhere_or_an_unloaded_agent()
 {
    run(async {
        let m = default_machine();
        fs::create_dir(m.home.join(".claude")).expect("mkdir");
        let apps = m.options.data_dir.join("app");
        let first = checkout(m.root.path(), "1-0", "v1");
        let mut options = m.options.clone();
        options.root = first.clone();
        activate(&options, false).await.expect("activate");
        let sha = commit(&first);
        assert!(m.calls().is_empty());
        assert_eq!(read(&apps.join(&sha).join("bin/fleet-daemon")), "v1");
        assert!(!apps.join(&sha).join(".git").exists());
        assert_eq!(
            fs::read_link(apps.join(&sha).join("node_modules/zod")).expect("link"),
            Path::new(".pnpm/zod")
        );
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&sha)
        );
        assert_eq!(
            fs::read_link(m.options.state_dir.join("fleet.sh")).expect("link"),
            apps.join("current/plugin/fleet.sh")
        );
        assert_eq!(
            fs::read_link(m.home.join(".claude/skills/fleet")).expect("link"),
            apps.join("current/skills/fleet")
        );
        assert!(!m.home.join(".pi").exists());

        activate(&options, true).await.expect("activate forced");
        let plist = read(&m.plist);
        assert!(plist.contains(&format!("<string>{}</string>", daemon_of(&apps.join(&sha)))));
        assert!(!plist.contains("current"));
        let before = m.calls().len();
        activate(&options, false).await.expect("activate");
        assert_eq!(m.calls()[before..], [format!("print gui/501/{LABEL}")]);
        m.unflag("loaded");
        activate(&options, false).await.expect("activate unloaded");
        assert!(m.calls().ends_with(&[
            format!("bootstrap gui/501 {}", m.plist.display()),
            format!("print gui/501/{LABEL}"),
        ]));

        fs::create_dir(apps.join(".tmp-99999999")).expect("mkdir");
        let parent = std::os::unix::process::parent_id();
        fs::create_dir(apps.join(format!(".tmp-{parent}"))).expect("mkdir");
        let second = checkout(m.root.path(), "2-0", "v2");
        let mut options = m.options.clone();
        options.root = second.clone();
        activate(&options, false).await.expect("activate second");
        let third = checkout(m.root.path(), "3-0", "v3");
        options.root = third.clone();
        activate(&options, false).await.expect("activate third");
        let mut listed: Vec<String> = fs::read_dir(&apps)
            .expect("readdir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        listed.sort();
        let mut expected = vec![
            format!(".tmp-{parent}"),
            commit(&second),
            commit(&third),
            "current".to_string(),
        ];
        expected.sort();
        assert_eq!(listed, expected);
        assert!(read(&m.plist).contains(&format!(
            "<string>{}</string>",
            daemon_of(&apps.join(commit(&third)))
        )));
        assert!(m.has_line(&format!("removed {}", apps.join(&sha).display())));
        assert!(m.has_line(&format!("removed {}", apps.join(".tmp-99999999").display())));
    });
}

// it: puts back what the copy of a commit has lost, and touches nothing else in it
#[test]
fn puts_back_what_the_copy_of_a_commit_has_lost_and_touches_nothing_else_in_it() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = checkout(m.root.path(), "1-0", "v1");
        let daemon = options.root.join("bin/fleet-daemon");
        fs::set_permissions(&daemon, fs::Permissions::from_mode(0o755)).expect("chmod");
        activate(&options, false).await.expect("activate");
        let apps = m.options.data_dir.join("app");
        let copy = apps.join(commit(&options.root));
        fs::write(copy.join("plugin/fleet.sh"), "changed").expect("write");
        fs::write(copy.join("bin/more"), "more").expect("write");
        fs::remove_file(copy.join("bin/fleet-daemon")).expect("lose a file");
        fs::remove_file(copy.join("node_modules/zod")).expect("lose a link");
        fs::remove_dir_all(copy.join("skills")).expect("lose a folder");

        activate(&options, false).await.expect("activate again");

        assert_eq!(read(&copy.join("bin/fleet-daemon")), "v1");
        let mode = fs::metadata(copy.join("bin/fleet-daemon"))
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(
            fs::read_link(copy.join("node_modules/zod")).expect("link"),
            Path::new(".pnpm/zod")
        );
        assert_eq!(read(&copy.join("skills/fleet/SKILL.md")), "v1");
        assert_eq!(read(&copy.join("plugin/fleet.sh")), "changed");
        assert_eq!(read(&copy.join("bin/more")), "more");
        assert!(!copy.join(".git").exists());
        assert_eq!(fs::read_dir(&apps).expect("readdir").count(), 2);
        for lost in ["bin/fleet-daemon", "node_modules/zod", "skills"] {
            assert!(
                m.has_line(&format!("put back {}", copy.join(lost).display())),
                "{lost}"
            );
        }

        let said = m.lines().len();
        activate(&options, false)
            .await
            .expect("activate a whole copy");
        assert!(
            !m.lines()[said..]
                .iter()
                .any(|line| line.starts_with("put back"))
        );

        fs::remove_file(copy.join("node_modules/zod")).expect("lose a link");
        fs::create_dir(copy.join("node_modules/zod")).expect("mkdir");
        activate(&options, false)
            .await
            .expect("activate beside a folder");
        assert_eq!(
            fs::read_dir(copy.join("node_modules/zod"))
                .expect("readdir")
                .count(),
            0
        );

        fs::remove_file(copy.join("bin/fleet-daemon")).expect("lose a file");
        fs::set_permissions(copy.join("bin"), fs::Permissions::from_mode(0o555)).expect("chmod");
        let refused = err_of(activate(&options, false).await);
        fs::set_permissions(copy.join("bin"), fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(refused.contains("rename"), "{refused}");
        assert_eq!(fs::read_dir(&apps).expect("readdir").count(), 2);
    });
}

// it: uses a linked root as it is, with no copy and no restart while the agent runs it
#[test]
fn uses_a_linked_root_as_it_is_with_no_copy_and_no_restart_while_the_agent_runs_it() {
    run(async {
        let m = default_machine();
        activate(&m.options, true).await.expect("activate");
        let before = m.calls().len();
        activate(&m.options, false).await.expect("activate again");
        assert_eq!(m.calls()[before..], [format!("print gui/501/{LABEL}")]);
        assert!(!m.options.data_dir.join("app").exists());
        assert_eq!(
            fs::read_link(m.options.state_dir.join("fleet.sh")).expect("link"),
            Path::new("/opt/fleet & co/plugin/fleet.sh")
        );
        assert!(read(&m.plist).contains("<string>/opt/fleet &amp; co/bin/fleet-daemon</string>"));
    });
}

// it: takes an installed root from HERDR_PLUGIN_ROOT, and refuses a root whose commit it cannot read
#[test]
fn takes_an_installed_root_from_herdr_plugin_root_and_refuses_a_root_whose_commit_it_cannot_read() {
    run(async {
        let m = default_machine();
        let root = temp_dir();
        let mut options = m.options.clone();
        options.root = root.path().to_path_buf();
        options.env.insert(
            "HERDR_PLUGIN_ROOT".into(),
            "/x/plugins/github-installations/fleet/1-0/checkout".into(),
        );
        let message = err_of(activate(&options, false).await);
        assert!(
            message.starts_with(&format!(
                "fleet activate: cannot read the commit of {}: ",
                root.path().display()
            )),
            "{message}"
        );
        assert!(!m.options.data_dir.join(".activate.lock").exists());
    });
}

// it: waits for no other live activation, and takes over a dead one's lock
#[test]
fn waits_for_no_other_live_activation_and_takes_over_a_dead_one_s_lock() {
    run(async {
        let m = default_machine();
        let lock = m.options.data_dir.join(".activate.lock");
        let parent = std::os::unix::process::parent_id();
        fs::create_dir_all(&m.options.data_dir).expect("mkdir");
        fs::write(&lock, format!("{parent}\n")).expect("write");
        assert_eq!(
            err_of(activate(&m.options, false).await),
            format!("fleet activate: another activation runs (pid {parent})")
        );
        fs::write(&lock, "99999999\n").expect("write");
        activate(&m.options, false).await.expect("activate");
        assert!(!lock.exists());
        fs::write(&lock, format!("{parent}\n")).expect("write");
        let old = SystemTime::now() - Duration::from_secs(11 * 60);
        fs::OpenOptions::new()
            .write(true)
            .open(&lock)
            .expect("open")
            .set_modified(old)
            .expect("set mtime");
        activate(&m.options, false).await.expect("activate stale");
        assert_eq!(
            fs::read_dir(&m.options.data_dir).expect("readdir").count(),
            0
        );
    });
}

// it: activates a snapshot it runs from as that snapshot, keeping it and current
#[test]
fn activates_a_snapshot_it_runs_from_as_that_snapshot_keeping_it_and_current() {
    run(async {
        let m = default_machine();
        let apps = m.options.data_dir.join("app");
        let first = checkout(m.root.path(), "1-0", "v1");
        let mut options = m.options.clone();
        options.root = first.clone();
        activate(&options, true).await.expect("activate");
        let sha = commit(&first);
        let own = fs::canonicalize(&apps).expect("real").join(&sha);
        fs::create_dir(apps.join(".tmp-99999999-current")).expect("mkdir");
        options.root = own;
        activate(&options, true).await.expect("activate snapshot");
        let mut listed: Vec<String> = fs::read_dir(&apps)
            .expect("readdir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        listed.sort();
        let mut expected = vec![sha.clone(), "current".to_string()];
        expected.sort();
        assert_eq!(listed, expected);
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&sha)
        );
        assert_eq!(
            fs::read_link(m.options.state_dir.join("fleet.sh")).expect("link"),
            apps.join("current/plugin/fleet.sh")
        );
        assert!(
            read(&m.plist).contains(&format!("<string>{}</string>", daemon_of(&apps.join(&sha))))
        );
    });
}

// it: replaces only a skill link that points at a fleet skill, in the homes of the config
#[test]
fn replaces_only_a_skill_link_that_points_at_a_fleet_skill_in_the_homes_of_the_config() {
    run(async {
        let m = default_machine();
        let claude = m.root.path().join("claude-home");
        let pi = m.home.join(".pi/agent");
        fs::create_dir_all(claude.join("skills/fleet")).expect("mkdir");
        fs::create_dir_all(pi.join("skills")).expect("mkdir");
        fs::create_dir_all(&m.options.config_dir).expect("mkdir");
        fs::write(
            m.options.config_dir.join("fleet.toml"),
            format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\n[homes]\nclaude = \"{}\"\n",
                m.options.exec_path,
                m.bin.join("herdr").display(),
                claude.display()
            ),
        )
        .expect("write");
        symlink("/elsewhere/other", pi.join("skills/fleet")).expect("symlink");
        activate(&m.options, false).await.expect("activate");
        assert_eq!(
            m.lines(),
            [
                format!(
                    "left {}: not a fleet skill link",
                    claude.join("skills/fleet").display()
                ),
                format!(
                    "left {}: not a fleet skill link",
                    pi.join("skills/fleet").display()
                ),
            ]
        );
        fs::remove_file(pi.join("skills/fleet")).expect("rm");
        symlink("/old/fleet/skills/fleet", pi.join("skills/fleet")).expect("symlink");
        activate(&m.options, false).await.expect("activate again");
        assert_eq!(
            fs::read_link(pi.join("skills/fleet")).expect("link"),
            Path::new("/opt/fleet & co/skills/fleet")
        );
        assert_eq!(
            m.lines().last().expect("line"),
            &format!("linked {}", pi.join("skills/fleet").display())
        );
    });
}

// it: refuses a linked root but not a snapshot, updates through herdr and activates the root herdr lists, and stops on a failed update or a list without fleet
#[test]
fn refuses_a_linked_root_but_not_a_snapshot_updates_through_herdr_and_activates_the_root_herdr_lists_and_stops_on_a_failed_update_or_a_list_without_fleet()
 {
    run(async {
        let m = default_machine();
        assert_eq!(
            err_of(update(&m.options).await),
            "fleet update: the plugin is linked from /opt/fleet & co; pull that checkout, build it with sh plugin/fleet.sh build, then run fleet: restart"
        );
        let listed = m.root.path().join("list.json");
        let herdr = executable(
            &m.root.path().join("fake"),
            "herdr",
            &format!(
                "printf '%s\\n' \"$*\" >> \"$0.calls\"\ncase \"$2\" in\nupdate) [ ! -f \"$0.fail\" ] || {{ echo boom >&2; exit 1; }}; echo \"fleet updated\" ;;\nlist) cat \"{}\" ;;\nesac\n",
                listed.display()
            ),
        );
        // The listed root carries the binary `update` runs.
        let plugin = m.root.path().join("plugin-root");
        fs::create_dir_all(plugin.join("bin")).expect("mkdir");
        fs::copy(
            env!("CARGO_BIN_EXE_fleet-service"),
            plugin.join("bin/fleet-service"),
        )
        .expect("copy service");
        let root = text(&plugin);
        fs::write(
            &listed,
            json!({"result": {"plugins": [{"plugin_id": "fleet", "plugin_root": root}]}})
                .to_string(),
        )
        .expect("write");
        let mut options = m.options.clone();
        options.root = PathBuf::from("/x/plugins/github-installations/fleet/1-0/checkout");
        options.env = env_of(&[
            ("PATH", "/usr/bin:/bin"),
            ("HOME", &text(&m.home)),
            ("FLEET_CONFIG_DIR", &text(&m.options.config_dir)),
            ("FLEET_DATA_DIR", &text(&m.options.data_dir)),
            ("HERDR_PLUGIN_STATE_DIR", &text(&m.options.state_dir)),
            ("HERDR_BIN_PATH", &text(&herdr)),
        ]);
        update(&options).await.expect("update");
        assert_eq!(
            read(&PathBuf::from(format!("{}.calls", herdr.display()))),
            "plugin update fleet --yes\nplugin list --plugin fleet --json\n"
        );
        assert_eq!(
            m.lines(),
            [
                "fleet updated".to_string(),
                format!("fleet update: {root} is active")
            ]
        );
        assert_eq!(
            fs::read_link(m.options.state_dir.join("fleet.sh")).expect("link"),
            fs::canonicalize(&plugin)
                .expect("real")
                .join("plugin/fleet.sh")
        );
        fs::write(&listed, json!({"result": {"plugins": []}}).to_string()).expect("write");
        assert_eq!(
            err_of(update(&options).await),
            "fleet update: herdr lists no fleet plugin"
        );
        fs::write(format!("{}.fail", herdr.display()), "").expect("write");
        assert!(matches(
            r"(?s)^fleet update: herdr plugin update: .*boom",
            &err_of(update(&options).await)
        ));
        let own = m.options.data_dir.join("app").join("a".repeat(40));
        fs::create_dir_all(&own).expect("mkdir");
        let mut snapshot = options.clone();
        snapshot.root = fs::canonicalize(&own).expect("real");
        assert!(matches(
            r"(?s)^fleet update: herdr plugin update: .*boom",
            &err_of(update(&snapshot).await)
        ));
    });
}

// it: quotes TOML strings and writes [homes] only from absolute home variables
#[test]
fn quotes_toml_strings_and_writes_homes_only_from_absolute_home_variables() {
    let binaries = vec![
        ("node".to_string(), "/a \"b\"/node".to_string()),
        ("herdr".to_string(), "/h\\r".to_string()),
    ];
    let toml = starter_toml(
        "Europe/Paris",
        &binaries,
        &env_of(&[
            ("CLAUDE_CONFIG_DIR", "/homes/claude"),
            ("CODEX_HOME", "relative"),
            ("PI_CODING_AGENT_DIR", "/homes/pi"),
        ]),
    );
    assert!(toml.contains("node = \"/a \\\"b\\\"/node\""));
    assert!(toml.contains("herdr = \"/h\\\\r\""));
    assert!(toml.contains("[homes]\nclaude = \"/homes/claude\"\npi = \"/homes/pi\"\n"));
    assert!(!toml.contains("codex ="));
    let plain = starter_toml(
        "UTC",
        &[("node".into(), "/n".into()), ("herdr".into(), "/h".into())],
        &HashMap::new(),
    );
    assert!(!plain.contains("[homes]"));
}

// it: escapes XML in every plist string
#[test]
fn escapes_xml_in_every_plist_string() {
    let env = vec![("A".to_string(), "<b>".to_string())];
    let plist = render_plist(&Definition {
        label: "l<'>",
        root: Path::new("/r\""),
        working_dir: Path::new("/d'w"),
        log: Path::new("/l&"),
        env: &env,
    });
    assert!(plist.contains("<string>l&lt;&apos;&gt;</string>"));
    assert!(plist.contains("<string>/r&quot;/bin/fleet-daemon</string>"));
    assert!(plist.contains("<key>WorkingDirectory</key><string>/d&apos;w</string>"));
    assert!(plist.contains("<string>/l&amp;</string>"));
    assert!(plist.contains("<key>A</key><string>&lt;b&gt;</string>"));
}

// it: builds its options from the environment and this checkout
#[test]
fn builds_its_options_from_the_environment_and_this_checkout() {
    let out: Rc<dyn Fn(&str)> = Rc::new(|_| {});
    let options = service_options(
        env_of(&[("FLEET_CONFIG_DIR", "/c"), ("FLEET_DATA_DIR", "/d")]),
        Rc::clone(&out),
    );
    let exe = fs::canonicalize(std::env::current_exe().expect("exe")).expect("real");
    assert_eq!(
        options.root,
        exe.parent().and_then(Path::parent).expect("root")
    );
    assert_eq!(options.config_dir, Path::new("/c"));
    assert_eq!(options.data_dir, Path::new("/d"));
    if cfg!(target_os = "macos") {
        assert!(matches!(&options.manager, Manager::Launchd(path) if path == "/bin/launchctl"));
        assert_eq!(options.system_dirs, ["/opt/homebrew/bin", "/usr/local/bin"]);
    } else {
        assert!(matches!(&options.manager, Manager::Systemd(path) if path == "/usr/bin/systemctl"));
        assert_eq!(options.system_dirs, ["/usr/local/bin", "/usr/bin"]);
    }
    assert_eq!(options.settle_ms, 30_000);
    assert_eq!(options.label, LABEL);
    assert_eq!(options.health_ms, 15_000);
    assert!(matches(
        r"/\.config/fleet$",
        &text(&service_options(HashMap::new(), out).config_dir)
    ));
}

// it: exits 2 on an unknown verb, 1 with the message on a refusal or an unexpected error, 0 on success
#[test]
fn exits_2_on_an_unknown_verb_1_with_the_message_on_a_refusal_or_an_unexpected_error_0_on_success()
{
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let last = || errors.borrow().last().cloned().expect("error");
        assert_eq!(
            run_service(Some("start"), &default_machine().options, &err).await,
            2
        );
        assert_eq!(last(), "usage: fleet-service setup|activate|update|remove");
        assert_eq!(
            run_service(Some("toString"), &default_machine().options, &err).await,
            2
        );
        assert_eq!(run_service(None, &default_machine().options, &err).await, 2);
        let m = machine(&["claude"]);
        assert_eq!(run_service(Some("setup"), &m.options, &err).await, 1);
        assert_eq!(
            last(),
            "fleet setup: cannot find herdr or hc; set [binaries] herdr or hc by hand"
        );
        assert_eq!(run_service(Some("remove"), &m.options, &err).await, 0);
        let n = default_machine();
        let mut broken = n.options.clone();
        broken.manager = Manager::Launchd("/nonexistent".to_string());
        assert_eq!(run_service(Some("setup"), &broken, &err).await, 1);
        assert!(matches(r"^fleet setup: launchctl print: ", &last()));
        fs::create_dir(n.home.join("Library")).expect("mkdir");
        fs::write(n.home.join("Library/LaunchAgents"), "").expect("write");
        assert_eq!(run_service(Some("setup"), &n.options, &err).await, 1);
        assert!(matches(r"^fleet setup: .*EEXIST", &last()));
    });
}

// New for the Rust build (AC-10): no socket after bootstrap rolls back.
#[test]
fn a_daemon_that_never_answers_restores_the_previous_plist_and_fails() {
    run(async {
        let mut m = default_machine();
        let installed = temp_dir();
        fs::create_dir_all(installed.path().join("bin")).expect("mkdir");
        fs::write(installed.path().join("bin/fleet-daemon"), "").expect("daemon");
        m.options.root = installed.path().to_path_buf();
        setup(&m.options).await.expect("first setup");
        let previous = read(&m.plist);
        m.options.root = PathBuf::from("/opt/other");
        m.options.health_ms = 600;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(setup(&m.options).await);
        assert!(
            message.starts_with("fleet setup: the daemon did not answer status on "),
            "{message}"
        );
        assert!(
            message.contains("restored the previous plist and started it again"),
            "{message}"
        );
        assert_eq!(read(&m.plist), previous);
        let calls = m.calls();
        let bootstraps = calls
            .iter()
            .filter(|call| call.starts_with("bootstrap"))
            .count();
        assert_eq!(bootstraps, 3);
        assert_eq!(
            calls.last().expect("call"),
            &format!("bootstrap gui/501 {}", m.plist.display())
        );
        assert!(
            message.contains("did not answer status within 600 ms"),
            "{message}"
        );
        assert!(
            message.contains(&format!("{}", m.options.data_dir.join("backups").display())),
            "{message}"
        );
        let code = run_service(Some("setup"), &m.options, &|_| {}).await;
        assert_eq!(code, 1);
    });
}

#[test]
fn a_rollback_reports_that_the_previous_daemon_answers_status() {
    run(async {
        let mut m = default_machine();
        let installed = temp_dir();
        fs::create_dir_all(installed.path().join("bin")).expect("mkdir");
        fs::write(installed.path().join("bin/fleet-daemon"), "").expect("daemon");
        m.options.root = installed.path().to_path_buf();
        setup(&m.options).await.expect("first setup");
        let previous = read(&m.plist);
        m.options.root = PathBuf::from("/opt/other");
        m.options.health_ms = 600;
        m.flag("silent-for", &daemon_of(&m.options.root));
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(setup(&m.options).await);
        assert!(
            message.starts_with("fleet setup: the daemon did not answer status on "),
            "{message}"
        );
        assert!(
            message.contains("restored the previous plist and started it again; it answers status"),
            "{message}"
        );
        assert!(!message.contains("backups"), "{message}");
        assert_eq!(read(&m.plist), previous);
    });
}

// New for the Rust build (AC-10): a first install with no socket removes the plist.
#[test]
fn a_first_install_that_never_answers_leaves_no_plist() {
    run(async {
        let mut m = default_machine();
        m.options.health_ms = 400;
        m.flag("no-socket", "");
        let message = err_of(setup(&m.options).await);
        assert!(message.contains("removed the new plist"), "{message}");
        assert!(!m.plist.exists());
    });
}

// it: reports when the unhealthy agent cannot be stopped during rollback
#[test]
fn a_health_check_rollback_reports_failure_to_stop_the_new_agent() {
    run(async {
        let mut m = default_machine();
        m.options.health_ms = 400;
        m.flag("no-socket", "");
        m.flag("sticky", "");
        m.flag("fail-bootout", "");

        let message = err_of(setup(&m.options).await);

        assert!(message.contains("cannot stop the new agent"), "{message}");
        assert!(message.contains("Boot-out failed"), "{message}");
        assert!(m.tools.join("loaded").is_file());
        assert!(m.plist.is_file());
    });
}

// New for the Rust build (AC-10): a rollback does not start an agent that was not loaded.
#[test]
fn a_rollback_restores_an_unloaded_plist_without_starting_it() {
    run(async {
        let mut m = default_machine();
        fs::create_dir_all(m.plist.parent().expect("parent")).expect("mkdir");
        let previous =
            "<array><string>/usr/bin/node</string><string>/old/daemon.js</string></array>";
        fs::write(&m.plist, previous).expect("write plist");
        m.options.health_ms = 400;
        m.flag("no-socket", "");
        let message = err_of(setup(&m.options).await);
        assert!(
            message.contains("restored the previous plist, not loaded before"),
            "{message}"
        );
        assert_eq!(read(&m.plist), previous);
        let bootstraps = m
            .calls()
            .iter()
            .filter(|call| call.starts_with("bootstrap"))
            .count();
        assert_eq!(bootstraps, 1);
    });
}

// New for the Rust build (AC-10): a rollback does not start a plist whose program is gone.
#[test]
fn a_rollback_does_not_start_a_previous_daemon_whose_files_are_gone() {
    run(async {
        let mut m = default_machine();
        setup(&m.options).await.expect("first setup");
        let gone = m.home.join("gone & co/bin/fleet-daemon");
        let previous = format!(
            "<plist><dict><key>Label</key><string>{LABEL}</string><key>ProgramArguments</key><array><string>{}</string></array></dict></plist>",
            gone.display().to_string().replace('&', "&amp;")
        );
        fs::write(&m.plist, &previous).expect("write plist");
        m.options.root = PathBuf::from("/opt/other");
        m.options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(setup(&m.options).await);
        assert!(
            message.contains(&format!(
                "restored the previous plist; not started: {} is gone",
                gone.display()
            )),
            "{message}"
        );
        assert_eq!(read(&m.plist), previous);
        let bootstraps = m
            .calls()
            .iter()
            .filter(|call| call.starts_with("bootstrap"))
            .count();
        assert_eq!(bootstraps, 2);
    });
}

// New for the Rust build (AC-10): FLEET_SERVICE_LABEL replaces the launchd label.
#[test]
fn fleet_service_label_replaces_the_launchd_label() {
    run(async {
        let mut m = default_machine();
        let options = service_options(
            env_of(&[("FLEET_SERVICE_LABEL", "com.example.rehearsal")]),
            Rc::new(|_| {}),
        );
        assert_eq!(options.label, "com.example.rehearsal");
        assert_eq!(
            service_options(env_of(&[("FLEET_SERVICE_LABEL", "")]), Rc::new(|_| {})).label,
            LABEL
        );
        m.options.label = options.label;
        setup(&m.options).await.expect("setup");
        let plist = m
            .home
            .join("Library/LaunchAgents/com.example.rehearsal.plist");
        assert!(plist.exists());
        assert!(!m.plist.exists());
        assert!(read(&plist).contains("<key>Label</key><string>com.example.rehearsal</string>"));
        assert_eq!(
            m.calls(),
            [
                "print gui/501/com.example.rehearsal".to_string(),
                format!("bootstrap gui/501 {}", plist.display()),
                "print gui/501/com.example.rehearsal".to_string(),
            ]
        );
        remove(&m.options).await.expect("remove");
        assert!(!plist.exists());
        assert!(m.has_line("fleet setup: com.example.rehearsal removed"));
    });
}

// it: falls back to hc without herdr, writes runtime = "hc", and refuses with neither
#[test]
fn falls_back_to_hc_without_herdr_writes_runtime_hc_and_refuses_with_neither() {
    run(async {
        let m = machine(&["hc", "herdr-app", "claude"]);
        let found = detect(&m.options).expect("detect");
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["node", "hc", "herdr-app", "claude"]);
        let toml = starter_toml("UTC", &found, &HashMap::new());
        assert!(toml.starts_with("timezone = \"UTC\"\nruntime = \"hc\"\n\n[binaries]\n"));
        setup(&m.options).await.expect("setup");
        assert!(m.has_line("fleet setup: herdr not found; runtime = \"hc\""));
        let config = load_config_dir(&m.options.config_dir).expect("config");
        assert_eq!(config.binaries.herdr, None);
        assert!(
            !starter_toml(
                "UTC",
                &detect(&default_machine().options).expect("detect"),
                &HashMap::new()
            )
            .contains("runtime")
        );
        let bare = machine(&["claude"]);
        assert_eq!(
            err_of(setup(&bare.options).await),
            "fleet setup: cannot find herdr or hc; set [binaries] herdr or hc by hand"
        );
        assert!(!bare.options.config_dir.exists());
    });
}

fn mod_root(base: &Path) -> PathBuf {
    let root = base.join("checkout");
    let mods = root.join("app/mods/fleet");
    fs::create_dir_all(&mods).expect("mkdir");
    fs::write(mods.join("mod.json"), "{}\n").expect("write");
    fs::write(mods.join("main.js"), "export default 1;\n").expect("write");
    fs::write(mods.join("pause.svg"), "<svg/>\n").expect("write");
    fs::write(mods.join("logo.png"), [0x89, b'P', 0xff, 0]).expect("write");
    fs::write(mods.join(".DS_Store"), "x").expect("write");
    root
}

// it: installs the herdr app mod when the app has a home, rewrites only what changed, and leaves a folder that is not fleet's
#[test]
fn installs_the_herdr_app_mod_when_the_app_has_a_home_rewrites_only_what_changed_and_leaves_a_folder_that_is_not_fleets()
 {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        activate(&options, false).await.expect("no app home");
        let target = m.home.join(".config/herdr-app/mods/fleet");
        assert!(!target.exists());

        fs::create_dir_all(m.home.join(".config/herdr-app")).expect("mkdir");
        activate(&options, false).await.expect("activate");
        let bin = text(&options.root.join("bin"));
        assert_eq!(
            read(&target.join(".fleet.json")),
            format!(
                "{}\n",
                json!({"bin": bin, "env": {}, "files": ["logo.png", "pause.svg", "mod.json", "main.js"]})
            )
        );
        assert_eq!(read(&target.join("mod.json")), "{}\n");
        assert_eq!(read(&target.join("main.js")), "export default 1;\n");
        assert_eq!(read(&target.join("pause.svg")), "<svg/>\n");
        assert_eq!(
            fs::read(target.join("logo.png")).expect("read"),
            [0x89, b'P', 0xff, 0]
        );
        assert!(!target.join(".DS_Store").exists());
        let installed = format!("installed the herdr app mod in {}", target.display());
        assert!(m.has_line(&installed));
        let main_at = fs::metadata(target.join("main.js"))
            .expect("stat")
            .modified()
            .expect("time");

        let before = m.lines().len();
        activate(&options, false).await.expect("again");
        assert!(!m.lines()[before..].contains(&installed));

        options
            .env
            .insert("FLEET_DATA_DIR".into(), text(&options.data_dir));
        activate(&options, false).await.expect("env");
        assert_eq!(
            read(&target.join(".fleet.json")),
            format!(
                "{}\n",
                json!({"bin": bin, "env": {"FLEET_DATA_DIR": text(&options.data_dir)}, "files": ["logo.png", "pause.svg", "mod.json", "main.js"]})
            )
        );
        assert_eq!(
            fs::metadata(target.join("main.js"))
                .expect("stat")
                .modified()
                .expect("time"),
            main_at
        );
        assert_eq!(
            fs::read_dir(&target).expect("list").count(),
            5,
            "no temp file or dotfile stays"
        );
        fs::write(options.root.join("app/mods/fleet/pause.svg"), "<SVG/>\n").expect("write");
        activate(&options, false).await.expect("same size");
        assert_eq!(read(&target.join("pause.svg")), "<SVG/>\n");

        let app = m.root.path().join("app home");
        let foreign = app.join("mods/fleet");
        fs::create_dir_all(&foreign).expect("mkdir");
        fs::write(foreign.join("main.js"), "mine").expect("write");
        options.env.insert("HERDR_APP_HOME".into(), text(&app));
        activate(&options, false).await.expect("foreign");
        assert_eq!(read(&foreign.join("main.js")), "mine");
        assert!(m.has_line(&format!("left {}: not the fleet mod", foreign.display())));
    });
}

// it: updates the managed clone through its install script, whatever HERDR_PLUGIN_ROOT says, and reports a failed script
#[test]
fn updates_the_managed_clone_through_its_install_script_whatever_herdr_plugin_root_says_and_reports_a_failed_script()
 {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        executable(
            &source.join("scripts"),
            "install",
            "[ ! -f \"$FLEET_SOURCE/fail\" ] || { echo 'fleet install: the build failed' >&2; exit 1; }\necho \"installed $FLEET_SOURCE\"\necho 'fleet setup: started'\n",
        );
        let mut options = m.options.clone();
        options.root = source.clone();
        options.env.insert(
            "HERDR_PLUGIN_ROOT".into(),
            "/x/plugins/github-installations/fleet/1-0/checkout".into(),
        );
        update(&options).await.expect("update");
        assert_eq!(
            m.lines(),
            [
                format!("installed {}", source.display()),
                "fleet setup: started".to_string()
            ]
        );
        fs::write(source.join("fail"), "").expect("write");
        assert!(matches(
            r"(?s)^fleet update: /bin/sh failed: .*fleet install: the build failed",
            &err_of(update(&options).await)
        ));
        fs::remove_file(source.join("fail")).expect("rm");
        let snapshot = m.options.data_dir.join("app").join("a".repeat(40));
        fs::create_dir_all(&snapshot).expect("mkdir");
        let mut from_snapshot = m.options.clone();
        from_snapshot.root = fs::canonicalize(&snapshot).expect("real");
        let before = m.lines().len();
        assert!(err_of(update(&from_snapshot).await).starts_with("fleet update: "));
        assert_eq!(
            m.lines().len(),
            before,
            "a plugin snapshot does not run the script"
        );
        fs::create_dir_all(source.join(".git")).expect("mkdir");
        assert!(err_of(update(&from_snapshot).await).starts_with("fleet update: "));
        assert_eq!(m.lines().len(), before, "a clone beside a plugin snapshot");
        fs::write(snapshot.join(".fleet-origin"), "/x/plugins/fleet\n").expect("write");
        assert!(err_of(update(&from_snapshot).await).starts_with("fleet update: "));
        assert_eq!(m.lines().len(), before, "a snapshot of another root");
        fs::write(
            snapshot.join(".fleet-origin"),
            format!("{}\n", fs::canonicalize(&source).expect("real").display()),
        )
        .expect("write");
        update(&from_snapshot)
            .await
            .expect("update from a snapshot");
        assert_eq!(m.lines()[before], format!("installed {}", source.display()));
        let mut elsewhere = m.options.clone();
        elsewhere.root = m.root.path().join("checkout");
        fs::create_dir_all(&elsewhere.root).expect("mkdir");
        assert!(
            err_of(update(&elsewhere).await).starts_with("fleet update: the plugin is linked from")
        );
    });
}

// it: takes over a mod folder a stopped install left with scratch files and the app's own files, and leaves one another install is writing
#[test]
fn takes_over_a_mod_folder_a_stopped_install_left_with_scratch_files_and_the_apps_own_files_and_leaves_one_another_install_is_writing()
 {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(&target).expect("mkdir");
        let mut ended = std::process::Command::new("/usr/bin/true")
            .spawn()
            .expect("spawn");
        ended.wait().expect("wait");
        let scratch = target.join(format!(".tmp-{}-.fleet.json", ended.id()));
        fs::write(&scratch, "{").expect("write");
        fs::write(target.join("jsconfig.json"), "{}").expect("write");
        fs::write(target.join("gpui-kit.d.ts"), "").expect("write");
        activate(&options, false).await.expect("activate");
        assert_eq!(read(&target.join("main.js")), "export default 1;\n");
        assert!(!scratch.exists(), "the stopped install's scratch is gone");
        assert_eq!(read(&target.join("jsconfig.json")), "{}");

        let app = m.root.path().join("app home");
        let busy = app.join("mods/fleet");
        fs::create_dir_all(&busy).expect("mkdir");
        let live = busy.join(format!(".tmp-{}-main.js", std::process::id()));
        fs::write(&live, "x").expect("write");
        options.env.insert("HERDR_APP_HOME".into(), text(&app));
        activate(&options, false).await.expect("busy");
        assert!(live.exists());
        assert!(!busy.join("main.js").exists());
        assert!(m.has_line(&format!("left {}: not the fleet mod", busy.display())));
    });
}

// it: removes the files it installed that the mod dropped, and only those, copies none the app wrote into the source, and installs nothing from a mod without main.js
#[test]
fn removes_the_files_it_installed_that_the_mod_dropped_and_only_those_copies_none_the_app_wrote_and_installs_nothing_from_a_mod_without_main_js()
 {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(&target).expect("mkdir");
        activate(&options, false).await.expect("activate");
        let source = options.root.join("app/mods/fleet");
        fs::write(target.join("gpui-kit.d.ts"), "").expect("write");
        fs::write(m.home.join(".config/herdr-app/mods/x"), "outside").expect("write");
        let config = read(&target.join(".fleet.json")).replace(
            "\"logo.png\"",
            "\"logo.png\",\"../x\",\"gpui-kit.d.ts\",\"GPUI-KIT.D.TS\"",
        );
        fs::write(target.join(".fleet.json"), config).expect("write");
        fs::remove_file(source.join("pause.svg")).expect("rm");
        fs::write(source.join("jsconfig.json"), "{}").expect("write");
        fs::write(source.join("herdr.d.ts"), "").expect("write");
        activate(&options, false).await.expect("dropped");
        assert!(!target.join("jsconfig.json").exists());
        assert!(!target.join("herdr.d.ts").exists());
        assert!(!target.join("pause.svg").exists());
        assert!(target.join("logo.png").exists());
        assert!(
            target.join("gpui-kit.d.ts").exists(),
            "listed but not in the source: the app's"
        );
        assert_eq!(read(&m.home.join(".config/herdr-app/mods/x")), "outside");
        let listed: serde_json::Value =
            serde_json::from_str(&read(&target.join(".fleet.json"))).expect("json");
        assert_eq!(listed["files"], json!(["logo.png", "mod.json", "main.js"]));

        fs::remove_file(source.join("main.js")).expect("rm");
        fs::write(source.join("logo.png"), "new").expect("write");
        activate(&options, false).await.expect("activate");
        assert!(target.join("main.js").exists());
        assert_eq!(
            fs::read(target.join("logo.png")).expect("read"),
            [0x89, b'P', 0xff, 0]
        );
        assert!(m.lines().iter().any(
            |line| line.starts_with("fleet setup: herdr app mod skipped: ")
                && line.ends_with("has no main.js")
        ));

        fs::write(source.join("main.js"), "export default 1;").expect("write");
        fs::remove_file(source.join("logo.png")).expect("rm");
        fs::write(source.join("Logo.png"), "renamed").expect("write");
        activate(&options, false).await.expect("renamed");
        assert_eq!(read(&target.join("Logo.png")), "renamed");

        let fresh = default_machine();
        let mut options = fresh.options.clone();
        options.root = mod_root(fresh.root.path());
        fs::create_dir_all(fresh.home.join(".config/herdr-app")).expect("mkdir");
        fs::remove_file(options.root.join("app/mods/fleet/mod.json")).expect("rm");
        activate(&options, false).await.expect("activate");
        assert!(!fresh.home.join(".config/herdr-app/mods/fleet").exists());
    });
}

// it: removes and reinstalls the bundled mod without deleting local files
#[test]
fn a_snapshot_without_the_mod_preserves_untracked_files_and_allows_reinstall() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(&target).expect("mkdir");
        activate(&options, false).await.expect("activate with mod");
        fs::create_dir(target.join("local")).expect("mkdir");
        fs::write(target.join("local/settings.json"), "settings").expect("write");
        fs::write(target.join("herdr.d.ts"), "types").expect("write");

        fs::remove_dir_all(options.root.join("app/mods/fleet")).expect("remove bundled mod");
        activate(&options, false)
            .await
            .expect("activate without mod");

        for name in ["main.js", "mod.json", "logo.png", "pause.svg"] {
            assert!(!target.join(name).exists(), "kept {name}");
        }
        let manifest: serde_json::Value =
            serde_json::from_str(&read(&target.join(".fleet.json"))).expect("json");
        assert_eq!(manifest["files"], json!([]));
        assert_eq!(read(&target.join("local/settings.json")), "settings");
        assert_eq!(read(&target.join("herdr.d.ts")), "types");

        options.root = mod_root(m.root.path());
        activate(&options, false).await.expect("reinstall mod");
        assert!(target.join("main.js").is_file());
        assert!(target.join("mod.json").is_file());
        assert_eq!(read(&target.join("local/settings.json")), "settings");
        assert_eq!(read(&target.join("herdr.d.ts")), "types");
    });
}

// it: goes on with the activation when the herdr app mod cannot be installed
#[test]
fn goes_on_with_the_activation_when_the_herdr_app_mod_cannot_be_installed() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        let mods = m.home.join(".config/herdr-app/mods");
        fs::create_dir_all(&mods).expect("mkdir");
        fs::write(mods.join("fleet"), "a file").expect("write");
        activate(&options, false).await.expect("activate");
        assert_eq!(read(&mods.join("fleet")), "a file");
        assert!(
            m.lines()
                .iter()
                .any(|line| line.starts_with("fleet setup: herdr app mod skipped: "))
        );
    });
}

fn commit_version(source: &Path, version: &str) {
    for (path, text) in [
        ("bin/fleet-daemon", version.to_string()),
        ("app/mods/fleet/mod.json", "{}\n".to_string()),
        (
            "app/mods/fleet/main.js",
            format!("export default \"{version}\";\n"),
        ),
    ] {
        let path = source.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write");
    }
    if !source.join(".git").exists() {
        git(source, &["init", "-q"]);
    }
    git(source, &["add", "."]);
    git(
        source,
        &[
            "-c",
            "user.email=a@b.c",
            "-c",
            "user.name=a",
            "commit",
            "-qm",
            version,
        ],
    );
}

// it: runs the managed clone from a snapshot of its commit, as an installed plugin, and points back at the previous one when the daemon does not answer
#[test]
fn runs_the_managed_clone_from_a_snapshot_of_its_commit_as_an_installed_plugin_and_points_back_at_the_previous_one_when_the_daemon_does_not_answer()
 {
    run(async {
        let mut m = default_machine();
        let source = m.options.data_dir.join("source");
        commit_version(&source, "v1");
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        let mut options = m.options.clone();
        options.root = source.clone();
        activate(&options, true).await.expect("activate");
        let apps = m.options.data_dir.join("app");
        let sha = commit(&source);
        assert_eq!(read(&apps.join(&sha).join("bin/fleet-daemon")), "v1");
        let origin = format!("{}\n", fs::canonicalize(&source).expect("real").display());
        assert_eq!(read(&apps.join(&sha).join(".fleet-origin")), origin);
        fs::write(apps.join(&sha).join(".fleet-origin"), "/x/plugins/fleet\n").expect("write");
        activate(&options, false).await.expect("again");
        assert_eq!(
            read(&apps.join(&sha).join(".fleet-origin")),
            origin,
            "a reused snapshot names its last root"
        );
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&sha)
        );
        assert!(
            read(&m.plist).contains(&format!("<string>{}</string>", daemon_of(&apps.join(&sha))))
        );
        assert_eq!(read(&target.join("main.js")), "export default \"v1\";\n");

        commit_version(&source, "v2");
        m.options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let mut options = m.options.clone();
        options.root = source.clone();
        let message = err_of(activate(&options, true).await);
        assert!(
            message.starts_with("fleet setup: the daemon did not answer status on "),
            "{message}"
        );
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&sha)
        );
        assert_eq!(read(&target.join("main.js")), "export default \"v1\";\n");

        fs::remove_dir_all(apps.join(&sha).join("app")).expect("rm");
        let message = err_of(activate(&options, true).await);
        assert!(
            message.starts_with("fleet setup: the daemon did not answer"),
            "{message}"
        );
        assert_eq!(read(&target.join("main.js")), "export default \"v1\";\n");
    });
}

#[test]
fn activation_preserves_the_original_rollback_target_across_retries() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let apps = m.options.data_dir.join("app");
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, true).await.expect("initial activation");
        let original_plist = read(&m.plist);

        commit_version(&source, "v2");
        let replacement = commit(&source);
        options.health_ms = 400;
        m.flag("no-socket", "");
        m.flag("fail-bootout-after-bootstrap", "");
        std::thread::sleep(Duration::from_millis(200));

        let message = err_of(activate(&options, true).await);

        assert!(message.contains("cannot stop the new agent"), "{message}");
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&replacement)
        );
        assert!(read(&m.plist).contains(&daemon_of(&apps.join(replacement))));
        assert_eq!(read(&target.join("main.js")), "export default \"v2\";\n");

        let before_blocked_retry = m.calls().len();
        let message = err_of(activate(&options, false).await);
        assert!(message.contains("Boot-out failed"), "{message}");
        assert!(
            !m.calls()[before_blocked_retry..]
                .iter()
                .any(|call| call.starts_with("bootstrap "))
        );

        m.unflag("fail-bootout-after-bootstrap");
        m.unflag("sticky");
        m.unflag("fail-bootout");
        let before_retry = m.calls().len();
        let message = err_of(activate(&options, false).await);
        assert!(
            message.contains("the daemon did not answer status"),
            "{message}"
        );
        assert!(
            m.calls()[before_retry..]
                .iter()
                .any(|call| call.starts_with("bootstrap "))
        );
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&original)
        );
        assert_eq!(read(&m.plist), original_plist);
        assert_eq!(read(&target.join("main.js")), "export default \"v1\";\n");
    });
}

#[test]
fn activation_records_the_rollback_target_before_switching_current() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let apps = m.options.data_dir.join("app");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, true).await.expect("initial activation");
        let original_plist = read(&m.plist);

        commit_version(&source, "v2");
        let replacement = commit(&source);
        fs::create_dir(m.home.join(".claude")).expect("create a new skill home");
        interrupt_activation_after_linking_skill(options.clone(), true).await;
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&replacement)
        );
        assert_eq!(read(&m.plist), original_plist);

        let journal = options.data_dir.join(".activation-rollback.json");
        let recorded = read(&journal);
        let plugin_link = options.state_dir.join("fleet.sh");
        fs::remove_file(&plugin_link).expect("remove link");
        fs::create_dir(&plugin_link).expect("block link replacement");
        let before_retry = m.calls().len();
        activate(&options, false)
            .await
            .expect_err("link is still blocked");
        assert!(
            m.calls()[before_retry..]
                .iter()
                .all(|call| call.starts_with("print "))
        );
        assert!(m.tools.join("loaded").exists());
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&original)
        );
        assert!(!journal.exists());

        // Simulate interruption after writing the new plist, with the old agent still loaded.
        let mut rollback: serde_json::Value =
            serde_json::from_str(&recorded).expect("rollback JSON");
        rollback["launchd_started"] = json!(true);
        fs::write(&journal, serde_json::to_vec(&rollback).expect("JSON")).expect("write journal");
        fs::write(&m.plist, original_plist.replace(&original, &replacement))
            .expect("write replacement plist");
        let before_retry = m.calls().len();
        activate(&options, false)
            .await
            .expect_err("link is still blocked");
        assert!(
            m.calls()[before_retry..]
                .iter()
                .all(|call| call.starts_with("print "))
        );
        assert_eq!(read(&m.plist), original_plist);

        let mut rollback: serde_json::Value =
            serde_json::from_str(&recorded).expect("rollback JSON");
        rollback["launchd_started"] = json!(true);
        rollback["restoring_agent"] = json!(true);
        rollback["previous_pid"] = json!(null);
        fs::write(&journal, serde_json::to_vec(&rollback).expect("JSON")).expect("write journal");
        m.flag("loaded", "77");
        let before_retry = m.calls().len();
        activate(&options, false)
            .await
            .expect_err("link is still blocked");
        assert!(
            m.calls()[before_retry..]
                .iter()
                .all(|call| call.starts_with("print "))
        );
        assert_eq!(read(&m.tools.join("loaded")), "77");

        fs::remove_dir(&plugin_link).expect("unblock link replacement");
        options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(activate(&options, false).await);
        assert!(
            message.contains("the daemon did not answer status"),
            "{message}"
        );
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&original)
        );
        assert_eq!(read(&m.plist), original_plist);
    });
}

async fn interrupt_activation_after_linking_skill(mut options: ServiceOptions, force: bool) {
    options.out = Rc::new(|line| {
        assert!(
            !line.starts_with("linked "),
            "simulate interruption after linking skills"
        );
    });
    let error = tokio::task::spawn_local(async move { activate(&options, force).await })
        .await
        .expect_err("the activation task was interrupted");
    assert!(error.is_panic());
}

#[test]
fn activation_preserves_rollback_when_the_previous_agent_cannot_restart() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let apps = m.options.data_dir.join("app");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, true).await.expect("initial activation");
        let original_plist = read(&m.plist);

        commit_version(&source, "v2");
        options.health_ms = 400;
        m.flag("no-socket", "");
        m.flag("fail-bootstrap-for", &daemon_of(&apps.join(&original)));
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(activate(&options, true).await);
        assert!(message.contains("cannot start it again"), "{message}");
        assert_eq!(read(&m.plist), original_plist);
        assert!(!m.tools.join("loaded").exists());

        m.unflag("fail-bootstrap-for");
        let message = err_of(activate(&options, false).await);
        assert!(message.contains("started it again"), "{message}");
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&original)
        );
        assert_eq!(read(&m.plist), original_plist);
        assert!(m.tools.join("loaded").exists());
    });
}

#[test]
fn an_interrupted_first_activation_restores_the_absence_of_a_current_snapshot() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let current = m.options.data_dir.join("app/current");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");

        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        interrupt_activation_after_linking_skill(options.clone(), true).await;
        assert!(current.is_symlink());

        fs::remove_dir_all(source.join(".git"))
            .expect("make the new activation fail before selecting a snapshot");
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");
        assert!(!current.is_symlink());
        assert!(!m.plist.exists());
    });
}

#[test]
fn activation_retains_a_registered_replacement_when_bootstrap_and_bootout_fail() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let apps = m.options.data_dir.join("app");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        activate(&options, true).await.expect("initial activation");

        commit_version(&source, "v2");
        let replacement = commit(&source);
        m.flag(
            "fail-bootstrap-after-load-for",
            &daemon_of(&apps.join(&replacement)),
        );
        let before = m.calls().len();
        let message = err_of(activate(&options, true).await);
        assert!(
            message.contains("bootstrap failed after registration"),
            "{message}"
        );
        assert!(message.contains("cannot stop the new agent"), "{message}");
        assert_eq!(
            m.calls()[before..]
                .iter()
                .filter(|call| call.starts_with("bootstrap "))
                .count(),
            1
        );
        assert_eq!(
            fs::read_link(apps.join("current")).expect("link"),
            Path::new(&replacement)
        );
        assert!(read(&m.plist).contains(&daemon_of(&apps.join(replacement))));
    });
}

#[test]
fn a_failed_first_managed_activation_restores_the_linked_checkout() {
    run(async {
        let m = default_machine();
        let checkout = mod_root(m.root.path());
        let claude = m.home.join(".claude");
        fs::create_dir(&claude).expect("mkdir");
        let installed_mod = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(installed_mod.parent().expect("parent")).expect("mkdir");
        let mut options = m.options.clone();
        options.root = checkout.clone();
        activate(&options, true)
            .await
            .expect("activate linked checkout");
        let original_plist = read(&m.plist);
        let old_mod = read(&installed_mod.join("main.js"));
        let old_manifest = read(&installed_mod.join(".fleet.json"));
        let old_icon = fs::read(installed_mod.join("logo.png")).expect("installed icon");
        fs::remove_dir_all(checkout.join("app/mods/fleet")).expect("remove checkout mod source");
        fs::write(installed_mod.join("custom.json"), "local").expect("write local file");

        let pi = m.home.join(".pi/agent");
        fs::create_dir_all(&pi).expect("create a new skill home for the failed activation");
        let source = m.options.data_dir.join("source");
        commit_version(&source, "v2");
        options.root = source;
        options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(activate(&options, true).await);
        assert!(
            message.contains("the daemon did not answer status"),
            "{message}"
        );

        assert!(!m.options.data_dir.join("app/current").is_symlink());
        assert_eq!(read(&m.plist), original_plist);
        assert_eq!(
            fs::read_link(options.state_dir.join("fleet.sh")).expect("plugin link"),
            checkout.join("plugin/fleet.sh")
        );
        assert_eq!(
            fs::read_link(claude.join("skills/fleet")).expect("skill link"),
            checkout.join("skills/fleet")
        );
        assert!(!pi.join("skills/fleet").is_symlink());
        assert_eq!(read(&installed_mod.join("main.js")), old_mod);
        assert_eq!(read(&installed_mod.join(".fleet.json")), old_manifest);
        assert_eq!(
            fs::read(installed_mod.join("logo.png")).expect("restored icon"),
            old_icon
        );
        assert_eq!(read(&installed_mod.join("custom.json")), "local");
    });
}

#[test]
fn activation_refuses_to_replace_a_regular_fleet_launcher() {
    run(async {
        let m = default_machine();
        fs::create_dir_all(&m.options.state_dir).expect("mkdir");
        let launcher = m.options.state_dir.join("fleet.sh");
        fs::write(&launcher, "my launcher\n").expect("write launcher");

        for force in [false, true] {
            let message = err_of(activate(&m.options, force).await);
            assert!(message.contains("regular file"), "{message}");
            assert_eq!(read(&launcher), "my launcher\n");
            assert!(!launcher.is_symlink());
        }
        assert!(!m.plist.exists());
        assert!(m.calls().is_empty());
    });
}

#[test]
fn activation_updates_the_mod_without_touching_a_dropped_asset_symlink() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        activate(&options, true).await.expect("initial activation");

        let local_icon = m.root.path().join("local-icon");
        fs::write(&local_icon, "local icon").expect("write");
        fs::remove_file(target.join("logo.png")).expect("remove installed logo");
        symlink(&local_icon, target.join("logo.png")).expect("link");
        let source = options.root.join("app/mods/fleet");
        fs::remove_file(source.join("logo.png")).expect("drop logo from the new mod");
        fs::write(source.join("main.js"), "export default 2;\n").expect("update mod");

        activate(&options, true).await.expect("update activation");
        assert_eq!(read(&target.join("main.js")), "export default 2;\n");
        assert_eq!(
            fs::read_link(target.join("logo.png")).expect("local link"),
            local_icon
        );
    });
}

#[test]
fn activation_retains_mod_backup_until_files_are_restored() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let source_mod = source.join("app/mods/fleet");
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        fs::create_dir_all(&source_mod).expect("mkdir source mod");
        fs::write(source_mod.join("logo.png"), [0, 255]).expect("write old icon");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        activate(&options, true).await.expect("initial activation");

        let installed_icon = target.join("logo.png");
        fs::remove_file(source_mod.join("logo.png")).expect("drop icon in v2");
        commit_version(&source, "v2");
        let blocked_icon = installed_icon.clone();
        let blocked = Cell::new(false);
        let capture = Rc::clone(&options.out);
        options.out = Rc::new(move |line| {
            capture(line);
            if line.starts_with("installed the herdr app mod") && !blocked.replace(true) {
                fs::create_dir(&blocked_icon).expect("block icon restoration");
            }
        });
        options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        activate(&options, true)
            .await
            .expect_err("replacement failed");
        let journal = options.data_dir.join(".activation-rollback.json");
        assert!(journal.is_file());
        assert!(m.tools.join("loaded").is_file());

        let mut previous_format: serde_json::Value =
            serde_json::from_str(&read(&journal)).expect("rollback JSON");
        previous_format
            .as_object_mut()
            .expect("journal object")
            .remove("removal_requested");
        previous_format["files"]
            .as_object_mut()
            .expect("files object")
            .remove("mod_started");
        fs::write(
            &journal,
            serde_json::to_vec(&previous_format).expect("JSON"),
        )
        .expect("write previous journal format");

        fs::remove_dir(&installed_icon).expect("unblock icon restoration");
        activate(&options, false)
            .await
            .expect_err("replacement still failed");
        assert_eq!(fs::read(installed_icon).expect("restored icon"), [0, 255]);
        assert!(!journal.exists());
    });
}

#[test]
fn activation_replaces_a_regular_current_file_and_restores_it_on_failure() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let current = m.options.data_dir.join("app/current");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let replacement = commit(&source);
        fs::create_dir_all(current.parent().expect("parent")).expect("mkdir");
        fs::write(&current, [0, 255]).expect("write current");
        fs::set_permissions(&current, fs::Permissions::from_mode(0o640)).expect("set current mode");
        options.health_ms = 400;
        m.flag("no-socket", "");

        activate(&options, true)
            .await
            .expect_err("unhealthy replacement");
        assert!(!current.is_symlink());
        assert_eq!(fs::read(&current).expect("original current"), [0, 255]);
        assert_eq!(
            fs::metadata(&current).expect("mode").permissions().mode() & 0o777,
            0o640
        );
        assert!(m.calls().iter().any(|call| call.starts_with("bootstrap ")));

        fs::remove_file(m.tools.join("no-socket")).expect("allow new agent");
        options.health_ms = m.options.health_ms;
        activate(&options, true)
            .await
            .expect("activate replacement");
        assert_eq!(
            fs::read_link(&current).expect("snapshot link"),
            Path::new(&replacement)
        );
    });
}

#[test]
fn failed_activation_does_not_install_a_mod_without_a_backup() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        options.health_ms = 400;
        m.flag("no-socket", "");
        fs::create_dir(m.home.join(".claude")).expect("enable skill link");
        let mods = m.home.join(".config/herdr-app/mods");
        let late_home = mods.clone();
        options.out = Rc::new(move |line| {
            if line.starts_with("linked ") {
                fs::create_dir_all(&late_home).expect("enable Herdr mods");
            }
        });

        activate(&options, true)
            .await
            .expect_err("unhealthy replacement");
        assert!(mods.is_dir());
        assert!(!mods.join("fleet").exists());
        assert!(m.calls().iter().any(|call| call.starts_with("bootstrap ")));
    });
}

#[test]
fn interrupted_activation_restores_the_plist_it_replaced() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        m.write_existing_plist();
        fs::create_dir(m.home.join(".claude")).expect("enable skill link");

        let plist = m.plist.clone();
        let edited = format!("{}\n<!-- local change -->\n", read(&plist));
        let edited_for_hook = edited.clone();
        let mut attempt = options.clone();
        attempt.out = Rc::new(move |line| {
            if line.starts_with("linked ") {
                fs::write(&plist, &edited_for_hook).expect("edit plist during activation");
            }
            assert_ne!(
                line,
                format!("wrote {}", plist.display()),
                "interrupt activation after replacement plist write"
            );
        });
        let error = tokio::task::spawn_local(async move { activate(&attempt, true).await })
            .await
            .expect_err("activation interrupted");
        assert!(error.is_panic());
        assert_ne!(read(&m.plist), edited);
        fs::rename(source.join(".git"), source.join("git-dir"))
            .expect("disable snapshot selection");
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");
        assert_eq!(read(&m.plist), edited);
        assert!(!m.tools.join("loaded").exists());
    });
}

#[test]
fn link_only_activation_recovers_without_starting_an_agent() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let current = m.options.data_dir.join("app/current");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, false).await.expect("initial activation");

        let launcher = options.state_dir.join("fleet.sh");
        fs::remove_file(&launcher).expect("remove launcher link");
        fs::create_dir(&launcher).expect("block launcher replacement");
        commit_version(&source, "v2");
        let replacement = commit(&source);
        activate(&options, false)
            .await
            .expect_err("launcher replacement failed");
        assert_eq!(
            fs::read_link(&current).expect("original snapshot"),
            Path::new(&original)
        );

        fs::remove_dir(&launcher).expect("unblock launcher replacement");
        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        interrupt_activation_after_linking_skill(options.clone(), false).await;
        activate(&options, false)
            .await
            .expect("recover link-only activation");
        assert_eq!(
            fs::read_link(&current).expect("replacement snapshot"),
            Path::new(&replacement)
        );
        assert!(!m.plist.exists());
        assert!(m.calls().is_empty());
    });
}

#[test]
fn setup_refuses_to_replace_a_loaded_agent_without_its_plist() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("initial setup");
        fs::remove_file(&m.plist).expect("remove plist for the loaded agent");
        m.flag("fail-bootstrap", "");
        let before = m.calls().len();

        let message = err_of(setup(&m.options).await);
        assert!(message.contains("no plist"), "{message}");
        assert!(m.tools.join("loaded").is_file());
        assert!(
            m.calls()[before..]
                .iter()
                .all(|call| call.starts_with("print "))
        );
    });
}

#[test]
fn setup_keeps_a_loaded_agent_when_its_saved_plist_is_invalid() {
    run(async {
        let m = default_machine();
        setup(&m.options).await.expect("initial setup");
        let valid = read(&m.plist);
        let truncated = valid
            .trim_end()
            .strip_suffix("</plist>")
            .expect("plist close");
        let missing_program =
            format!("<plist><dict><key>Label</key><string>{LABEL}</string></dict></plist>");
        for invalid in ["<plist><dict><key>Label</key>", truncated, &missing_program] {
            fs::write(&m.plist, invalid).expect("write invalid plist");
            let before = m.calls().len();
            let message = err_of(setup(&m.options).await);
            assert!(
                message.contains("not a valid LaunchAgent plist"),
                "{message}"
            );
            assert_eq!(read(&m.plist), invalid);
            assert!(
                m.calls()[before..]
                    .iter()
                    .all(|call| call.starts_with("print "))
            );
            assert!(m.tools.join("loaded").is_file());
        }
    });
}

#[test]
fn activation_preserves_non_utf8_launcher_targets_in_its_journal() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        fs::create_dir_all(&options.state_dir).expect("mkdir state");
        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        let launcher = options.state_dir.join("fleet.sh");
        let original = m
            .root
            .path()
            .join(OsString::from_vec(b"checkout-\xff".to_vec()))
            .join("plugin/fleet.sh");
        symlink(&original, &launcher).expect("link to a non-UTF-8 path");

        interrupt_activation_after_linking_skill(options.clone(), false).await;
        fs::remove_dir_all(source.join(".git")).expect("make the retry fail after recovery");
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");
        assert_eq!(
            fs::read_link(&launcher).expect("restored launcher"),
            original
        );
        assert!(m.calls().is_empty());
    });
}

#[test]
fn link_only_activation_restores_the_mod_after_an_incomplete_install() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        options.root = mod_root(m.root.path());
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
        activate(&options, false).await.expect("initial activation");
        let manifest = read(&target.join(".fleet.json"));
        let script = read(&target.join("main.js"));

        let source = options.root.join("app/mods/fleet");
        fs::write(source.join("x".repeat(255)), "asset").expect("valid source name");
        fs::write(source.join("main.js"), "export default 2;\n").expect("new mod");
        activate(&options, false)
            .await
            .expect("activation can continue with the previous mod");

        assert_eq!(read(&target.join(".fleet.json")), manifest);
        assert_eq!(read(&target.join("main.js")), script);
        assert!(m.calls().is_empty());
    });
}

#[test]
fn standalone_setup_reconciles_pending_activation_rollback() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let current = m.options.data_dir.join("app/current");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, true).await.expect("initial activation");

        commit_version(&source, "v2");
        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        interrupt_activation_after_linking_skill(options.clone(), true).await;
        let journal = options.data_dir.join(".activation-rollback.json");
        let mut rollback: serde_json::Value =
            serde_json::from_str(&read(&journal)).expect("rollback JSON");
        rollback["launchd_started"] = json!(true);
        fs::write(&journal, serde_json::to_vec(&rollback).expect("JSON")).expect("write journal");

        options.root = PathBuf::from("/opt/standalone");
        setup(&options).await.expect("standalone setup");
        assert!(!journal.exists());
        assert_eq!(
            fs::read_link(&current).expect("original snapshot"),
            Path::new(&original)
        );
        assert!(read(&m.plist).contains(&daemon_of(&options.root)));
    });
}

#[test]
fn rollback_uses_program_when_argv_zero_is_a_custom_path() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        setup(&options).await.expect("initial setup");
        let previous = format!(
            "<plist><dict><key>Label</key><string>{LABEL}</string><key>Program</key><string>/usr/bin/true</string><key>ProgramArguments</key><array><string>/missing/custom-argv0</string></array></dict></plist>"
        );
        fs::write(&m.plist, &previous).expect("write custom plist");
        options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));

        let message = err_of(setup(&options).await);
        assert!(
            message.contains("restored the previous plist and started it again"),
            "{message}"
        );
        assert_eq!(read(&m.plist), previous);
        assert!(m.tools.join("loaded").is_file());
    });
}

#[test]
fn activation_recovers_shared_files_before_switching_labels() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let current = m.options.data_dir.join("app/current");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, false).await.expect("initial activation");

        commit_version(&source, "v2");
        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        interrupt_activation_after_linking_skill(options.clone(), false).await;
        fs::rename(source.join(".git"), source.join("git-dir"))
            .expect("disable snapshot selection");
        options.label = "com.example.other".into();
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");

        assert_eq!(
            fs::read_link(&current).expect("restored snapshot"),
            Path::new(&original)
        );
        assert!(m.calls().is_empty());
    });
}

#[test]
fn rollback_restores_current_before_restarting_a_daemon_that_uses_it() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let apps = m.options.data_dir.join("app");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        let original = commit(&source);
        activate(&options, true).await.expect("initial activation");
        let previous = read(&m.plist).replace(&original, "current");
        fs::write(&m.plist, &previous).expect("point the previous plist at current");

        let previous_binary = apps.join("current/bin/fleet-daemon");
        let restored = format!("restored {}", m.plist.display());
        let observed = Rc::new(RefCell::new(Vec::new()));
        let boots = Rc::clone(&observed);
        options.out = Rc::new(move |line| {
            if line == restored {
                boots.borrow_mut().push(read(&previous_binary));
            }
        });
        commit_version(&source, "v2");
        options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(activate(&options, true).await);
        assert!(message.contains("started it again"), "{message}");
        assert_eq!(*observed.borrow(), ["v1"]);
        assert_eq!(read(&m.plist), previous);
    });
}

#[test]
fn rollback_restarts_the_previous_agent_even_when_a_skill_link_cannot_be_restored() {
    run(async {
        let m = default_machine();
        let checkout = mod_root(m.root.path());
        fs::create_dir_all(checkout.join("bin")).expect("mkdir bin");
        fs::write(checkout.join("bin/fleet-daemon"), "previous daemon").expect("write daemon");
        let claude = m.home.join(".claude");
        fs::create_dir(&claude).expect("mkdir skill home");
        let skill = claude.join("skills/fleet");
        let mut options = m.options.clone();
        options.root = checkout.clone();
        activate(&options, true).await.expect("initial activation");
        let previous_plist = read(&m.plist);

        let source = m.options.data_dir.join("source");
        commit_version(&source, "v2");
        options.root = source.clone();
        let temporary_link = claude
            .join("skills")
            .join(format!(".tmp-{}-fleet", std::process::id()));
        let blocked = temporary_link.clone();
        let linked = format!("linked {}", skill.display());
        options.out = Rc::new(move |line| {
            if line == linked {
                fs::create_dir(&blocked).expect("block temporary skill link during rollback");
            }
        });
        options.health_ms = 400;
        m.flag("no-socket", "");
        std::thread::sleep(Duration::from_millis(200));
        let message = err_of(activate(&options, true).await);
        assert!(message.contains("started it again"), "{message}");
        assert_eq!(read(&m.plist), previous_plist);
        assert!(m.tools.join("loaded").is_file());
        let journal = options.data_dir.join(".activation-rollback.json");
        assert!(journal.is_file());

        fs::remove_dir(temporary_link).expect("unblock skill rollback");
        fs::rename(source.join(".git"), source.join("git-dir"))
            .expect("disable the next snapshot selection");
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");
        assert_eq!(
            fs::read_link(skill).expect("restored skill"),
            checkout.join("skills/fleet")
        );
        assert!(!journal.exists());
    });
}

#[test]
fn setup_requires_readiness_from_the_registered_agent() {
    run(async {
        let m = default_machine();
        let mut options = m.options.clone();
        let data = options.data_dir.clone();
        let wrote = format!("wrote {}", m.plist.display());
        options.out = Rc::new(move |line| {
            if line == wrote {
                serve(&data, Reply::Pid(4242));
            }
        });
        m.flag("no-socket", "");
        options.health_ms = 400;

        let message = err_of(setup(&options).await);
        assert!(
            message.contains("the daemon did not answer status"),
            "{message}"
        );
        assert!(!m.plist.exists());
        assert!(!m.tools.join("loaded").exists());
    });
}

#[test]
fn recovery_leaves_an_edited_mod_alone_if_installation_did_not_start() {
    run(async {
        let m = default_machine();
        let source = m.options.data_dir.join("source");
        let target = m.home.join(".config/herdr-app/mods/fleet");
        fs::create_dir_all(target.parent().expect("parent")).expect("mkdir mod home");
        let mut options = m.options.clone();
        options.root = source.clone();
        commit_version(&source, "v1");
        activate(&options, false)
            .await
            .expect("install previous mod");

        commit_version(&source, "v2");
        fs::create_dir(m.home.join(".claude")).expect("enable skill link");
        interrupt_activation_after_linking_skill(options.clone(), false).await;
        let script = target.join("main.js");
        fs::write(&script, "local edit").expect("edit installed mod after interruption");
        fs::rename(source.join(".git"), source.join("git-dir"))
            .expect("disable snapshot selection");
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");
        assert_eq!(read(&script), "local edit");
    });
}

#[test]
fn remove_preserves_pending_file_recovery_without_reviving_the_service() {
    run(async {
        let m = default_machine();
        let checkout = mod_root(m.root.path());
        let claude = m.home.join(".claude");
        fs::create_dir(&claude).expect("mkdir skill home");
        let skill = claude.join("skills/fleet");
        let mut options = m.options.clone();
        options.root = checkout.clone();
        activate(&options, true).await.expect("initial activation");

        let source = m.options.data_dir.join("source");
        commit_version(&source, "v2");
        options.root = source.clone();
        interrupt_activation_after_linking_skill(options.clone(), true).await;
        let blocked = claude
            .join("skills")
            .join(format!(".tmp-{}-fleet", std::process::id()));
        fs::create_dir(&blocked).expect("block skill recovery");
        remove(&options)
            .await
            .expect_err("file recovery still pending");
        let journal = options.data_dir.join(".activation-rollback.json");
        assert!(journal.is_file());
        assert!(!m.plist.exists());
        assert!(!m.tools.join("loaded").exists());

        fs::remove_dir(blocked).expect("unblock skill recovery");
        fs::rename(source.join(".git"), source.join("git-dir"))
            .expect("disable snapshot selection");
        let before = m.calls().len();
        activate(&options, false)
            .await
            .expect_err("source commit unavailable");
        assert!(
            m.calls()[before..]
                .iter()
                .all(|call| call.starts_with("print "))
        );
        assert_eq!(
            fs::read_link(skill).expect("restored skill"),
            checkout.join("skills/fleet")
        );
        assert!(!journal.exists());
        assert!(!m.plist.exists());
    });
}

#[test]
fn sets_up_fresh_machine_with_hc_alone_and_no_node() {
    run(async {
        let mut m = machine(&["hc", "git", "claude"]);
        m.options.exec_path = String::new();
        setup(&m.options).await.expect("setup without node");
        let config = load_config_dir(&m.options.config_dir).expect("config loads");
        assert_eq!(config.runtime, fleet::config::schema::Runtime::Hc);
        assert_eq!(config.binaries.node, None);
        assert_eq!(config.binaries.herdr, None);
        assert_eq!(config.binaries.hc, Some(text(&m.bin.join("hc"))));
    });
}

fn watchdog_label() -> String {
    format!("{LABEL}.watchdog")
}

fn watchdog_plist(m: &Machine) -> PathBuf {
    m.home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{}.plist", watchdog_label()))
}

/// A linked root whose `bin/` holds the executables the jobs run.
fn root_with_binaries(m: &Machine, name: &str) -> PathBuf {
    let root = m.root.path().join(name);
    executable(&root.join("bin"), "fleet", "");
    executable(&root.join("bin"), "fleet-daemon", "");
    root
}

/// Sets `[superagent.watchdog] enabled` in the config `setup` wrote.
fn set_watchdog(m: &Machine, enabled: bool) {
    let toml = m.options.config_dir.join("fleet.toml");
    let current = read(&toml);
    let kept = current
        .split("[superagent.watchdog]")
        .next()
        .expect("config before the watchdog table");
    let body = format!("{kept}\n[superagent.watchdog]\nenabled = {enabled}\n");
    fs::write(&toml, body).expect("write config");
}

fn watchdog_calls(m: &Machine) -> Vec<String> {
    m.calls()
        .into_iter()
        .filter(|call| call.contains(".watchdog") && !call.starts_with("print"))
        .collect()
}

#[test]
fn activate_installs_the_watchdog_job_when_it_is_enabled_and_not_when_it_is_not() {
    run(async {
        let mut m = default_machine();
        m.options.root = root_with_binaries(&m, "root-a");
        activate(&m.options, true).await.expect("activate");
        assert!(!watchdog_plist(&m).exists());
        assert!(watchdog_calls(&m).is_empty());
        set_watchdog(&m, true);
        activate(&m.options, false).await.expect("activate");
        let plist = read(&watchdog_plist(&m));
        let binary = m.options.root.join("bin").join("fleet");
        let program = format!(
            "<string>{}</string><string>watchdog</string>",
            text(&binary)
        );
        assert!(plist.contains(&program));
        let label = format!("<key>Label</key><string>{}</string>", watchdog_label());
        assert!(plist.contains(&label));
        assert!(plist.contains("watchdog.log</string>"));
        let bootstrap = format!("bootstrap gui/501 {}", text(&watchdog_plist(&m)));
        assert_eq!(watchdog_calls(&m), [bootstrap]);
        assert!(m.tools.join("loaded-watchdog").exists());
    });
}

#[test]
fn activate_restarts_the_watchdog_only_when_its_definition_changed_or_on_setup() {
    run(async {
        let mut m = default_machine();
        m.options.root = root_with_binaries(&m, "root-a");
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        activate(&m.options, false).await.expect("install");
        let installed = watchdog_calls(&m).len();
        activate(&m.options, false).await.expect("unchanged");
        assert_eq!(watchdog_calls(&m).len(), installed);
        activate(&m.options, true).await.expect("setup restarts it");
        let calls = watchdog_calls(&m);
        assert_eq!(calls.len(), installed + 2);
        assert!(calls[installed].starts_with("bootout "));
        assert!(calls[installed + 1].starts_with("bootstrap "));
        m.options.root = root_with_binaries(&m, "root-b");
        activate(&m.options, false).await.expect("new root");
        let moved = watchdog_calls(&m);
        assert_eq!(moved.len(), installed + 4);
        assert!(read(&watchdog_plist(&m)).contains("root-b/bin/fleet</string>"));
    });
}

#[test]
fn activate_removes_the_watchdog_job_once_it_is_disabled() {
    run(async {
        let mut m = default_machine();
        m.options.root = root_with_binaries(&m, "root-a");
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        activate(&m.options, false).await.expect("install");
        set_watchdog(&m, false);
        activate(&m.options, false).await.expect("disable");
        assert!(!watchdog_plist(&m).exists());
        assert!(!m.tools.join("loaded-watchdog").exists());
        assert!(m.tools.join("loaded").exists(), "the daemon stays loaded");
        let last = watchdog_calls(&m).pop().expect("a watchdog call");
        assert!(last.starts_with("bootout "), "{last}");
    });
}

#[test]
fn a_watchdog_that_cannot_start_leaves_the_daemon_running_and_no_new_plist() {
    run(async {
        let mut m = default_machine();
        m.options.root = root_with_binaries(&m, "root-a");
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        m.flag("fail-bootstrap-for", "<string>watchdog</string>");
        let failure = err_of(activate(&m.options, false).await);
        let started = failure.contains("the watchdog job did not start");
        assert!(started, "{failure}");
        assert!(!watchdog_plist(&m).exists());
        assert!(m.tools.join("loaded").exists());
        m.unflag("fail-bootstrap-for");
        let retry = activate(&m.options, false).await;
        retry.expect("retry installs it");
        assert!(watchdog_plist(&m).exists());
    });
}

#[test]
fn an_enabled_watchdog_without_its_binary_is_refused_before_any_write() {
    run(async {
        let mut m = default_machine();
        m.options.root = root_with_binaries(&m, "root-a");
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        fs::remove_file(m.options.root.join("bin").join("fleet")).expect("remove");
        let failure = err_of(activate(&m.options, false).await);
        assert!(failure.contains("is not executable"), "{failure}");
        assert!(!watchdog_plist(&m).exists());
        assert!(watchdog_calls(&m).is_empty());
    });
}

#[test]
fn remove_also_removes_the_watchdog_job() {
    run(async {
        let mut m = default_machine();
        m.options.root = root_with_binaries(&m, "root-a");
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        activate(&m.options, false).await.expect("install");
        remove(&m.options).await.expect("remove");
        assert!(!m.plist.exists());
        assert!(!watchdog_plist(&m).exists());
        assert!(!m.tools.join("loaded-watchdog").exists());
        activate(&m.options, false).await.expect("activate again");
        assert!(!watchdog_plist(&m).exists(), "no daemon, so no watchdog");
    });
}

#[test]
fn a_plist_that_cannot_be_reached_is_not_said_to_be_removed() {
    run(async {
        let m = default_machine();
        activate(&m.options, true).await.expect("activate");
        m.unflag("loaded");
        let agents = m.plist.parent().expect("folder");
        fs::set_permissions(agents, fs::Permissions::from_mode(0o000)).expect("close");
        let removed = remove(&m.options).await;
        fs::set_permissions(agents, fs::Permissions::from_mode(0o755)).expect("open");
        let failure = err_of(removed);
        assert!(failure.contains("cannot remove "), "{failure}");
        assert!(m.plist.exists());
    });
}

/// systemd in place of launchd: it reads a unit on `daemon-reload` only, and
/// starts, and enables, one it read.
const SYSTEMCTL: &str = r#"
d=$(dirname "$0"); units="$d/../home/.config/systemd/user"
shift
printf '%s\n' "$*" >> "$d/systemctl.calls"
verb=$1; for unit in "$@"; do :; done
case "$unit" in *.watchdog.service) l="$d/loaded-watchdog" ;; *) l="$d/loaded" ;; esac
if [ -f "$d/fail-$verb" ] && grep -Fq "$(cat "$d/fail-$verb")" "$d/known/$unit" 2>/dev/null; then
	echo "Failed to $verb $unit" >&2; exit 1
fi
case "$verb" in
show)
	if [ "$3" = FragmentPath ]; then shift 3; for unit in "$@"; do echo "FragmentPath=$(cat "$d/other-$unit" 2>/dev/null)"; done; exit 0; fi
	if [ "$unit" = UnitPath ]; then echo "UnitPath=/etc/systemd/user $(cat "$d/unit-path" 2>/dev/null)"; exit 0; fi
	pid=$(cat "$l" 2>/dev/null)
	if [ -f "$d/waits" ]; then echo ActiveState=activating
	elif [ -n "$pid" ]; then echo ActiveState=active
	else echo ActiveState=inactive; fi
	if [ -f "$d/enabled-$unit" ]; then echo UnitFileState=enabled
	elif [ -f "$d/known/$unit" ]; then echo UnitFileState=disabled
	else echo UnitFileState=; fi
	printf 'MainPID=%s\nEnvironment=%s\n' "${pid:-0}" "$(sed -n 's/^Environment=//p' "$d/known/$unit" 2>/dev/null | tr '\n' ' ')"
	;;
daemon-reload)
	rm -rf "$d/known"; mkdir "$d/known"; (cd "$units" && cp *.service "$d/known/") 2>/dev/null
	exit 0
	;;
start)
	[ -f "$d/known/$unit" ] || { echo "Unit $unit not found." >&2; exit 5; }
	if [ -f "$d/silent-for" ]; then
		if grep -Fq "$(cat "$d/silent-for")" "$d/known/$unit"; then : > "$d/no-socket"; else rm -f "$d/no-socket"; fi
	fi
	rm -f "$d/waits"; printf 1 > "$l"
	;;
stop) rm -f "$l" "$d/waits" ;;
enable)
	[ -f "$d/known/$unit" ] || exit 1
	: > "$d/enabled-$unit"
	# It makes the link, then reloads.
	[ ! -f "$d/fail-enable-reload" ] || { echo "Failed to reload" >&2; exit 1; }
	;;
disable) [ -f "$units/$unit" ] || [ -L "$units/$unit" ] || exit 1; rm -f "$d/enabled-$unit" ;;
*) exit 2 ;;
esac
"#;

const DAEMON_UNIT: &str = "com.tonours.fleet.service";
const WATCHDOG_UNIT: &str = "com.tonours.fleet.watchdog.service";

/// A machine of systemd, whose fleet root holds real files.
fn systemd_machine() -> Machine {
    let mut m = default_machine();
    let systemctl = executable(&m.tools, "systemctl", SYSTEMCTL);
    m.options.manager = Manager::Systemd(text(&systemctl));
    m.options.root = root_with_binaries(&m, "root-a");
    m.plist = m.home.join(".config/systemd/user").join(DAEMON_UNIT);
    m
}

/// The calls since `from` that change something.
fn unit_changes(m: &Machine, from: usize) -> Vec<String> {
    fs::read_to_string(m.tools.join("systemctl.calls"))
        .unwrap_or_default()
        .lines()
        .filter(|call| !call.starts_with("show "))
        .skip(from)
        .map(str::to_string)
        .collect()
}

fn daemon_changes(verbs: &[&str]) -> Vec<String> {
    verbs
        .iter()
        .map(|verb| match *verb {
            "daemon-reload" => (*verb).to_string(),
            verb => format!("{verb} {DAEMON_UNIT}"),
        })
        .collect()
}

#[test]
fn a_systemd_setup_starts_the_unit_it_wrote_and_enables_it_once_it_answers() {
    run(async {
        let m = systemd_machine();
        setup(&m.options).await.expect("setup");
        let log = text(&m.home.join(".local/state/fleet/daemon.log"));
        let root = text(&m.options.root);
        let data = text(&m.options.data_dir);
        let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", text(&m.bin));
        let unit = read(&m.plist);
        for line in [
            format!("ExecStart=\"{root}/bin/fleet-daemon\""),
            format!("WorkingDirectory={data}/"),
            format!("StandardOutput=append:{log}"),
            format!("StandardError=append:{log}"),
            format!(
                "Environment=\"FLEET_CONFIG_DIR={}\"",
                text(&m.options.config_dir)
            ),
            format!(
                "Environment=\"FLEET_DATA_DIR={}\"",
                text(&m.options.data_dir)
            ),
            format!("Environment=\"FLEET_SERVICE_LABEL={LABEL}\""),
            "Restart=always".to_string(),
            "StartLimitIntervalSec=0".to_string(),
            "KillMode=process".to_string(),
            "OOMPolicy=continue".to_string(),
            "WantedBy=default.target".to_string(),
        ] {
            assert!(unit.lines().any(|found| found == line), "{line}\n{unit}");
        }
        assert!(unit.contains(&path), "{unit}");
        assert!(m.home.join(".local/state/fleet").is_dir());
        assert!(!m.home.join("Library").exists());
        assert_eq!(
            unit_changes(&m, 0),
            daemon_changes(&["daemon-reload", "start", "enable"])
        );
    });
}

#[test]
fn a_systemd_setup_stops_the_unit_that_runs_or_waits_for_its_next_start() {
    run(async {
        let m = systemd_machine();
        setup(&m.options).await.expect("first setup");
        for waits in [false, true] {
            if waits {
                m.unflag("loaded");
                m.flag("waits", "");
            }
            let before = unit_changes(&m, 0).len();
            setup(&m.options).await.expect("setup again");
            assert_eq!(
                unit_changes(&m, before),
                daemon_changes(&["daemon-reload", "stop", "start", "enable"])
            );
        }
    });
}

#[test]
fn a_systemd_daemon_that_never_answers_gives_way_to_the_previous_unit() {
    run(async {
        let mut m = systemd_machine();
        setup(&m.options).await.expect("first setup");
        let previous = read(&m.plist);
        m.options.root = root_with_binaries(&m, "root-b");
        m.options.health_ms = 600;
        m.flag("silent-for", &daemon_of(&m.options.root));
        let before = unit_changes(&m, 0).len();
        let message = err_of(setup(&m.options).await);
        assert!(
            message.contains("restored the previous unit and started it again; it answers status"),
            "{message}"
        );
        assert_eq!(read(&m.plist), previous);
        assert_eq!(
            unit_changes(&m, before),
            daemon_changes(&[
                "daemon-reload",
                "stop",
                "start",
                "stop",
                "daemon-reload",
                "start"
            ])
        );
        assert!(m.tools.join(format!("enabled-{DAEMON_UNIT}")).exists());
    });
}

#[test]
fn a_failed_systemd_setup_does_not_enable_a_unit_its_owner_disabled() {
    run(async {
        let m = systemd_machine();
        setup(&m.options).await.expect("first setup");
        let enabled = m.tools.join(format!("enabled-{DAEMON_UNIT}"));
        for disabled in [false, true] {
            if disabled {
                fs::remove_file(&enabled).expect("disable");
            }
            m.flag("fail-enable-reload", "");
            for activation in [false, true] {
                let failure = if activation {
                    err_of(activate(&m.options, true).await)
                } else {
                    err_of(setup(&m.options).await)
                };
                assert!(failure.contains("systemctl enable: "), "{failure}");
                assert_eq!(enabled.exists(), !disabled);
                assert!(m.tools.join("loaded").exists());
            }
            m.unflag("fail-enable-reload");
        }
    });
}

#[test]
fn a_removal_leaves_nothing_to_start_again_when_the_stop_kills_it() {
    run(async {
        let m = systemd_machine();
        setup(&m.options).await.expect("setup");
        m.flag("fail-stop", "");
        let failure = err_of(remove(&m.options).await);
        assert!(failure.contains("systemctl stop: "), "{failure}");
        assert!(!m.plist.exists());
        assert!(!m.tools.join(format!("enabled-{DAEMON_UNIT}")).exists());
        m.unflag("fail-stop");
        remove(&m.options).await.expect("remove again");
        assert!(!m.tools.join("loaded").exists());
    });
}

#[test]
fn nothing_is_written_where_no_systemd_unit_can_be_installed() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let mut m = systemd_machine();
        let units = text(m.plist.parent().expect("folder"));
        let (manager, label) = (m.options.manager.clone(), m.options.label.clone());
        let elsewhere = format!("this user's systemd does not read units from {units}");
        for (manager, label, read, wanted) in [
            (
                Manager::Systemd("/nonexistent".into()),
                &*label,
                &*units,
                "does not answer: ",
            ),
            (
                manager.clone(),
                &label,
                "/elsewhere/systemd/user",
                &elsewhere,
            ),
            (
                manager.clone(),
                "fleet-*",
                &units,
                "\"fleet-*\" cannot name a systemd unit",
            ),
            (
                manager.clone(),
                "fleet-lab.watchdog",
                &units,
                "\"fleet-lab.watchdog\" cannot name a systemd unit",
            ),
        ] {
            m.options.manager = manager;
            m.options.label = label.to_string();
            m.flag("unit-path", read);
            let bad_label = wanted.ends_with("cannot name a systemd unit");
            let activate = bad_label.then_some("activate");
            for verb in ["setup", "update", "remove"].into_iter().chain(activate) {
                assert_eq!(run_service(Some(verb), &m.options, &err).await, 1);
                let error = errors.borrow_mut().pop().expect("error");
                assert!(error.starts_with("fleet setup: "), "{error}");
                assert!(error.contains(wanted), "{error}");
            }
            assert!(!m.options.data_dir.exists());
            assert!(!m.options.config_dir.exists());
        }
        assert!(unit_changes(&m, 0).is_empty());

        m.options.manager = Manager::Systemd("/nonexistent".into());
        m.options.label = label;
        assert_eq!(run_service(Some("activate"), &m.options, &err).await, 0);
        m.options.manager = manager;
        m.flag("unit-path", &units);
        assert_eq!(run_service(Some("setup"), &m.options, &err).await, 0);
        assert!(m.plist.exists());

        m.options.manager = Manager::Systemd("/nonexistent".into());
        assert_eq!(run_service(Some("activate"), &m.options, &err).await, 1);
        fs::write(&m.plist, "").expect("empty unit");
        assert_eq!(run_service(Some("activate"), &m.options, &err).await, 1);
    });
}

#[test]
fn a_label_of_a_unit_fleet_did_not_write_is_refused_and_nothing_changes() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        let units = m.plist.parent().expect("folder");
        m.flag("unit-path", &text(units));
        for (unit, other) in [
            (
                DAEMON_UNIT,
                "/usr/lib/systemd/user/com.tonours.fleet.service",
            ),
            (DAEMON_UNIT, &*text(&units.join("fleet-lab.service"))),
            (WATCHDOG_UNIT, &*text(&units.join("fleet-lab.service"))),
        ] {
            m.flag(&format!("other-{unit}"), other);
            for verb in ["setup", "update", "remove"] {
                assert_eq!(run_service(Some(verb), &m.options, &err).await, 1);
                let error = errors.borrow_mut().pop().expect("error");
                assert!(error.contains(other), "{error}");
            }
            m.unflag(&format!("other-{unit}"));
        }
        assert!(unit_changes(&m, 0).is_empty());
        assert!(!m.options.config_dir.exists());

        for unit in [DAEMON_UNIT, WATCHDOG_UNIT] {
            m.flag(&format!("other-{unit}"), &text(&units.join(unit)));
        }
        assert_eq!(run_service(Some("setup"), &m.options, &err).await, 0);
        assert_eq!(run_service(Some("remove"), &m.options, &err).await, 0);
    });
}

#[test]
fn a_unit_that_is_a_link_is_refused_and_nothing_changes() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        let units = m.plist.parent().expect("folder");
        m.flag("unit-path", &text(units));
        fs::create_dir_all(units).expect("units");
        let shared = m.home.join("shared.service");
        let definition = "[Service]\nExecStart=/usr/bin/other\n";
        fs::write(&shared, definition).expect("shared unit");
        let nowhere = m.home.join("nowhere");
        for unit in [DAEMON_UNIT, WATCHDOG_UNIT] {
            let file = units.join(unit);
            for target in [&shared, &nowhere] {
                symlink(target, &file).expect("link");
                m.flag(&format!("other-{unit}"), &text(&file));
                for verb in ["setup", "activate", "update", "remove"] {
                    assert_eq!(run_service(Some(verb), &m.options, &err).await, 1);
                    let error = errors.borrow_mut().pop().expect("error");
                    let wanted = format!("{} is a link", file.display());
                    assert!(error.contains(&wanted), "{error}");
                }
                assert_eq!(fs::read_link(&file).expect("kept link"), *target);
                fs::remove_file(&file).expect("unlink");
                m.unflag(&format!("other-{unit}"));
            }
        }
        assert!(unit_changes(&m, 0).is_empty());
        assert_eq!(fs::read_to_string(&shared).expect("shared"), definition);
        assert!(!nowhere.exists());
        assert!(!m.options.config_dir.exists());
    });
}

#[test]
fn a_running_unit_of_another_program_is_refused_and_nothing_changes() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        let units = m.plist.parent().expect("folder");
        m.flag("unit-path", &text(units));
        fs::create_dir_all(units).expect("units");
        for (unit, running) in [(DAEMON_UNIT, "loaded"), (WATCHDOG_UNIT, "loaded-watchdog")] {
            let file = units.join(unit);
            m.flag(&format!("other-{unit}"), &text(&file));
            m.flag(running, "77");
            for environment in [
                "",
                "Environment=\"FLEET_SERVICE_LABEL=com.tonours.fleet-try\"\n",
            ] {
                let backup = format!("[Service]\nExecStart=/usr/bin/backup\n{environment}");
                fs::write(&file, &backup).expect("unit");
                for verb in ["setup", "activate", "update", "remove"] {
                    assert_eq!(run_service(Some(verb), &m.options, &err).await, 1);
                    let error = errors.borrow_mut().pop().expect("error");
                    let wanted = format!("Fleet did not write {}", file.display());
                    assert!(error.contains(&wanted), "{error}");
                }
                assert_eq!(read(&file), backup);
            }
            assert_eq!(read(&m.tools.join(running)), "77");
            fs::remove_file(&file).expect("remove");
            m.unflag(running);
            m.unflag(&format!("other-{unit}"));
        }
        assert!(unit_changes(&m, 0).is_empty());
        assert!(!m.options.config_dir.exists());
    });
}

#[test]
fn a_running_unit_of_another_program_is_refused_once_its_file_was_moved_away() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        m.flag("unit-path", &text(m.plist.parent().expect("folder")));
        let known = m.tools.join("known");
        fs::create_dir_all(&known).expect("units systemd read");
        for (unit, running) in [(DAEMON_UNIT, "loaded"), (WATCHDOG_UNIT, "loaded-watchdog")] {
            let backup = "[Service]\nExecStart=/usr/bin/backup\nEnvironment=A=b\n";
            fs::write(known.join(unit), backup).expect("unit in memory");
            m.flag(running, "77");
            for verb in ["setup", "update", "remove"] {
                assert_eq!(run_service(Some(verb), &m.options, &err).await, 1);
                let error = errors.borrow_mut().pop().expect("error");
                let wanted = format!("{unit} runs a program Fleet did not start");
                assert!(error.contains(&wanted), "{error}");
            }
            assert_eq!(read(&m.tools.join(running)), "77");
            m.unflag(running);
            fs::remove_file(known.join(unit)).expect("forget");
        }
        assert!(unit_changes(&m, 0).is_empty());
        assert!(!m.options.config_dir.exists());
    });
}

#[test]
fn a_first_setup_taken_up_again_checks_the_units_that_came_since() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        m.flag("unit-path", &text(m.plist.parent().expect("folder")));
        let mut options = m.options.clone();
        options.root = options.data_dir.join("source");
        commit_version(&options.root, "v1");
        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        interrupt_activation_after_linking_skill(options.clone(), true).await;
        let journal = options.data_dir.join(".activation-rollback.json");
        assert!(journal.is_file() && !m.plist.exists());

        let foreign = "/etc/systemd/user/com.tonours.fleet.watchdog.service";
        m.flag(&format!("other-{WATCHDOG_UNIT}"), foreign);
        assert_eq!(run_service(Some("activate"), &options, &err).await, 1);
        let error = errors.borrow_mut().pop().expect("error");
        assert!(error.contains(foreign), "{error}");
        assert!(unit_changes(&m, 0).is_empty());
        assert!(journal.is_file());

        m.unflag(&format!("other-{WATCHDOG_UNIT}"));
        assert_eq!(run_service(Some("activate"), &options, &err).await, 0);
        assert!(m.plist.exists() && !journal.exists());
    });
}

#[test]
fn a_unit_is_replaced_whole_and_known_however_its_owner_lays_it_out() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        m.flag("unit-path", &text(m.plist.parent().expect("folder")));
        assert_eq!(run_service(Some("setup"), &m.options, &err).await, 0);
        let spaced = read(&m.plist).replace("Environment=", "  Environment = ");
        fs::write(&m.plist, &spaced).expect("lay out");
        let mut before = fs::File::open(&m.plist).expect("open");
        assert_eq!(run_service(Some("setup"), &m.options, &err).await, 0);
        let mut kept = String::new();
        before.read_to_string(&mut kept).expect("read");
        assert_eq!(kept, spaced, "the old file was not written over");
        assert_ne!(read(&m.plist), spaced);
        let units = fs::read_dir(m.plist.parent().expect("folder")).expect("folder");
        assert_eq!(units.count(), 1, "no temporary file is left");
        assert_eq!(run_service(Some("remove"), &m.options, &err).await, 0);
        assert!(errors.borrow().is_empty(), "{errors:?}");
    });
}

#[test]
fn a_path_no_unit_can_spell_is_refused_before_anything_is_written() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        m.flag("unit-path", &text(m.plist.parent().expect("folder")));
        let odd = m.home.join(OsString::from_vec(b"\xff".to_vec()));
        let change: [fn(&mut ServiceOptions) -> &mut PathBuf; 3] = [
            |options| &mut options.root,
            |options| &mut options.config_dir,
            |options| &mut options.data_dir,
        ];
        for path in change {
            let mut options = m.options.clone();
            *path(&mut options) = odd.clone();
            assert_eq!(run_service(Some("setup"), &options, &err).await, 1);
            let error = errors.borrow_mut().pop().expect("error");
            assert!(error.contains("which is not UTF-8"), "{error}");
        }
        assert!(!odd.exists() && !m.options.config_dir.exists() && !m.plist.exists());
        assert!(unit_changes(&m, 0).is_empty());
    });
}

#[test]
fn an_interrupted_activation_of_another_label_is_undone_only_in_units_of_fleet() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        m.flag("unit-path", &text(m.plist.parent().expect("folder")));
        let source = m.options.data_dir.join("source");
        commit_version(&source, "v1");
        let mut tried = m.options.clone();
        tried.root = source.clone();
        tried.label = "com.tonours.fleet-try".to_string();
        activate(&tried, true).await.expect("initial activation");
        commit_version(&source, "v2");
        fs::create_dir(m.home.join(".claude")).expect("create a skill home");
        interrupt_activation_after_linking_skill(tried.clone(), true).await;
        let journal = tried.data_dir.join(".activation-rollback.json");
        let mut rollback: serde_json::Value =
            serde_json::from_str(&read(&journal)).expect("rollback JSON");
        rollback["launchd_started"] = json!(true);
        fs::write(&journal, serde_json::to_vec(&rollback).expect("JSON")).expect("write journal");

        let unit = m.plist.with_file_name("com.tonours.fleet-try.service");
        let shared = m.home.join("shared.service");
        let definition = "[Service]\nExecStart=/usr/bin/other\n";
        fs::write(&shared, definition).expect("shared unit");
        let before = unit_changes(&m, 0).len();
        for linked in [true, false] {
            fs::remove_file(&unit).expect("unit");
            let wanted = if linked {
                symlink(&shared, &unit).expect("link");
                format!("{} is a link", unit.display())
            } else {
                fs::write(&unit, definition).expect("unit of another program");
                format!("Fleet did not write {}", unit.display())
            };
            assert_eq!(run_service(Some("activate"), &m.options, &err).await, 1);
            let error = errors.borrow_mut().pop().expect("error");
            assert!(error.contains(&wanted), "{error}");
            assert_eq!(read(&unit), definition);
            assert!(journal.is_file());
        }
        assert!(unit_changes(&m, before).is_empty());
    });
}

#[test]
fn activate_without_a_daemon_unit_leaves_a_foreign_watchdog_unit_alone() {
    run(async {
        let errors = RefCell::new(Vec::<String>::new());
        let err = |line: &str| errors.borrow_mut().push(line.to_string());
        let m = systemd_machine();
        let units = m.plist.parent().expect("folder");
        m.flag("unit-path", &text(units));
        fs::create_dir_all(units).expect("units");
        fs::create_dir_all(&m.options.config_dir).expect("config");
        fs::write(m.options.config_dir.join("fleet.toml"), "").expect("config");
        set_watchdog(&m, false);
        let foreign = "/etc/systemd/user/other.service";
        m.flag(&format!("other-{WATCHDOG_UNIT}"), foreign);

        assert_eq!(run_service(Some("activate"), &m.options, &err).await, 0);
        assert!(unit_changes(&m, 0).is_empty());

        fs::write(units.join(WATCHDOG_UNIT), "[Service]\n").expect("unit");
        assert_eq!(run_service(Some("activate"), &m.options, &err).await, 1);
        let error = errors.borrow_mut().pop().expect("error");
        assert!(error.contains(foreign), "{error}");
        assert!(unit_changes(&m, 0).is_empty());
    });
}

#[test]
fn a_first_systemd_install_that_fails_leaves_no_unit() {
    run(async {
        for (failure, wanted) in [
            ("no-socket", "did not answer status"),
            ("fail-start", "systemctl start: "),
            ("fail-enable", "systemctl enable: "),
        ] {
            let mut m = systemd_machine();
            m.options.health_ms = 600;
            m.flag(failure, "");
            let message = err_of(setup(&m.options).await);
            assert!(message.contains(wanted), "{message}");
            assert!(!m.plist.exists());
            assert!(!m.tools.join("loaded").exists(), "{failure}");
            assert!(!m.tools.join("known").join(DAEMON_UNIT).exists());
        }
    });
}

#[test]
fn a_systemd_setup_keeps_a_running_unit_it_could_not_put_back() {
    run(async {
        let m = systemd_machine();
        setup(&m.options).await.expect("first setup");
        let valid = read(&m.plist);
        let before = unit_changes(&m, 0).len();
        let cut = valid.split("[Install]").next().expect("start of the unit");
        for unit in [Some(cut), Some("[Service]\n[Install]\n"), None] {
            let wanted = match unit {
                Some(unit) => {
                    fs::write(&m.plist, unit).expect("damage the unit");
                    "is not a valid systemd unit"
                }
                None => {
                    fs::remove_file(&m.plist).expect("remove the unit");
                    "there is no unit to restore"
                }
            };
            let message = err_of(setup(&m.options).await);
            assert!(message.contains(wanted), "{message}");
            assert!(m.tools.join("loaded").exists());
        }
        assert!(unit_changes(&m, before).is_empty());
    });
}

#[test]
fn a_systemd_setup_refuses_a_root_no_unit_can_name_and_changes_nothing() {
    run(async {
        let mut m = systemd_machine();
        setup(&m.options).await.expect("first setup");
        let (previous, before) = (read(&m.plist), unit_changes(&m, 0).len());
        for name in ["root $HOME", "root\"", "root\nExecStartPre=x"] {
            m.options.root = root_with_binaries(&m, name);
            let message = err_of(setup(&m.options).await);
            assert!(message.contains("systemd"), "{message}");
            assert_eq!(read(&m.plist), previous);
            assert!(m.tools.join("loaded").exists());
        }
        assert!(unit_changes(&m, before).is_empty());
    });
}

#[test]
fn a_systemd_watchdog_follows_its_config_and_leaves_before_its_daemon() {
    run(async {
        let mut m = systemd_machine();
        m.options.label = "com.tonours.fleet-try".to_string();
        let units = m.home.join(".config/systemd/user");
        let watchdog = units.join("com.tonours.fleet-try.watchdog.service");
        activate(&m.options, true).await.expect("activate");
        assert!(!watchdog.exists());
        set_watchdog(&m, true);
        activate(&m.options, false).await.expect("install");
        let unit = read(&watchdog);
        let binary = text(&m.options.root.join("bin/fleet"));
        for line in [
            format!("ExecStart=\"{binary}\" watchdog"),
            "Environment=\"FLEET_SERVICE_LABEL=com.tonours.fleet-try\"".to_string(),
            format!(
                "Environment=\"FLEET_DATA_DIR={}\"",
                text(&m.options.data_dir)
            ),
            "Restart=always".to_string(),
        ] {
            assert!(unit.lines().any(|found| found == line), "{line}\n{unit}");
        }
        assert!(!unit.contains("KillMode"), "an evaluation ends with it");
        assert!(m.tools.join("loaded-watchdog").exists());
        let calls = unit_changes(&m, 0);
        assert_eq!(
            calls[calls.len() - 2..],
            [
                "enable com.tonours.fleet-try.watchdog.service",
                "start com.tonours.fleet-try.watchdog.service"
            ]
        );

        let before = unit_changes(&m, 0).len();
        activate(&m.options, false).await.expect("unchanged");
        assert!(unit_changes(&m, before).is_empty());

        remove(&m.options).await.expect("remove");
        assert_eq!(fs::read_dir(&units).expect("units").count(), 0);
        let watched = "com.tonours.fleet-try.watchdog.service";
        let daemon = "com.tonours.fleet-try.service";
        assert_eq!(
            unit_changes(&m, before),
            [
                format!("stop {watched}"),
                format!("disable {watched}"),
                "daemon-reload".to_string(),
                format!("disable {daemon}"),
                format!("stop {daemon}"),
                "daemon-reload".to_string(),
            ]
        );
    });
}

#[test]
fn a_systemd_watchdog_whose_removal_was_cut_short_is_removed_by_the_next_one() {
    run(async {
        let m = systemd_machine();
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        activate(&m.options, false).await.expect("watchdog");
        let (loaded, unit) = (
            m.tools.join("loaded-watchdog"),
            m.plist.with_file_name(WATCHDOG_UNIT),
        );
        assert!(loaded.exists());
        for verb in ["stop", "disable"] {
            m.flag(&format!("fail-{verb}"), " watchdog");
            assert!(remove(&m.options).await.is_err());
            assert!(unit.exists(), "{verb}");
            m.unflag(&format!("fail-{verb}"));
        }
        remove(&m.options).await.expect("remove");
        assert!(!loaded.exists());
        assert!(!unit.exists());
        assert!(!m.plist.exists());
    });
}

#[test]
fn a_systemd_watchdog_that_cannot_start_leaves_the_daemon_running_and_no_unit() {
    run(async {
        let m = systemd_machine();
        activate(&m.options, true).await.expect("activate");
        set_watchdog(&m, true);
        m.flag("fail-start", " watchdog");
        let failure = err_of(activate(&m.options, false).await);
        assert!(
            failure.contains("the watchdog job did not start; removed the new unit"),
            "{failure}"
        );
        assert!(!m.plist.with_file_name(WATCHDOG_UNIT).exists());
        assert!(m.tools.join("loaded").exists());
        m.unflag("fail-start");
        activate(&m.options, false).await.expect("retry");
        assert!(m.plist.with_file_name(WATCHDOG_UNIT).exists());
    });
}

#[test]
fn setup_resolves_relative_config_and_data_dirs_to_absolute_paths_in_the_service_unit() {
    run(async {
        let mut m = default_machine();
        let cwd = std::env::current_dir().expect("cwd");
        let relative = |target: &Path| {
            let mut rel = PathBuf::new();
            for _ in cwd.components().skip(1) {
                rel.push("..");
            }
            for part in target.components().skip(1) {
                rel.push(part);
            }
            assert!(!rel.is_absolute());
            rel
        };
        let rel_config = relative(&m.options.config_dir);
        let rel_data = relative(&m.options.data_dir);
        let expected_config = m.options.config_dir.clone();
        let expected_data = m.options.data_dir.clone();
        assert!(!expected_config.to_string_lossy().contains(".."));
        assert!(!expected_data.to_string_lossy().contains(".."));

        let from_env = fleet::service::setup::service_options(
            HashMap::from([
                (
                    "FLEET_CONFIG_DIR".into(),
                    rel_config.to_string_lossy().into_owned(),
                ),
                (
                    "FLEET_DATA_DIR".into(),
                    rel_data.to_string_lossy().into_owned(),
                ),
            ]),
            Rc::new(|_| {}),
        );
        assert_eq!(from_env.config_dir, expected_config);
        assert_eq!(from_env.data_dir, expected_data);

        m.options.config_dir = rel_config;
        m.options.data_dir = rel_data;
        activate(&m.options, true).await.expect("activate");
        let plist = fs::read_to_string(&m.plist).expect("plist");
        assert!(
            plist.contains(&format!(
                "<key>WorkingDirectory</key><string>{}</string>",
                expected_data.display()
            )),
            "{plist}"
        );
        assert!(
            plist.contains(&format!(
                "<key>FLEET_CONFIG_DIR</key><string>{}</string>",
                expected_config.display()
            )),
            "{plist}"
        );
        assert!(
            plist.contains(&format!(
                "<key>FLEET_DATA_DIR</key><string>{}</string>",
                expected_data.display()
            )),
            "{plist}"
        );

        let mut sm = systemd_machine();
        let sm_expected_data = sm.options.data_dir.clone();
        let sm_expected_config = sm.options.config_dir.clone();
        sm.options.config_dir = relative(&sm_expected_config);
        sm.options.data_dir = relative(&sm_expected_data);
        activate(&sm.options, true).await.expect("systemd activate");
        let unit = fs::read_to_string(&sm.plist).expect("systemd unit");
        assert!(
            unit.contains(&format!("WorkingDirectory={}", sm_expected_data.display())),
            "{unit}"
        );
        assert!(
            !unit
                .lines()
                .find(|line| line.starts_with("WorkingDirectory="))
                .expect("WorkingDirectory")
                .contains(".."),
            "{unit}"
        );

        let real_parent = m.home.join("real-parent");
        let real_sub = real_parent.join("sub");
        let real_target = real_parent.join("fleet-data");
        fs::create_dir_all(&real_sub).expect("real_sub");
        let symlink_holder = m.home.join("holder");
        fs::create_dir_all(&symlink_holder).expect("holder");
        let link = symlink_holder.join("run");
        std::os::unix::fs::symlink(&real_sub, &link).expect("symlink");
        let through_symlink = link.join("..").join("fleet-data");
        let from_symlink = fleet::service::setup::service_options(
            HashMap::from([(
                "FLEET_DATA_DIR".into(),
                through_symlink.to_string_lossy().into_owned(),
            )]),
            Rc::new(|_| {}),
        );
        let expected_symlink = fs::canonicalize(&real_parent)
            .expect("canon parent")
            .join("fleet-data");
        assert_eq!(from_symlink.data_dir, expected_symlink);
        assert_ne!(from_symlink.data_dir, symlink_holder.join("fleet-data"));
        assert!(!from_symlink.data_dir.to_string_lossy().contains(".."));
        let _ = real_target;
    });
}
