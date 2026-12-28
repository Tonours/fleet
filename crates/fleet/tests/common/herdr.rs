//! The `herdr` command line over a folder of state files that tests read and
//! change. A command answers from the test process, but the shell and the agent
//! of a pane are real processes, started by the program that was called.
//!
//! A pane starts one agent and is busy from then on: a test that needs another
//! agent opens another pane. `start-busy.json` makes a start answer it earlier.

use super::super::common::stub::{Call, Reply, append_line};
use super::is_alive;
use fleet::peer::native;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fmt::Display;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(20);

/// The shell of a pane: it starts the agent that `start.json` asks for, in a
/// group of its own, and ends with the test, which owns the socket.
pub const SHELL: &str = r#"#!/usr/bin/perl
my ($pane, $agent) = @ARGV;
my $dir = $ENV{FAKE_HERDR_DIR};
my $path = "$dir/owner.sock\0";
socket(my $owner, 1, 1, 0) or exit 0;
connect($owner, $^O eq 'darwin' ? pack('CCa*', 0, 1, $path) : pack('Sa*', 1, $path)) or exit 0;
my $started;
while (-e $dir) {
    vec(my $ended = '', fileno $owner, 1) = 1;
    exit 0 if select($ended, undef, undef, 0.02) > 0;
    waitpid(-1, 1);
    next if $started or !open my $file, '<', "$pane/start.json";
    my $start = do { local $/; <$file> };
    my $pid = fork // die "fork: $!";
    if (!$pid) {
        setpgrp(0, 0);
        exec $agent, '__agent', $pane, $start;
        exit 127;
    }
    $started = 1;
    open my $log, '>>', "$dir/pids.jsonl";
    print $log qq({"role":"__agent","pid":$pid}\n);
    close $log;
    open my $draft, '>', "$pane/agent-pid.json.$$.tmp";
    print $draft qq({"pid":$pid});
    close $draft;
    rename "$pane/agent-pid.json.$$.tmp", "$pane/agent-pid.json";
}
"#;

/// What a command prints, or the reply that ends it early.
type Said = Result<String, Reply>;

fn succeed(result: Value) -> Said {
    Ok(format!(
        "{}\n",
        json!({ "id": "cli:fake", "result": result })
    ))
}

fn fail<T>(code: &str, message: impl Display) -> Result<T, Reply> {
    let error = json!({ "code": code, "message": message.to_string() });
    Err(Reply {
        stderr: format!("{}\n", json!({ "error": error, "id": "cli:fake" })),
        status: 1,
        ..Reply::default()
    })
}

fn usage<T>(message: impl Display) -> Result<T, Reply> {
    Err(Reply {
        stderr: format!("error: {message}\n"),
        status: 2,
        ..Reply::default()
    })
}

fn read_json(path: PathBuf) -> Value {
    let text = fs::read(path).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or(Value::Null)
}

/// Readers never see half a file, and two writers never share a draft.
pub fn write_json(path: &Path, value: &Value) {
    let folder = path.parent().expect("the folder of a state file");
    let draft = tempfile::NamedTempFile::new_in(folder).expect("create a state file");
    fs::write(&draft, value.to_string()).expect("write a state file");
    draft.persist(path).expect("publish a state file");
}

#[derive(Default)]
struct Args {
    positional: Vec<String>,
    flags: HashMap<String, Vec<String>>,
    /// After `--`.
    rest: Vec<String>,
}

impl Args {
    fn flag(&self, name: &str) -> Option<&str> {
        self.flags.get(name)?.last().map(String::as_str)
    }

    fn number(&self, name: &str) -> Option<u64> {
        self.flag(name).map(|text| text.parse().unwrap_or(0))
    }
}

/// How many positional arguments a command takes, its flags with a value and
/// its flags without one.
type Shape = (
    Option<usize>,
    &'static [&'static str],
    &'static [&'static str],
);

fn shape(command: &str) -> Option<Shape> {
    const FOCUS: &[&str] = &["--focus", "--no-focus"];
    Some(match command {
        "workspace create" => (Some(0), &["--cwd", "--label", "--env"], FOCUS),
        "tab create" => (
            Some(0),
            &["--workspace", "--cwd", "--label", "--env"],
            FOCUS,
        ),
        "workspace list" => (Some(0), &[], &[]),
        "workspace close" | "pane close" | "tab close" | "agent get" => (Some(1), &[], &[]),
        "pane list" => (Some(0), &["--workspace"], &[]),
        "pane process-info" => (Some(0), &["--pane"], &["--current"]),
        "tab rename" | "pane run" => (Some(2), &[], &[]),
        "agent start" => (Some(1), &["--kind", "--pane", "--timeout"], &[]),
        "agent prompt" => (Some(2), &["--until", "--timeout"], &["--wait"]),
        "agent read" => (Some(1), &["--source", "--lines", "--format"], &[]),
        "agent send-keys" => (None, &[], &[]),
        _ => return None,
    })
}

fn parse(command: &str, (count, values, switches): Shape, given: &[String]) -> Result<Args, Reply> {
    let mut args = Args::default();
    let mut given = given.iter();
    while let Some(arg) = given.next() {
        if arg == "--" && command == "agent start" {
            args.rest = given.cloned().collect();
            break;
        }
        if !arg.starts_with("--") {
            args.positional.push(arg.clone());
            continue;
        }
        let seen = args.flags.entry(arg.clone()).or_default();
        if values.contains(&arg.as_str()) {
            let Some(value) = given.next() else {
                return usage(format!("a value is required for '{arg}'"));
            };
            seen.push(value.clone());
        } else if !switches.contains(&arg.as_str()) {
            return usage(format!("unexpected argument '{arg}' found"));
        }
    }
    match count {
        Some(count) if count != args.positional.len() => {
            usage(format!("expected {count} positional arguments"))
        }
        _ => Ok(args),
    }
}

/// The options of the commands that herdr parses by hand.
/// Only `pane report-metadata` takes a value that starts with a dash.
fn options(given: &[String], names: &[&str], dashes: bool) -> Result<Args, Reply> {
    let unknown = |arg: &str| {
        Err(Reply {
            stdout: format!("unknown option: {arg}\n"),
            status: 2,
            ..Reply::default()
        })
    };
    let mut args = Args::default();
    for pair in given.chunks(2) {
        if !names.contains(&pair[0].as_str()) {
            return unknown(&pair[0]);
        }
        match pair.get(1) {
            None => return usage(format!("a value is required for '{}'", pair[0])),
            Some(value) if !dashes && value.starts_with('-') => return unknown(value),
            Some(value) => args
                .flags
                .entry(pair[0].clone())
                .or_default()
                .push(value.clone()),
        }
    }
    Ok(args)
}

pub struct Herdr {
    /// Held by a command that changes the workspaces: one at a time, as in the server.
    changing: Mutex<()>,
    /// The program of a shell, then the one of an agent.
    programs: [String; 2],
}

impl Herdr {
    pub fn new(programs: [String; 2]) -> Herdr {
        Herdr {
            changing: Mutex::default(),
            programs,
        }
    }

    pub fn answer(&self, call: &mut Call) -> Reply {
        let dir = PathBuf::from(&call.env["FAKE_HERDR_DIR"]);
        append_line(
            &dir.join("calls.jsonl"),
            &json!({ "argv": call.argv }).to_string(),
        );
        match self.run(&Folder(dir), call) {
            Ok(stdout) => Reply {
                stdout,
                ..Reply::default()
            },
            Err(reply) => reply,
        }
    }

    fn run(&self, dir: &Folder, call: &mut Call) -> Said {
        let mut args = call.argv.clone();
        if args.first().is_some_and(|arg| arg == "--session") {
            if args.get(1).is_none_or(String::is_empty) {
                return usage("a value is required for '--session'");
            }
            args.drain(..2);
        }
        if args.first().is_some_and(|arg| arg == "--version") {
            let version = dir.field("version.json", "version");
            return Ok(format!("herdr {}\n", version.as_str().unwrap_or("0.9.0")));
        }
        if args == ["status"] {
            return Ok(dir.status());
        }
        let command = args[..args.len().min(2)].join(" ");
        let shape = shape(&command);
        let by_hand = [
            "notification show",
            "agent focus",
            "pane report-metadata",
            "plugin pane",
        ];
        if shape.is_none() && !by_hand.contains(&command.as_str()) {
            return usage(format!("unrecognized subcommand '{command}'"));
        }
        if dir.has("server-down") {
            return fail("server_not_running", "herdr server is not running");
        }
        match dir.field("output-mode.json", "mode").as_str() {
            Some("garbage") => return Ok("not json\n".into()),
            Some("exit2") => return usage("forced usage error"),
            Some("hang") => {
                while dir.0.exists() {
                    std::thread::sleep(POLL);
                }
                return Ok(String::new());
            }
            Some("self-kill") => {
                native::kill(call.pid, libc::SIGKILL).expect("kill the caller");
                return Ok(String::new());
            }
            _ => {}
        }
        let given = &args[2..];
        let Some(shape) = shape else {
            return match command.as_str() {
                "notification show" => dir.show_notification(given),
                "agent focus" => dir.focus(given),
                "pane report-metadata" => dir.report_metadata(given),
                _ => dir.open_plugin_pane(given),
            };
        };
        let args = parse(&command, shape, given)?;
        let named = || args.positional[0].as_str();
        let changes = [
            "workspace create",
            "workspace close",
            "pane close",
            "tab create",
            "tab close",
        ];
        let _changing = changes
            .contains(&command.as_str())
            .then(|| self.changing.lock().unwrap_or_else(PoisonError::into_inner));
        match command.as_str() {
            "workspace create" => self.create_workspace(dir, call, &args),
            "tab create" => self.create_tab(dir, call, &args),
            "workspace list" => dir.list_workspaces(),
            "workspace close" => dir.close_workspace(named()),
            "pane list" => dir.list_panes(args.flag("--workspace").unwrap_or("")),
            "pane close" => dir.close_pane(named()),
            "pane run" => dir.run_in_pane(named()),
            "pane process-info" => dir.process_info(args.flag("--pane").unwrap_or("")),
            "tab close" => dir.close_tab(named()),
            "tab rename" => succeed(json!({
                "type": "tab_info",
                "tab": { "tab_id": named(), "label": args.positional[1] },
            })),
            "agent start" => dir.start_agent(&args),
            "agent get" => dir.get_agent(named()),
            "agent prompt" => dir.prompt(&args),
            "agent read" => dir.read(&args),
            _ => dir.send_keys(&args.positional),
        }
    }

    fn create_workspace(&self, dir: &Folder, call: &mut Call, args: &Args) -> Said {
        let mut state = dir.state();
        let number = take_number(&mut state);
        let id = format!("w{number}");
        let mut entry = json!({
            "workspaceId": id,
            "tabId": format!("{id}:t1"),
            "paneId": format!("{id}:p1"),
            "cwd": args.flag("--cwd").unwrap_or(&call.cwd),
            "label": args.flag("--label").map_or_else(|| format!("workspace {number}"), str::to_string),
        });
        self.start_shell(dir, call, &mut entry, args)?;
        let created = json!({
            "type": "workspace_created",
            "workspace": {
                "workspace_id": id, "label": entry["label"], "number": number, "focused": false,
            },
            "tab": { "tab_id": entry["tabId"], "workspace_id": id },
            "root_pane": { "pane_id": entry["paneId"], "workspace_id": id, "tab_id": entry["tabId"] },
        });
        state["workspaces"][&id] = entry;
        dir.save(&state);
        succeed(created)
    }

    fn create_tab(&self, dir: &Folder, call: &mut Call, args: &Args) -> Said {
        let mut state = dir.state();
        let id = args.flag("--workspace").unwrap_or("");
        if workspace(&state, id).is_none() {
            return fail("workspace_not_found", format!("workspace {id} not found"));
        }
        let number = take_number(&mut state);
        let mut entry = json!({
            "workspaceId": id,
            "tabOf": id,
            "tabId": format!("{id}:t{number}"),
            "paneId": format!("{id}:p{number}"),
            "cwd": args.flag("--cwd").unwrap_or(&call.cwd),
            "label": args.flag("--label").map_or_else(|| format!("tab {number}"), str::to_string),
        });
        self.start_shell(dir, call, &mut entry, args)?;
        let created = json!({
            "type": "tab_created",
            "tab": { "tab_id": entry["tabId"], "workspace_id": id, "label": entry["label"] },
            "root_pane": { "pane_id": entry["paneId"], "workspace_id": id, "tab_id": entry["tabId"] },
        });
        state["workspaces"][format!("{id}#{number}")] = entry;
        dir.save(&state);
        succeed(created)
    }

    fn start_shell(
        &self,
        dir: &Folder,
        call: &mut Call,
        entry: &mut Value,
        args: &Args,
    ) -> Result<(), Reply> {
        let env = args.flags.get("--env").cloned().unwrap_or_default();
        if let Some(pair) = env.iter().find(|pair| pair.find('=').unwrap_or(0) < 1) {
            return usage(format!("invalid --env '{pair}'"));
        }
        let pane = dir.pane(entry);
        fs::create_dir_all(&pane).expect("create the folder of a pane");
        let [shell, agent] = self.programs.clone();
        let argv = [shell, pane.display().to_string(), agent];
        let pid = call.spawn(entry["cwd"].as_str().expect("a folder"), &env, &argv);
        append_line(
            &dir.0.join("pids.jsonl"),
            &json!({ "role": "__shell", "pid": pid }).to_string(),
        );
        entry["shellPid"] = json!(pid);
        Ok(())
    }
}

fn take_number(state: &mut Value) -> i64 {
    let number = state["next"].as_i64().expect("the next number");
    state["next"] = json!(number + 1);
    number
}

fn entries(state: &Value) -> &Map<String, Value> {
    state["workspaces"].as_object().expect("the workspaces")
}

/// The workspaces and tabs whose own pane is open.
fn open(state: &Value) -> impl Iterator<Item = &Value> {
    entries(state)
        .values()
        .filter(|entry| !is_true(&entry["rootClosed"]))
}

fn is_true(value: &Value) -> bool {
    value.as_bool() == Some(true)
}

/// A workspace, not one of the tabs kept beside them.
fn workspace<'a>(state: &'a Value, id: &str) -> Option<&'a Value> {
    entries(state)
        .get(id)
        .filter(|entry| entry["tabOf"].is_null())
}

fn kept_tabs(entry: &Value) -> &[Value] {
    entry["tabs"].as_array().map_or(&[], Vec::as_slice)
}

fn remove(state: &mut Value, key: &str) {
    let entries = state["workspaces"].as_object_mut().expect("the workspaces");
    entries.shift_remove(key);
}

/// Like herdr, closing the last pane closes its workspace.
fn drop_empty(state: &mut Value, id: &str) {
    let entry = &state["workspaces"][id];
    let has_tabs = entries(state).values().any(|other| other["tabOf"] == id);
    if is_true(&entry["rootClosed"]) && kept_tabs(entry).is_empty() && !has_tabs {
        remove(state, id);
    }
}

/// The folder of the state files, `FAKE_HERDR_DIR`.
struct Folder(PathBuf);

impl Folder {
    fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }

    fn field(&self, file: &str, name: &str) -> Value {
        read_json(self.0.join(file))[name].take()
    }

    fn state(&self) -> Value {
        match fs::read(self.0.join("state.json")) {
            Ok(text) => serde_json::from_slice(&text).expect("the whole state of the workspaces"),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                json!({ "next": 1, "workspaces": {} })
            }
            Err(error) => panic!("read the state of the workspaces: {error}"),
        }
    }

    fn save(&self, state: &Value) {
        write_json(&self.0.join("state.json"), state);
    }

    fn log(&self, file: &str, entry: &Value) {
        append_line(&self.0.join(file), &entry.to_string());
    }

    fn pane(&self, entry: &Value) -> PathBuf {
        let id = entry["paneId"].as_str().expect("a pane id");
        self.0.join(id.replace(':', "_"))
    }

    fn agent(&self, entry: &Value) -> Value {
        read_json(self.pane(entry).join("agent.json"))
    }

    /// The open workspace or tab whose pane, or live agent, is `target`.
    fn find(&self, target: &str) -> Option<Value> {
        let state = self.state();
        let named = |entry: &&Value| {
            self.running(entry)
                .is_some_and(|agent| agent["name"] == target)
        };
        open(&state)
            .find(|entry| entry["paneId"] == target)
            .or_else(|| open(&state).find(named))
            .cloned()
    }

    /// The agent of a pane, until its process ends.
    fn running(&self, entry: &Value) -> Option<Value> {
        let agent = self.agent(entry);
        agent["pid"].as_i64().is_some_and(is_alive).then_some(agent)
    }

    /// Whether a pane started an agent of this name that has not ended.
    fn keeps(&self, entry: &Value, name: &str) -> bool {
        read_json(self.pane(entry).join("start.json"))["name"] == name
            && self.agent(entry)["pid"].as_i64().is_none_or(is_alive)
    }

    fn live_agent(&self, target: &str) -> Result<(Value, Value), Reply> {
        let found = self.find(target);
        match found.and_then(|entry| Some((self.running(&entry)?, entry))) {
            Some((agent, entry)) => Ok((entry, agent)),
            None => fail(
                "agent_not_found",
                format!("agent target {target} not found"),
            ),
        }
    }

    fn status(&self) -> String {
        let server = if self.has("server-down") {
            "  status: not running"
        } else {
            "  status: running\n  version: 0.9.0"
        };
        format!(
            "client:\n  version: 0.9.0\n  channel: stable\n  protocol: 22\n\nserver:\n{server}\n  socket: /tmp/fake-herdr.sock\n\nupdate:\n  restart_needed: no\n"
        )
    }

    fn list_workspaces(&self) -> Said {
        let state = self.state();
        let workspaces: Vec<Value> = entries(&state)
            .values()
            .filter(|entry| entry["tabOf"].is_null())
            .map(|entry| json!({ "workspace_id": entry["workspaceId"], "label": entry["label"] }))
            .collect();
        succeed(json!({ "type": "workspace_list", "workspaces": workspaces }))
    }

    fn close_workspace(&self, id: &str) -> Said {
        let mut state = self.state();
        if workspace(&state, id).is_none() {
            return fail("workspace_not_found", format!("workspace {id} not found"));
        }
        if self.has("close-error") {
            return fail("server_not_running", "herdr server is not running");
        }
        let closed: Vec<String> = entries(&state)
            .iter()
            .filter(|(key, entry)| *key == id || entry["tabOf"] == id)
            .map(|(key, _)| key.clone())
            .collect();
        for key in closed {
            self.kill(&state["workspaces"][&key]);
            remove(&mut state, &key);
        }
        self.save(&state);
        let delay = self.field("close-delay.json", "ms").as_u64();
        std::thread::sleep(Duration::from_millis(delay.unwrap_or(0)));
        succeed(json!({ "type": "ok" }))
    }

    /// Kills the shell of a pane with its group, then its agent.
    fn kill(&self, entry: &Value) {
        let pane = self.pane(entry);
        let started = read_json(pane.join("agent-pid.json"))["pid"].as_i64();
        let shell = entry["shellPid"].as_i64();
        let agent = self.agent(entry)["pid"].as_i64();
        for (pid, group) in [
            (shell, true),
            (shell, false),
            (agent, true),
            (started, true),
            (started, false),
        ] {
            let Some(pid) = pid.filter(|pid| *pid > 1) else {
                continue;
            };
            let target = if group { -pid } else { pid };
            let _ = native::kill(target as i32, libc::SIGKILL);
        }
    }

    fn run_in_pane(&self, id: &str) -> Said {
        if self.find(id).is_none() {
            return fail("pane_not_found", format!("pane {id} not found"));
        }
        succeed(json!({ "type": "ok" }))
    }

    fn close_pane(&self, id: &str) -> Said {
        let mut state = self.state();
        let holds = |entry: &Value| {
            (entry["paneId"] == id && !is_true(&entry["rootClosed"]))
                || kept_tabs(entry).iter().any(|tab| tab["paneId"] == id)
        };
        let Some(key) = entries(&state)
            .iter()
            .find(|(_, entry)| holds(entry))
            .map(|(key, _)| key.clone())
        else {
            return fail("pane_not_found", format!("pane {id} not found"));
        };
        let entry = state["workspaces"][&key].clone();
        if entry["paneId"] != id {
            self.forget_tab(&mut state, &key, id);
        } else if entry["tabOf"].is_null() {
            self.kill(&entry);
            state["workspaces"][&key]["rootClosed"] = json!(true);
            drop_empty(&mut state, &key);
        } else {
            self.close_entry(&mut state, &key);
        }
        self.save(&state);
        succeed(json!({ "type": "ok" }))
    }

    /// Drops a tab that the test wrote in the state, without a process.
    fn forget_tab(&self, state: &mut Value, key: &str, pane: &str) {
        let tabs = state["workspaces"][key]["tabs"].as_array_mut();
        tabs.expect("the tabs").retain(|tab| tab["paneId"] != pane);
        drop_empty(state, key);
    }

    fn close_entry(&self, state: &mut Value, key: &str) {
        let tab = state["workspaces"][key].clone();
        self.kill(&tab);
        remove(state, key);
        drop_empty(state, tab["tabOf"].as_str().expect("a workspace"));
    }

    /// Closes the one pane that a tab has here.
    fn close_tab(&self, id: &str) -> Said {
        let state = self.state();
        let kept = entries(&state).values().flat_map(kept_tabs);
        match open(&state).chain(kept).find(|tab| tab["tabId"] == id) {
            Some(tab) => self.close_pane(tab["paneId"].as_str().expect("a pane id")),
            None => fail("tab_not_found", format!("tab {id} not found")),
        }
    }

    fn list_panes(&self, id: &str) -> Said {
        let state = self.state();
        let Some(entry) = workspace(&state, id) else {
            return fail("workspace_not_found", "workspace not found");
        };
        let pane = |shown: &Value, agent: Value| {
            let mut pane = json!({
                "pane_id": shown["paneId"], "tab_id": shown["tabId"], "workspace_id": id,
            });
            if !agent.is_null() {
                pane["agent"] = agent;
            }
            pane
        };
        let kind = |entry: &Value| self.running(entry).unwrap_or_default()["kind"].take();
        let mut panes = Vec::new();
        if !is_true(&entry["rootClosed"]) {
            panes.push(pane(entry, kind(entry)));
        }
        panes.extend(
            kept_tabs(entry)
                .iter()
                .map(|tab| pane(tab, tab["agent"].clone())),
        );
        let created = entries(&state).values().filter(|tab| tab["tabOf"] == id);
        panes.extend(created.map(|tab| pane(tab, kind(tab))));
        succeed(json!({ "type": "pane_list", "panes": panes }))
    }

    fn process_info(&self, id: &str) -> Said {
        let forced = read_json(self.0.join("process-info-error.json"));
        if let Some(code) = forced["code"].as_str()
            && (forced["pane"].is_null() || forced["pane"] == id)
        {
            if is_true(&forced["afterTab"]) {
                until(Duration::from_secs(10), || {
                    let state = self.state();
                    let mut opened = entries(&state).values();
                    opened.any(|entry| !entry["tabOf"].is_null()).then_some(())
                });
            }
            return fail(code, forced["message"].as_str().unwrap_or(code));
        }
        let told = |shell: &Value, group: Value, processes: Value| {
            succeed(json!({
                "type": "pane_process_info",
                "process_info": {
                    "pane_id": id,
                    "shell_pid": shell,
                    "foreground_process_group_id": group,
                    "foreground_processes": processes,
                },
            }))
        };
        let state = self.state();
        let written = entries(&state)
            .values()
            .flat_map(kept_tabs)
            .find(|tab| tab["paneId"] == id);
        if let Some(tab) = written {
            let shell = json!(tab["shellPid"].as_i64().unwrap_or(9_999_901));
            let group = if is_true(&tab["idle"]) {
                shell.clone()
            } else {
                json!(200)
            };
            let name = tab["process"].as_str().unwrap_or("zsh");
            return told(&shell, group, json!([{ "pid": shell, "name": name }]));
        }
        let Some(entry) = self.find(id).filter(|entry| entry["paneId"] == id) else {
            return fail("pane_not_found", "pane not found");
        };
        let agent = self.agent(&entry)["pid"].take();
        let report = read_json(self.0.join("pane-report.json"));
        let shell = [
            report.get("shellPid"),
            entry.get("reportedShellPid"),
            entry.get("shellPid"),
        ]
        .into_iter()
        .flatten()
        .next()
        .expect("the shell of a pane");
        let front = match report.get("foreground") {
            Some(Value::String(who)) if who == "shell" => shell.clone(),
            Some(pid) => pid.clone(),
            None if agent.as_i64().is_some_and(is_alive) => agent,
            None => shell.clone(),
        };
        let name = if front == *shell { "zsh" } else { "node" };
        let processes = if front.is_null() {
            json!([])
        } else {
            json!([{ "pid": front, "name": name }])
        };
        told(shell, front, processes)
    }

    fn start_agent(&self, args: &Args) -> Said {
        let (name, id) = (&args.positional[0], args.flag("--pane").unwrap_or(""));
        let Some(entry) = self.find(id).filter(|entry| entry["paneId"] == id) else {
            return fail("pane_not_found", "pane not found");
        };
        let timeout = args.number("--timeout").unwrap_or(30_000);
        if !(1..=300_000).contains(&timeout) {
            return usage("invalid --timeout");
        }
        let pane = self.pane(&entry);
        let start = pane.join("start.json");
        let kind = args.flag("--kind");
        {
            // One start at a time takes a pane and a name, as in the server.
            static STARTING: Mutex<()> = Mutex::new(());
            let _starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
            let refusals = self.field("start-busy.json", "remaining").as_i64();
            let refusals = refusals.filter(|remaining| *remaining > 0);
            if let Some(remaining) = refusals {
                write_json(
                    &self.0.join("start-busy.json"),
                    &json!({ "remaining": remaining - 1 }),
                );
            }
            if refusals.is_some() || start.exists() {
                return fail(
                    "agent_pane_busy",
                    format!("agent target pane {id} is not an available shell"),
                );
            }
            let state = self.state();
            if open(&state).any(|other| self.keeps(other, name)) {
                return fail("agent_name_taken", format!("agent name {name} is taken"));
            }
            if let Some(shown) = self.field("start-mode.json", "screen").as_str() {
                let mut screen = fs::read_to_string(pane.join("screen.txt")).unwrap_or_default();
                screen.push_str(shown);
                fs::write(pane.join("screen.txt"), screen).expect("write the screen");
            }
            write_json(
                &start,
                &json!({ "name": name, "kind": kind, "args": args.rest }),
            );
        }
        let agent = until(Duration::from_millis(timeout), || {
            Some(self.agent(&entry)).filter(|agent| !agent.is_null())
        });
        let Some(agent) = agent else {
            return fail("timeout", format!("agent {name} did not start"));
        };
        until(Duration::from_secs(10), || {
            let held = self.field("start-reply-delay.json", "hold");
            (!is_true(&held)).then_some(())
        });
        let delay = self.field("start-reply-delay.json", "ms").as_u64();
        std::thread::sleep(Duration::from_millis(delay.unwrap_or(0)));
        if agent["status"] == "blocked" {
            return fail("agent_not_ready", format!("agent {name} is blocked"));
        }
        let mut argv = vec![json!(kind)];
        argv.extend(args.rest.iter().map(|arg| json!(arg)));
        succeed(json!({ "type": "agent_started", "agent": info(&entry, &agent), "argv": argv }))
    }

    fn get_agent(&self, target: &str) -> Said {
        let (entry, agent) = self.live_agent(target)?;
        succeed(json!({ "type": "agent_info", "agent": info(&entry, &agent) }))
    }

    fn prompt(&self, args: &Args) -> Said {
        let (target, text) = (&args.positional[0], &args.positional[1]);
        let (entry, agent) = self.live_agent(target)?;
        if agent["status"] == "blocked" {
            return fail("agent_blocked", format!("agent {target} is blocked"));
        }
        let inbox = self.pane(&entry).join("inbox.jsonl");
        append_line(&inbox, &json!({ "prompt": text }).to_string());
        if !args.flags.contains_key("--wait") {
            return succeed(json!({ "type": "agent_prompted", "agent": info(&entry, &agent) }));
        }
        let resets = ["/clear", "/new"].contains(&text.as_str());
        if resets && self.field("reset-mode.json", "mode") == "stall" {
            return fail(
                "agent_prompt_stalled",
                format!("agent {target} never showed working"),
            );
        }
        let timeout = Duration::from_millis(args.number("--timeout").unwrap_or(600_000));
        let typed = fs::read_to_string(inbox).expect("the inbox");
        let typed = typed.lines().count() as u64;
        let Some(settled) = until(timeout, || self.settled(&entry, typed)) else {
            return fail("timeout", format!("agent {target} did not settle"));
        };
        let info = info(&entry, &settled);
        if self.field("prompt-shape.json", "shape") == "matched" {
            return succeed(json!({
                "type": "wait_matched",
                "event": {
                    "event": "pane_agent_status_changed",
                    "data": { "pane_id": info["pane_id"], "agent_status": info["agent_status"] },
                },
            }));
        }
        succeed(json!({ "type": "agent_prompted", "agent": info }))
    }

    /// The agent once it is done with the first `typed` lines of its inbox: the
    /// end of an earlier prompt is not enough.
    fn settled(&self, entry: &Value, typed: u64) -> Option<Value> {
        let agent = self.agent(entry);
        (agent["read"].as_u64()? >= typed && agent["status"] != "working").then_some(agent)
    }

    /// The agent once its status changed since `before`.
    fn moved_on(&self, entry: &Value, before: &Value) -> Option<Value> {
        let agent = self.agent(entry);
        (agent["seq"].as_i64()? > before["seq"].as_i64()?).then_some(agent)
    }

    fn read(&self, args: &Args) -> Said {
        let target = &args.positional[0];
        let Some(entry) = self.find(target) else {
            return fail(
                "agent_not_found",
                format!("agent target {target} not found"),
            );
        };
        let source = args.flag("--source").unwrap_or("visible");
        if !["visible", "recent", "recent-unwrapped", "detection"].contains(&source) {
            return usage(format!("invalid value '{source}' for '--source'"));
        }
        let pane = self.pane(&entry);
        let screen = fs::read_to_string(pane.join("screen.txt")).unwrap_or_default();
        let mut rows: Vec<String> = screen
            .split('\n')
            .filter(|row| !row.is_empty())
            .map(str::to_string)
            .collect();
        let shown = match self.agent(&entry)["kind"].as_str() {
            Some("claude") => Some(("❯", "─".repeat(20))),
            Some("codex") => Some(("»", String::new())),
            _ => None,
        };
        if let Some((marker, edge)) = shown.filter(|_| source == "visible") {
            let draft = read_json(pane.join("draft.json"))["text"].take();
            let line = format!("{marker} {}", draft.as_str().unwrap_or(""));
            rows.extend([edge.clone(), line.trim_end().to_string(), edge]);
        }
        let wanted = args.number("--lines").unwrap_or(50) as usize;
        let from = if wanted == 0 {
            0
        } else {
            rows.len().saturating_sub(wanted)
        };
        Ok(rows[from..].join("\n"))
    }

    fn send_keys(&self, given: &[String]) -> Said {
        let [target, keys @ ..] = given else {
            return usage("expected a target and keys");
        };
        if target.is_empty() || keys.is_empty() {
            return usage("expected a target and keys");
        }
        let (entry, agent) = self.live_agent(target)?;
        for key in keys {
            append_line(
                &self.pane(&entry).join("inbox.jsonl"),
                &json!({ "key": key }).to_string(),
            );
        }
        if agent["status"] == "working" {
            until(Duration::from_millis(500), || self.moved_on(&entry, &agent));
        }
        succeed(json!({ "type": "ok" }))
    }

    fn show_notification(&self, given: &[String]) -> Said {
        let Some((title, rest)) = given.split_first() else {
            return usage("a title is required");
        };
        let flags = options(rest, &["--body", "--sound", "--position"], false)?;
        let sound = flags.flag("--sound");
        if let Some(sound) = sound.filter(|sound| !["none", "done", "request"].contains(sound)) {
            return usage(format!("invalid value '{sound}' for '--sound'"));
        }
        while self.has("hold-notification") {
            std::thread::sleep(POLL);
        }
        if self.has("notification-fails") {
            return fail("notification_failed", "cannot show the notification");
        }
        self.log(
            "notifications.jsonl",
            &json!({ "title": title, "body": flags.flag("--body"), "sound": sound }),
        );
        Ok("notification shown\n".into())
    }

    fn focus(&self, given: &[String]) -> Said {
        let [target] = given else {
            return usage("expected one target");
        };
        if target.starts_with('-') {
            return usage("expected one target");
        }
        if self.find(target).is_none() {
            return fail(
                "agent_not_found",
                format!("agent target {target} not found"),
            );
        }
        if self.has("focus-fails") {
            return fail("focus_failed", "cannot focus the agent");
        }
        self.log("focus.jsonl", &json!({ "target": target }));
        Ok("focused\n".into())
    }

    fn open_plugin_pane(&self, given: &[String]) -> Said {
        let verb = given.first().map_or("undefined", String::as_str);
        if verb != "open" {
            return usage(format!("unrecognized subcommand 'plugin pane {verb}'"));
        }
        let rest: Vec<String> = given[1..]
            .iter()
            .filter(|arg| !["--focus", "--no-focus"].contains(&arg.as_str()))
            .cloned()
            .collect();
        let flags = options(
            &rest,
            &["--plugin", "--entrypoint", "--placement", "--workspace"],
            false,
        )?;
        let (Some(plugin), Some(entrypoint)) = (flags.flag("--plugin"), flags.flag("--entrypoint"))
        else {
            return usage("--plugin and --entrypoint are required");
        };
        if self.has("plugin-pane-fails") {
            return fail("plugin_not_found", format!("plugin {plugin} not found"));
        }
        let id = flags.flag("--workspace").unwrap_or("w0");
        succeed(json!({
            "type": "plugin_pane_opened",
            "plugin_pane": {
                "plugin_id": plugin,
                "entrypoint": entrypoint,
                "pane": { "pane_id": format!("{id}:board"), "tab_id": format!("{id}:board-tab") },
            },
        }))
    }

    fn report_metadata(&self, given: &[String]) -> Said {
        let Some((pane, rest)) = given
            .split_first()
            .filter(|(pane, _)| !pane.starts_with('-'))
        else {
            return usage("a pane id is required");
        };
        let flags = options(
            rest,
            &[
                "--source",
                "--seq",
                "--ttl-ms",
                "--agent",
                "--display-agent",
                "--token",
            ],
            true,
        )?;
        let mut report = json!({ "pane": pane, "tokens": {} });
        for token in flags.flags.get("--token").into_iter().flatten() {
            match token.split_once('=') {
                Some((name, value)) if !name.is_empty() => report["tokens"][name] = json!(value),
                _ => return usage(format!("invalid token '{token}'")),
            }
        }
        for (name, key) in [("--seq", "seq"), ("--ttl-ms", "ttlMs")] {
            let Some(value) = flags.flag(name) else {
                continue;
            };
            let Ok(number) = value.parse::<u64>() else {
                return usage(format!("invalid value for '{name}'"));
            };
            report[key] = json!(number);
        }
        for (name, key) in [("--agent", "agent"), ("--display-agent", "displayAgent")] {
            if let Some(value) = flags.flag(name) {
                report[key] = json!(value);
            }
        }
        let Some(source) = flags.flag("--source") else {
            return usage("missing required --source");
        };
        report["source"] = json!(source);
        if self.find(pane).is_none() {
            return fail("pane_not_found", format!("pane {pane} not found"));
        }
        if self.has("metadata-fails") {
            return fail("metadata_failed", "cannot report the metadata");
        }
        self.log("metadata.jsonl", &report);
        Ok("reported\n".into())
    }
}

fn info(entry: &Value, agent: &Value) -> Value {
    json!({
        "name": agent["name"],
        "agent": agent["kind"],
        "agent_status": agent["status"],
        "pane_id": entry["paneId"],
        "workspace_id": entry["workspaceId"],
        "tab_id": entry["tabId"],
        "terminal_id": format!("term-{}", entry["paneId"].as_str().expect("a pane id")),
        "cwd": entry["cwd"],
        "focused": false,
        "revision": agent["seq"],
    })
}

/// Asks again until there is an answer or the time is over.
fn until<T>(limit: Duration, mut answer: impl FnMut() -> Option<T>) -> Option<T> {
    let begun = Instant::now();
    loop {
        let found = answer();
        if found.is_some() || begun.elapsed() >= limit {
            return found;
        }
        std::thread::sleep(POLL);
    }
}
