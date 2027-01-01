//! The `fleet` command line.
//!
//! The argument parser is the strict `node:util` `parseArgs` the TS uses
//! (long options only, positionals allowed), with Node's messages. The
//! request goes through the blocking [`crate::client`], so a caller that
//! shares a thread with a daemon must run [`run`] off that thread.

use super::logs::{self, Logs, SEE_DAEMON_LOG};
use super::phone::{self, Key, is_id};
use super::v8_json;
use crate::board::json::feed_json;
use crate::board::render::{needs_text, topic_names, topo_text};
use crate::board::run::columns_of;
use crate::board::style::{color_wanted, truecolor_wanted};
use crate::board::terminal::terminal_io;
use crate::client::{ClientError, request};
use crate::control::run::{ControlOptions, on_local_runtime, once_text, start_control};
use crate::daemon::asks::{MAX_ASK_BYTES, MAX_QUESTION_BYTES};
use crate::daemon::proposals::{MAX_ARGS_BYTES, MAX_MEMORY_BYTES};
use crate::daemon::threads::pr_ref;
use crate::errno;
use crate::json::{js_stringify, js_stringify_pretty};
use crate::paths::socket_path;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::IsTerminal;
use std::path::Path;
use std::time::{Duration, Instant};

/// Where the CLI writes (`Output` of the TS).
pub trait Output {
    fn stdout(&mut self, text: &str);
    fn stderr(&mut self, text: &str);
    fn is_tty(&self) -> bool {
        true
    }
}

const TIMEOUT_MS: u64 = 10_000;
const WAIT_TIMEOUT_MS: u64 = 75_000;
const FRESH_TIMEOUT_MS: u64 = 120_000;
const THREAD_TIMEOUT_MS: u64 = 300_000;
/// `topo --json` answers within this, whatever the daemon does.
const FEED_TIMEOUT_MS: u64 = 2_000;

pub const USAGE: &str = "usage: fleet <command>
  status
  hello
  metrics [--since <window>]
  watchdog [--once | --print-plist]
  pause
  resume
  fresh [<agent>]
  restart
  mode [<name>] [--force]
  phone pair
  phone list
  phone test [<phone-id>]
  phone revoke <phone-id>
  phone enroll --pairing <pairing-id>
  phone bridge --phone <phone-id> --key <everyday|decision>
  jump [<session-id>]
  context [<project>] [--index | --ids <id>[,<id>...] | --thread <thread> | --event <event-id> | --proposal <proposal-id> | --question <question-id> | --memory]
  day [<specialist>] [--since <time>]
  merge <pr-url>
  topo [<topic> | --json]
  control [--once]
  logs [--thread <id>] [--project <slug>] [--since <window>] [--no-follow]
  logs daemon [--no-follow]
  ask <agent> (--request <text> | --request-file <path>) [--wait]
  ask thread <thread> (--request <text> | --request-file <path>) [--wait]
  ask-result <ask-id>
  thread start <project> --slug <slug> (--task <text> | --task-file <path>) [--repo <path> | --discussion] [--branch <type>/<ticket>-<slug> | --pr <number|url>] [--model <model>] [--effort <level>] [--harness <claude|codex|pi> | --profile <name> [--implement-profile <name>]] [--plan] [--queue <name>] [--done <condition>]
  thread handover <thread> (--step <text> | --step-file <path>) [--harness <claude|codex|pi> | --profile <name>] [--model <model>] [--effort <level>] | --cancel
  thread resolve <thread> [--no-report] [--reason <done|superseded|abandoned|moot>] [--discard]
  thread cost <thread>
  thread sleep <thread>
  thread prune [--older-than 1d] [--dry-run] [--force] [--after <thread-id>]
  thread follow <thread> --source <slack|github|linear> --key <key>
  thread handback <thread> --source <slack|github|linear> --key <key>
  thread steer <thread> (--request <text> | --request-file <path>)
  thread done [--evidence <text>]
  project add <slug> --goal <text> --harness <claude|codex|pi> (--instructions <text> | --instructions-file <path>) [--repo <path>]... [--dir <path>] [--model <model>] [--harness-arg=<arg>]...
  config show <file>
  config put <file> --from <path>
  config remove <file>
  answer <ask-id> (--text <text> | --file <path>)
  proof --json <report> [--before <png> --after <png>]
  question (--group <json> | --group-file <path> | (--text <text> | --text-file <path>) [--option <key>=<label>]... [--coordinator] [--plan])
  answer-question <question-id> [--key <key>] [--text <text>] [--shows <line>] [--seen <token>]
  answer-worker <question-id> [--key <key>] [--text <text>]
  escalate <question-id> --text <text> (--recommend <key> | --recommend-text <text>)
  withdraw-question <question-id>
  propose <tool> --args-file <path> --summary <text> [--preconditions-file <path>]
  inbox <operation> [--file <reply-file>]
  activity --json <report>
  note (--text <text> | --clear)
  remember (--text <text> | --text-file <path>) [--project | --shared]
  run --thread <thread> [--resource <name>] -- <command> [args...]
  job stop <job-id>
  queue
  queue remove <item-id>
  followup add --text <text> (--at <10m|2h|1d|rfc3339> | --on <checks|resolved>) [--thread <thread>]
  followup list
  followup cancel <id>
  queue max <name> <n>
  queue hold <name> on|off
  order start <project> --slug <slug> (--task <text> | --task-file <path>) [--repo <path>] [--expected <text>] [--must-not-change <text>]
  order plan
  order submit --checks <text> --spec <text> [--findings <text>] [--tests <text>] [--no-threat <reason>] [--step <name>=<text>]...
  order archive <path>
  order status
  order show [<order-id>]
  order retry <order-id> [--allow <path>]...
  order suspend <order-id> --reason <text>
  order resume <order-id>
  order abandon <order-id> --reason <text>
  order workflow <project>
  order study [--run | --start <improvement-id> | --dismiss <improvement-id> | --experiment <improvement-id> | --record-file <file>]
  automation list
  automation acknowledge <event>
  schedule list <after-routine-name>
  schedule show <id>
  schedule edit <id> --revision=<sha256> --changes=<json>
  ahead list
  ahead show <shadow-id>
  ahead cancel <shadow-id>
  ahead retry <shadow-id>
  ahead settle <shadow-id>
  ahead publish <shadow-id> --head <candidate-sha>
  approve <proposal-id> [--shows <line>]
  reject <proposal-id> --reason <reason> [--note <text>]
  settle <proposal-id> <done|failed>
  review <pr-url>
  react <slack-message> [--remove <emoji>]... [--add <emoji>]...
  say <slack-target> (--text <text> | --text-file <path>) [--key <id>]
  hook
  machine serve
options: [--compact | --pretty] (daemon commands; not watchdog, hook or machine)";

/// The part of [`USAGE`] a usage error of `argv` prints: the lines of its
/// command, so the cause stays on the screen: those its two first words can be
/// when they follow each other, else all of them. Everything without a command.
fn usage_of(argv: &[String]) -> String {
    let words: Vec<&str> = argv
        .iter()
        .map(String::as_str)
        .skip_while(|word| matches!(*word, "--compact" | "--pretty"))
        .take(2)
        .collect();
    if words.is_empty() {
        return USAGE.to_string();
    }
    let lines_of = |command: &[&str]| -> Vec<&str> {
        USAGE
            .lines()
            .filter(|line| {
                line.strip_prefix("  ").is_some_and(|line| {
                    let mut form = line.split(' ');
                    command.iter().all(|word| {
                        form.next().is_some_and(|part| {
                            part == *word || part.starts_with('<') && !word.starts_with('-')
                        })
                    })
                })
            })
            .collect()
    };
    let mut lines = lines_of(&words);
    if lines.is_empty() {
        lines = lines_of(&words[..1]);
    }
    if lines.is_empty() {
        lines.push("`fleet --help` lists every command");
    }
    lines.insert(0, "usage: fleet <command>");
    lines.join("\n")
}

/// `UsageError` (exit 2, usage printed) or `InputError` (exit 1).
enum Refusal {
    Usage(String),
    Input(String),
}

fn usage_error<T>(message: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal::Usage(message.into()))
}

fn input_error<T>(message: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal::Input(message.into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Flag,
    Many,
}

enum Val {
    Flag,
    Text(String),
    Many(Vec<String>),
}

/// The parsed options; only the options given are present.
#[derive(Default)]
struct Values(HashMap<String, Val>);

impl Values {
    fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name) {
            Some(Val::Text(text)) => Some(text),
            _ => None,
        }
    }

    fn flag(&self, name: &str) -> bool {
        matches!(self.0.get(name), Some(Val::Flag))
    }

    fn many(&self, name: &str) -> Option<&[String]> {
        match self.0.get(name) {
            Some(Val::Many(items)) => Some(items),
            _ => None,
        }
    }

    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    fn required(&self, name: &str) -> Result<&str, Refusal> {
        match self.text(name) {
            Some(value) => Ok(value),
            None => usage_error(format!("missing --{name}")),
        }
    }

    /// The text of `--<text>` or the content of `--<file>`, never both.
    fn text_of(&self, text: &str, file: &str) -> Result<String, Refusal> {
        match (self.text(text), self.text(file)) {
            (Some(_), Some(_)) => usage_error(format!("give --{text} or --{file}, not both")),
            (Some(inline), None) => Ok(inline.to_string()),
            (None, Some(path)) => read_input(path),
            (None, None) => usage_error(format!("missing --{text} or --{file}")),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormatMode {
    Auto,
    Compact,
    Pretty,
}

struct Call {
    method: String,
    params: Option<Value>,
    timeout_ms: Option<u64>,
    topo: Option<Option<String>>,
    /// `control`: the cockpit, `true` for `--once`.
    control: Option<bool>,
    /// `logs`: what it prints, and whether it follows.
    logs: Option<(Logs, bool)>,
    /// `phone`: what it does without the daemon.
    phone: Option<phone::Command>,
    /// `topo --json`: the board feed line, always exit 0.
    feed: bool,
    listing: Option<fn(Option<&Value>) -> String>,
    format: FormatMode,
    /// The thread a handover names: its `deferred` reply prints as a sentence.
    deferred_of: Option<String>,
    /// The thread whose waiting handover a cancel names: its `cancelled`
    /// reply prints as a sentence.
    cancelled_of: Option<String>,
}

impl Call {
    fn new(method: &str, params: Option<Value>) -> Self {
        Self {
            method: method.to_string(),
            params,
            timeout_ms: None,
            topo: None,
            control: None,
            logs: None,
            phone: None,
            feed: false,
            listing: None,
            format: FormatMode::Auto,
            deferred_of: None,
            cancelled_of: None,
        }
    }

    fn cancelled_of(mut self, thread: &str) -> Self {
        self.cancelled_of = Some(thread.to_string());
        self
    }

    fn deferred_of(mut self, thread: &str) -> Self {
        self.deferred_of = Some(thread.to_string());
        self
    }

    /// Prints a listing as lines instead of JSON.
    fn listing(mut self, lines: fn(Option<&Value>) -> String) -> Self {
        self.listing = Some(lines);
        self
    }

    fn topo(mut self, topic: Option<String>) -> Self {
        self.topo = Some(topic);
        self
    }

    fn control(mut self, once: bool) -> Self {
        self.control = Some(once);
        self
    }

    fn feed(mut self) -> Self {
        self.feed = true;
        self
    }

    fn within(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }
}

struct Command {
    positionals: (usize, usize),
    options: &'static [(&'static str, Kind)],
}

const NO_OPTIONS: &[(&str, Kind)] = &[];

fn command(name: &str) -> Option<Command> {
    let (positionals, options): ((usize, usize), &'static [(&'static str, Kind)]) = match name {
        "status" | "hello" | "pause" | "resume" | "restart" => ((0, 0), NO_OPTIONS),
        "jump" | "fresh" => ((0, 1), NO_OPTIONS),
        "mode" => ((0, 1), &[("force", Kind::Flag)]),
        "topo" => ((0, 1), &[("json", Kind::Flag)]),
        "control" => ((0, 0), &[("once", Kind::Flag)]),
        "logs" => (
            (0, 1),
            &[
                ("thread", Kind::Text),
                ("project", Kind::Text),
                ("since", Kind::Text),
                ("no-follow", Kind::Flag),
            ],
        ),
        "phone" => (
            (1, 2),
            &[
                ("pairing", Kind::Text),
                ("phone", Kind::Text),
                ("key", Kind::Text),
            ],
        ),
        "merge" => ((1, 1), NO_OPTIONS),
        "day" => ((0, 1), &[("since", Kind::Text)]),
        "metrics" => ((0, 0), &[("since", Kind::Text)]),
        "context" => (
            (0, 1),
            &[
                ("thread", Kind::Text),
                ("event", Kind::Text),
                ("proposal", Kind::Text),
                ("question", Kind::Text),
                ("index", Kind::Flag),
                ("ids", Kind::Text),
                ("memory", Kind::Flag),
            ],
        ),
        "job" => ((2, 2), NO_OPTIONS),
        "queue" => ((0, 3), NO_OPTIONS),
        "order" => (
            (1, 2),
            &[
                ("slug", Kind::Text),
                ("task", Kind::Text),
                ("task-file", Kind::Text),
                ("repo", Kind::Text),
                ("expected", Kind::Text),
                ("must-not-change", Kind::Text),
                ("reason", Kind::Text),
                ("checks", Kind::Text),
                ("spec", Kind::Text),
                ("findings", Kind::Text),
                ("tests", Kind::Text),
                ("no-threat", Kind::Text),
                ("step", Kind::Many),
                ("allow", Kind::Many),
                ("run", Kind::Flag),
                ("start", Kind::Text),
                ("dismiss", Kind::Text),
                ("experiment", Kind::Text),
                ("record-file", Kind::Text),
            ],
        ),
        "followup" => (
            (1, 2),
            &[
                ("text", Kind::Text),
                ("at", Kind::Text),
                ("on", Kind::Text),
                ("thread", Kind::Text),
            ],
        ),
        "schedule" => ((2, 2), &[("revision", Kind::Text), ("changes", Kind::Text)]),
        "automation" => ((1, 2), NO_OPTIONS),
        "ahead" => ((1, 2), &[("head", Kind::Text)]),
        "ask" => (
            (1, 2),
            &[
                ("request", Kind::Text),
                ("request-file", Kind::Text),
                ("wait", Kind::Flag),
            ],
        ),
        "ask-result" => ((1, 1), NO_OPTIONS),
        "approve" => ((1, 1), &[("shows", Kind::Text)]),
        "thread" => (
            (1, 2),
            &[
                ("source", Kind::Text),
                ("key", Kind::Text),
                ("request", Kind::Text),
                ("request-file", Kind::Text),
                ("slug", Kind::Text),
                ("task", Kind::Text),
                ("task-file", Kind::Text),
                ("repo", Kind::Text),
                ("discussion", Kind::Flag),
                ("plan", Kind::Flag),
                ("branch", Kind::Text),
                ("pr", Kind::Text),
                ("model", Kind::Text),
                ("effort", Kind::Text),
                ("harness", Kind::Text),
                ("profile", Kind::Text),
                ("implement-profile", Kind::Text),
                ("queue", Kind::Text),
                ("step", Kind::Text),
                ("step-file", Kind::Text),
                ("no-report", Kind::Flag),
                ("discard", Kind::Flag),
                ("done", Kind::Text),
                ("evidence", Kind::Text),
                ("reason", Kind::Text),
                ("cancel", Kind::Flag),
                ("older-than", Kind::Text),
                ("dry-run", Kind::Flag),
                ("force", Kind::Flag),
                ("after", Kind::Text),
            ],
        ),
        "project" => (
            (2, 2),
            &[
                ("goal", Kind::Text),
                ("harness", Kind::Text),
                ("instructions", Kind::Text),
                ("instructions-file", Kind::Text),
                ("repo", Kind::Many),
                ("dir", Kind::Text),
                ("model", Kind::Text),
                ("harness-arg", Kind::Many),
            ],
        ),
        "config" => ((2, 2), &[("from", Kind::Text)]),
        "answer" => ((1, 1), &[("text", Kind::Text), ("file", Kind::Text)]),
        "proof" => (
            (0, 0),
            &[
                ("json", Kind::Text),
                ("before", Kind::Text),
                ("after", Kind::Text),
            ],
        ),
        "question" => (
            (0, 0),
            &[
                ("group", Kind::Text),
                ("group-file", Kind::Text),
                ("text", Kind::Text),
                ("text-file", Kind::Text),
                ("option", Kind::Many),
                ("coordinator", Kind::Flag),
                ("plan", Kind::Flag),
            ],
        ),
        "answer-worker" => ((1, 1), &[("key", Kind::Text), ("text", Kind::Text)]),
        "escalate" => (
            (1, 1),
            &[
                ("text", Kind::Text),
                ("recommend", Kind::Text),
                ("recommend-text", Kind::Text),
            ],
        ),
        "withdraw-question" => ((1, 1), &[]),
        "answer-question" => (
            (1, 1),
            &[
                ("key", Kind::Text),
                ("text", Kind::Text),
                ("shows", Kind::Text),
                ("seen", Kind::Text),
            ],
        ),
        "propose" => (
            (1, 1),
            &[
                ("args-file", Kind::Text),
                ("summary", Kind::Text),
                ("preconditions-file", Kind::Text),
            ],
        ),
        "remember" => (
            (0, 0),
            &[
                ("text", Kind::Text),
                ("text-file", Kind::Text),
                ("project", Kind::Flag),
                ("shared", Kind::Flag),
            ],
        ),
        "inbox" => ((1, 1), &[("file", Kind::Text)]),
        "activity" => ((0, 0), &[("json", Kind::Text)]),
        "note" => ((0, 0), &[("text", Kind::Text), ("clear", Kind::Flag)]),
        "run" => (
            (1, usize::MAX),
            &[("thread", Kind::Text), ("resource", Kind::Text)],
        ),
        "reject" => ((1, 1), &[("reason", Kind::Text), ("note", Kind::Text)]),
        "settle" => ((2, 2), NO_OPTIONS),
        "review" => ((1, 1), NO_OPTIONS),
        "react" => ((1, 1), &[("add", Kind::Many), ("remove", Kind::Many)]),
        "say" => (
            (1, 1),
            &[
                ("text", Kind::Many),
                ("text-file", Kind::Many),
                ("key", Kind::Many),
            ],
        ),
        _ => return None,
    };
    Some(Command {
        positionals,
        options,
    })
}

fn read_input(path: &str) -> Result<String, Refusal> {
    match fs::read(path) {
        // `readFileSync(path, "utf8")` replaces invalid sequences.
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) => {
            let reason = errno::code_name(&error)
                .map_or_else(|| error.to_string(), std::string::ToString::to_string);
            input_error(format!("cannot read {path}: {reason}"))
        }
    }
}

fn read_utf8_input(path: &str) -> Result<String, Refusal> {
    let bytes = fs::read(path).map_err(|error| {
        let reason = errno::code_name(&error)
            .map_or_else(|| error.to_string(), std::string::ToString::to_string);
        Refusal::Input(format!("cannot read {path}: {reason}"))
    })?;
    String::from_utf8(bytes).map_err(|_| Refusal::Input(format!("{path} is not valid UTF-8")))
}

fn bounded(value: String, what: &str, max: usize) -> Result<String, Refusal> {
    let size = value.len();
    if size < 1 || size > max {
        return input_error(format!("{what} must be 1 to {max} bytes"));
    }
    Ok(value)
}

fn read_json(path: &str, what: &str) -> Result<Value, Refusal> {
    let text = read_input(path)?;
    let value = v8_json::parse(&text)
        .or_else(|reason| input_error(format!("{path} is not JSON: {reason}")))?;
    bounded(js_stringify(&value), what, MAX_ARGS_BYTES)?;
    Ok(value)
}

fn by_id(method: &str, positionals: &[String]) -> Call {
    Call::new(method, Some(json!({ "id": positionals[0] })))
}

/// Node's `parseArgs` in strict mode with positionals allowed.
fn parse_args(args: &[String], options: &[(&str, Kind)]) -> Result<(Vec<String>, Values), String> {
    let kind_of = |name: &str| {
        options
            .iter()
            .find(|(option, _)| *option == name)
            .map(|(_, kind)| *kind)
    };
    let mut positionals = Vec::new();
    let mut values = Values::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if arg == "--" {
            positionals.extend(args[index..].iter().cloned());
            break;
        }
        let long = arg.starts_with("--");
        if !(arg.starts_with('-') && arg.len() > 1) {
            positionals.push(arg.clone());
            continue;
        }
        let unknown = |shown: &str| {
            format!(
                "Unknown option '{shown}'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"{shown}\""
            )
        };
        if !long {
            // Single-character options do not exist here: `-x` is `x`.
            let letter: String = arg.chars().skip(1).take(1).collect();
            return Err(unknown(&format!("-{letter}")));
        }
        let body = &arg[2..];
        let (name, inline) = match body.char_indices().find(|(at, c)| *c == '=' && *at > 0) {
            Some((at, _)) => (&body[..at], Some(body[at + 1..].to_string())),
            None => (body, None),
        };
        let Some(kind) = kind_of(name) else {
            return Err(unknown(&format!("--{name}")));
        };
        if kind_of("record-file").is_some()
            && matches!(
                name,
                "run" | "start" | "dismiss" | "experiment" | "record-file"
            )
            && values.has(name)
        {
            return Err(format!("order study takes --{name} once"));
        }
        if kind == Kind::Flag {
            if inline.is_some() {
                return Err(format!("Option '--{name}' does not take an argument"));
            }
            values.0.insert(name.to_string(), Val::Flag);
            continue;
        }
        let value = match inline {
            Some(value) => value,
            None => match args.get(index) {
                None => return Err(format!("Option '--{name} <value>' argument missing")),
                Some(next) if next.len() > 1 && next.starts_with('-') => {
                    return Err(format!(
                        "Option '--{name}' argument is ambiguous.\nDid you forget to specify the option argument for '--{name}'?\nTo specify an option argument starting with a dash use '--{name}=-XYZ'."
                    ));
                }
                Some(next) => {
                    index += 1;
                    next.clone()
                }
            },
        };
        if kind == Kind::Many {
            match values.0.get_mut(name) {
                Some(Val::Many(items)) => items.push(value),
                _ => {
                    values.0.insert(name.to_string(), Val::Many(vec![value]));
                }
            }
        } else {
            values.0.insert(name.to_string(), Val::Text(value));
        }
    }
    Ok((positionals, values))
}

fn insert_text(map: &mut Map<String, Value>, values: &Values, name: &str) {
    if let Some(value) = values.text(name) {
        map.insert(name.to_string(), json!(value));
    }
}

fn ask_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let to = &positionals[0];
    let thread = positionals.get(1);
    if thread.is_some() && to != "thread" {
        return usage_error(format!("unknown ask command {to}"));
    }
    let wait = values.flag("wait");
    let request = bounded(
        values.text_of("request", "request-file")?,
        "ask request",
        MAX_ASK_BYTES,
    )?;
    let call = match thread {
        None => Call::new(
            "ask",
            Some(json!({ "to": to, "request": request, "wait": wait })),
        ),
        Some(thread) => Call::new(
            "ask-thread",
            Some(json!({ "thread": thread, "request": request, "wait": wait })),
        ),
    };
    Ok(call.within(if wait { WAIT_TIMEOUT_MS } else { TIMEOUT_MS }))
}

fn study_record(path: &str) -> Result<Value, Refusal> {
    use std::io::Read;
    const MAX: u64 = 64 * 1024;
    let problem = |why: std::io::Error| Refusal::Input(format!("--record-file {path}: {why}"));
    let meta = fs::metadata(path).map_err(problem)?;
    if !meta.is_file() || meta.len() > MAX {
        return input_error("--record-file expects a regular JSON file up to 64 KiB");
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(problem)?
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(problem)?;
    if bytes.len() as u64 > MAX {
        return input_error("--record-file exceeds 64 KiB");
    }
    crate::daemon::orders::file_record(&bytes).map_err(Refusal::Input)
}

fn order_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let takes = |keys: &[&str]| values.0.keys().all(|key| keys.contains(&key.as_str()));
    match (positionals[0].as_str(), positionals.get(1)) {
        ("start", Some(project))
            if takes(&[
                "slug",
                "task",
                "task-file",
                "repo",
                "expected",
                "must-not-change",
            ]) =>
        {
            let mut params = Map::new();
            params.insert("project".to_string(), json!(project));
            params.insert("slug".to_string(), json!(values.required("slug")?));
            let task = bounded(values.text_of("task", "task-file")?, "task", MAX_ASK_BYTES)?;
            params.insert("task".to_string(), json!(task));
            insert_text(&mut params, values, "repo");
            insert_text(&mut params, values, "expected");
            if let Some(same) = values.text("must-not-change") {
                params.insert("mustNotChange".to_string(), json!(same));
            }
            Ok(Call::new("order-start", Some(Value::Object(params))).within(THREAD_TIMEOUT_MS))
        }
        ("plan", None) if takes(&[]) => Ok(Call::new("order-plan", None)),
        ("submit", None)
            if takes(&["checks", "spec", "findings", "tests", "no-threat", "step"]) =>
        {
            let mut params = Map::new();
            for name in ["checks", "spec"] {
                params.insert(name.to_string(), json!(values.required(name)?));
            }
            for name in ["findings", "tests"] {
                insert_text(&mut params, values, name);
            }
            if let Some(why) = values.text("no-threat") {
                params.insert("noThreat".to_string(), json!(why));
            }
            if let Some(steps) = values.many("step") {
                let mut said = Map::new();
                for step in steps {
                    let Some((name, text)) = step.split_once('=') else {
                        return usage_error("--step takes <name>=<text>");
                    };
                    if said.insert(name.to_string(), json!(text)).is_some() {
                        return usage_error(format!("--step {name} is given twice"));
                    }
                }
                params.insert("steps".to_string(), Value::Object(said));
            }
            Ok(Call::new("order-submit", Some(Value::Object(params))).within(THREAD_TIMEOUT_MS))
        }
        ("archive", Some(path)) if takes(&[]) => {
            Ok(Call::new("order-archive", Some(json!({ "path": path }))))
        }
        ("status", None) if takes(&[]) => Ok(Call::new("order-status", None)),
        ("show", None) if takes(&[]) => Ok(Call::new("order-show", None)),
        ("show", Some(id)) if takes(&[]) => Ok(Call::new("order-show", Some(json!({ "id": id })))),
        ("study", None) if takes(&["run", "start", "dismiss", "experiment", "record-file"]) => {
            if values.0.len() > 1 {
                return usage_error(
                    "order study takes one of --run, --start <id>, --dismiss <id>, --experiment <id> or --record-file <file>",
                );
            }
            let act = if values.flag("run") {
                Some(json!({"act":"run"}))
            } else if let Some((name, Val::Text(value))) = values.0.iter().next() {
                if value.trim().is_empty() {
                    return usage_error(format!("order study needs a value for --{name}"));
                }
                if name == "record-file" {
                    Some(study_record(value)?)
                } else {
                    Some(json!({"act":name,"id":value}))
                }
            } else {
                None
            };
            Ok(Call::new("order-study", act).within(THREAD_TIMEOUT_MS))
        }
        ("workflow", Some(project)) if takes(&[]) => Ok(Call::new(
            "order-workflow",
            Some(json!({ "project": project })),
        )),
        ("retry", Some(id)) if takes(&["allow"]) => {
            let mut params = Map::new();
            params.insert("id".to_string(), json!(id));
            if let Some(allow) = values.many("allow") {
                params.insert("allow".to_string(), json!(allow));
            }
            Ok(Call::new("order-retry", Some(Value::Object(params))).within(THREAD_TIMEOUT_MS))
        }
        ("suspend", Some(id)) if takes(&["reason"]) => Ok(Call::new(
            "order-suspend",
            Some(json!({ "id": id, "reason": values.required("reason")? })),
        )),
        ("resume", Some(id)) if takes(&[]) => {
            Ok(Call::new("order-resume", Some(json!({ "id": id }))).within(THREAD_TIMEOUT_MS))
        }
        ("abandon", Some(id)) if takes(&["reason"]) => Ok(Call::new(
            "order-abandon",
            Some(json!({ "id": id, "reason": values.required("reason")? })),
        )),
        _ => usage_error(
            "order expects start <project> with --slug and a task, plan, submit --checks <text> --spec <text>, archive <path>, status, show [<order-id>], retry <order-id> [--allow <path>]..., suspend <order-id> --reason <text>, resume <order-id>, abandon <order-id> --reason <text>, workflow <project> or study [--run | --start <id> | --dismiss <id> | --experiment <id> | --record-file <file>]",
        ),
    }
}

fn thread_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let command = positionals[0].as_str();
    let project = positionals.get(1);
    if command != "prune"
        && ["older-than", "dry-run", "force", "after"]
            .iter()
            .any(|key| values.has(key))
    {
        return usage_error("--older-than, --dry-run, --force and --after require thread prune");
    }
    if command != "done" && values.has("evidence") {
        return usage_error("--evidence is for thread done");
    }
    if command != "resolve" && values.has("reason") {
        return usage_error("--reason is for thread resolve");
    }
    if command != "start" && values.has("done") {
        return usage_error("--done is for thread start");
    }
    if command == "done" {
        if project.is_some() || values.0.keys().any(|key| key != "evidence") {
            return usage_error("thread done takes no argument but --evidence");
        }
        return Ok(Call::new(
            "thread-done",
            values
                .text("evidence")
                .map(|evidence| json!({ "evidence": evidence })),
        ));
    }
    if command == "prune" {
        if project.is_some()
            || values
                .0
                .keys()
                .any(|key| !["older-than", "dry-run", "force", "after"].contains(&key.as_str()))
        {
            return usage_error(
                "thread prune takes only --older-than, --dry-run, --force and --after",
            );
        }
        let age = values.text("older-than").unwrap_or("1d");
        if crate::daemon::threads::prune_age_ms(age).is_none() {
            return usage_error("--older-than needs an integer with s, m, h or d, at most 36500d");
        }
        let mut params =
            json!({"olderThan":age,"dryRun":values.flag("dry-run"),"force":values.flag("force")});
        if let Some(after) = values.text("after") {
            if !crate::daemon::threads::valid_prune_cursor(after) {
                return usage_error("--after needs a thread id");
            }
            params["after"] = json!(after);
        }
        return Ok(Call::new("thread-prune", Some(params)).within(WAIT_TIMEOUT_MS));
    }
    let Some(project) = project else {
        return usage_error(format!("thread {command} needs a second argument"));
    };
    if matches!(command, "follow" | "handback") {
        if values
            .0
            .keys()
            .any(|key| !["source", "key"].contains(&key.as_str()))
        {
            return usage_error("thread follow/handback takes only --source and --key");
        }
        return Ok(Call::new(
            &format!("thread-{command}"),
            Some(json!({ "id": project,
            "source": values.required("source")?, "key": values.required("key")? })),
        ));
    }
    if command == "steer" {
        if values
            .0
            .keys()
            .any(|key| !["request", "request-file"].contains(&key.as_str()))
        {
            return usage_error("thread steer takes only --request or --request-file");
        }
        return Ok(Call::new(
            "thread-steer",
            Some(json!({ "id": project,
            "request": bounded(values.text_of("request", "request-file")?, "request", MAX_ASK_BYTES)? })),
        ));
    }
    if command == "sleep" {
        if !values.0.is_empty() {
            return usage_error("thread sleep takes no option");
        }
        return Ok(
            Call::new("thread-sleep", Some(json!({ "id": project }))).within(THREAD_TIMEOUT_MS)
        );
    }
    if command == "cost" {
        if !values.0.is_empty() {
            return usage_error("thread cost takes no option");
        }
        return Ok(
            Call::new("thread-cost", Some(json!({ "id": project }))).within(THREAD_TIMEOUT_MS)
        );
    }
    if command == "resolve" {
        if values
            .0
            .keys()
            .any(|key| !["no-report", "reason", "discard"].contains(&key.as_str()))
        {
            return usage_error("thread resolve takes only --no-report, --reason and --discard");
        }
        let mut params = Map::new();
        params.insert("id".to_string(), json!(project));
        insert_text(&mut params, values, "reason");
        if values.flag("no-report") {
            params.insert("noReport".to_string(), json!(true));
        }
        if values.flag("discard") {
            params.insert("discard".to_string(), json!(true));
        }
        return Ok(
            Call::new("thread-resolve", Some(Value::Object(params))).within(THREAD_TIMEOUT_MS)
        );
    }
    if command == "handover" {
        if values.flag("cancel") {
            if values.0.keys().any(|key| key != "cancel") {
                return usage_error("thread handover --cancel takes no other option");
            }
            return Ok(Call::new(
                "thread-handover",
                Some(json!({ "id": project, "cancel": true })),
            )
            .within(THREAD_TIMEOUT_MS)
            .cancelled_of(project));
        }
        const HANDOVER: [&str; 6] = ["step", "step-file", "harness", "profile", "model", "effort"];
        if values.0.keys().any(|key| !HANDOVER.contains(&key.as_str())) {
            return usage_error(
                "thread handover takes only --step, --step-file, --harness, --profile, --model and --effort",
            );
        }
        let mut params = Map::new();
        params.insert("id".to_string(), json!(project));
        params.insert(
            "step".to_string(),
            json!(bounded(
                values.text_of("step", "step-file")?,
                "step",
                MAX_ASK_BYTES
            )?),
        );
        for name in ["harness", "profile", "model", "effort"] {
            insert_text(&mut params, values, name);
        }
        return Ok(Call::new("thread-handover", Some(Value::Object(params)))
            .within(THREAD_TIMEOUT_MS)
            .deferred_of(project));
    }
    if command != "start" {
        return usage_error(format!("unknown thread command {command}"));
    }
    if values.has("step") || values.has("step-file") {
        return usage_error("--step is for thread handover");
    }
    if values.has("no-report") {
        return usage_error("--no-report is for thread resolve");
    }
    if values.has("discard") {
        return usage_error("--discard is for thread resolve");
    }
    if values.has("cancel") {
        return usage_error("--cancel is for thread handover");
    }
    if ["source", "key", "request", "request-file"]
        .iter()
        .any(|key| values.has(key))
    {
        return usage_error(
            "--source and --key are for thread follow/handback; --request is for thread steer",
        );
    }
    if values.flag("discussion") && values.text("repo").is_some() {
        return usage_error("--discussion takes no --repo");
    }
    if values.flag("discussion") && values.text("done").is_some() {
        return usage_error("--discussion takes no --done");
    }
    if values.has("queue") && values.has("pr") {
        return usage_error("--queue takes no --pr: a PR's thread starts now");
    }
    let mut params = Map::new();
    params.insert("project".to_string(), json!(project));
    params.insert("slug".to_string(), json!(values.required("slug")?));
    params.insert(
        "task".to_string(),
        json!(bounded(
            values.text_of("task", "task-file")?,
            "task",
            MAX_ASK_BYTES
        )?),
    );
    insert_text(&mut params, values, "repo");
    insert_text(&mut params, values, "done");
    if values.flag("discussion") {
        params.insert("discussion".to_string(), json!(true));
    }
    if values.flag("plan") {
        params.insert("plan".to_string(), json!(true));
    }
    for name in ["branch", "model", "effort", "harness", "profile", "queue"] {
        insert_text(&mut params, values, name);
    }
    if let Some(implement) = values.text("implement-profile") {
        params.insert("implementProfile".to_string(), json!(implement));
    }
    if let Some(pr) = values.text("pr") {
        let Some((number, origin)) = pr_ref(pr) else {
            return usage_error("--pr must be a positive integer or a GitHub PR URL");
        };
        params.insert("pr".to_string(), json!(number));
        if let Some(origin) = origin {
            params.insert("prRepo".to_string(), json!(origin));
        }
    }
    Ok(Call::new("thread-start", Some(Value::Object(params))).within(THREAD_TIMEOUT_MS))
}

fn project_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let (command, slug) = (positionals[0].as_str(), &positionals[1]);
    if command != "add" {
        return usage_error(format!("unknown project command {command}"));
    }
    let mut params = Map::new();
    params.insert("slug".to_string(), json!(slug));
    params.insert("goal".to_string(), json!(values.required("goal")?));
    let mut harness = Map::new();
    harness.insert("kind".to_string(), json!(values.required("harness")?));
    insert_text(&mut harness, values, "model");
    if let Some(args) = values.many("harness-arg") {
        harness.insert("args".to_string(), json!(args));
    }
    params.insert("threadHarness".to_string(), Value::Object(harness));
    params.insert(
        "instructions".to_string(),
        json!(bounded(
            values.text_of("instructions", "instructions-file")?,
            "instructions",
            MAX_ASK_BYTES
        )?),
    );
    if let Some(repos) = values.many("repo") {
        params.insert("repos".to_string(), json!(repos));
    }
    insert_text(&mut params, values, "dir");
    Ok(Call::new("project-add", Some(Value::Object(params))))
}

fn config_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let (command, file) = (positionals[0].as_str(), &positionals[1]);
    if command != "put" && values.has("from") {
        return usage_error("--from is for config put");
    }
    if command == "show" || command == "remove" {
        return Ok(Call::new(
            &format!("config-{command}"),
            Some(json!({ "file": file })),
        ));
    }
    if command != "put" {
        return usage_error(format!("unknown config command {command}"));
    }
    let content = bounded(
        read_input(values.required("from")?)?,
        "content",
        MAX_ASK_BYTES,
    )?;
    Ok(Call::new(
        "config-put",
        Some(json!({ "file": file, "content": content })),
    ))
}

fn proof_call(values: &Values) -> Result<Call, Refusal> {
    use base64::prelude::*;
    use std::io::Read;
    let Ok(mut report @ Value::Object(_)) = serde_json::from_str(values.required("json")?) else {
        return usage_error("proof --json requires a JSON object");
    };
    if report.get("images").is_some() || report.to_string().len() > 32768 {
        return usage_error("use --before and --after for images and keep the report under 32 KiB");
    }
    if values.has("before") || values.has("after") {
        let mut files = Vec::new();
        for side in ["before", "after"] {
            let path = values.required(side)?;
            let mut data = Vec::new();
            fs::File::open(path)
                .and_then(|f| f.take(300 * 1024 + 1).read_to_end(&mut data))
                .map_err(|_| Refusal::Input(format!("cannot read {side} capture")))?;
            if data.len() > 300 * 1024 {
                return input_error("capture exceeds 300 KiB");
            }
            files.push(BASE64_STANDARD.encode(data));
        }
        report["images"] = json!(files);
    }
    Ok(Call::new("proof-report", Some(report)).within(THREAD_TIMEOUT_MS))
}

fn question_call(values: &Values) -> Result<Call, Refusal> {
    if values.has("group") || values.has("group-file") {
        let file;
        let raw = match (values.text("group"), values.text("group-file")) {
            (Some(raw), None) => raw,
            (None, Some(path)) => {
                // Two visual options may exceed the system's argv limit.
                file = bounded(read_input(path)?, "decision group", 900 * 1024)?;
                &file
            }
            _ => return usage_error("choose either --group or --group-file"),
        };
        if ["text", "text-file", "option", "coordinator", "plan"]
            .iter()
            .any(|k| values.has(k))
        {
            return usage_error("question --group takes no other flags");
        }
        let Ok(group @ Value::Object(_)) = serde_json::from_str(raw) else {
            return usage_error("question --group requires a JSON object");
        };
        return Ok(Call::new("group-questions", Some(group)));
    }
    let mut options = Vec::new();
    for option in values.many("option").unwrap_or_default() {
        let Some((key, label)) = option.split_once('=') else {
            return usage_error(format!("--option must be <key>=<label>: {option}"));
        };
        options.push(json!({ "key": key, "label": label }));
    }
    let text = bounded(
        values.text_of("text", "text-file")?,
        "question text",
        MAX_QUESTION_BYTES,
    )?;
    let mut params = json!({ "text": text, "options": options });
    if values.has("coordinator") {
        params["coordinator"] = Value::Bool(true);
    }
    if values.flag("plan") {
        params["plan"] = Value::Bool(true);
    }
    Ok(Call::new("question", Some(params)))
}

fn build(name: &str, positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    match name {
        "status" | "hello" | "pause" | "resume" | "restart" => Ok(Call::new(name, None)),
        "fresh" => Ok(Call::new(
            "fresh",
            positionals.first().map(|agent| json!({ "agent": agent })),
        )
        .within(FRESH_TIMEOUT_MS)),
        "mode" => match positionals.first() {
            None if values.flag("force") => usage_error("--force needs a mode name"),
            None => Ok(Call::new("mode", None)),
            Some(name) => {
                let mut params = json!({ "name": name });
                if values.flag("force") {
                    params["force"] = Value::Bool(true);
                }
                Ok(Call::new("mode-set", Some(params)))
            }
        },
        "jump" => Ok(Call::new(
            "jump",
            Some(match positionals.first() {
                None => json!({}),
                Some(session) => json!({ "session": session }),
            }),
        )),
        "context" => {
            let has_recall = values.has("thread")
                || values.has("event")
                || values.has("proposal")
                || values.has("question");
            if let Some(ids) = values.text("ids") {
                if values.has("index") || values.has("memory") || has_recall {
                    return usage_error("context --ids takes only an optional project");
                }
                if crate::daemon::coordination_context::parse_ids(ids).is_err() {
                    return usage_error("context --ids expects 1 to 10 comma-separated record IDs");
                }
                let mut params = json!({"ids": ids});
                if let Some(project) = positionals.first() {
                    params["project"] = json!(project);
                }
                return Ok(Call::new("context", Some(params)));
            }
            if values.has("memory") {
                if values.has("index") || has_recall || !positionals.is_empty() {
                    return usage_error(
                        "context --memory takes no project, --index, --thread, --event, --proposal or --question",
                    );
                }
                return Ok(Call::new("context", Some(json!({"memory":true}))));
            }
            if values.has("index") && has_recall {
                return usage_error(
                    "context --index takes only an optional project, not --thread, --event, --proposal or --question",
                );
            }
            if values.has("index") {
                let mut params = json!({"index":true});
                if let Some(project) = positionals.first() {
                    params["project"] = json!(project);
                }
                return Ok(Call::new("context", Some(params)));
            }
            if usize::from(values.has("thread"))
                + usize::from(values.has("event"))
                + usize::from(values.has("proposal"))
                + usize::from(values.has("question"))
                + positionals.len()
                > 1
            {
                return usage_error(
                    "context takes one of a project, --thread, --event, --proposal or --question",
                );
            }
            Ok(Call::new(
                "context",
                Some(
                    match (
                        values.text("thread"),
                        values.text("event"),
                        values.text("proposal"),
                        values.text("question"),
                        positionals.first(),
                    ) {
                        (Some(thread), _, _, _, _) => json!({ "thread": thread }),
                        (_, Some(event), _, _, _) => json!({ "event": event }),
                        (_, _, Some(proposal), _, _) => json!({ "proposal": proposal }),
                        (_, _, _, Some(question), _) => json!({ "question": question }),
                        (_, _, _, _, Some(project)) => json!({ "project": project }),
                        _ => json!({}),
                    },
                ),
            ))
        }
        "job" => {
            if positionals[0] != "stop" {
                return usage_error("job expects stop <job-id>");
            }
            Ok(Call::new("job-stop", Some(json!({ "id": positionals[1] })))
                .within(THREAD_TIMEOUT_MS))
        }
        "queue" => match positionals {
            [] => Ok(Call::new("queue", None).listing(queue_lines)),
            [action, id] if action == "remove" => {
                Ok(Call::new("queue-remove", Some(json!({ "id": id }))))
            }
            [action, queue, max] if action == "max" => match max.parse::<i64>() {
                Ok(max) => Ok(Call::new(
                    "queue-max",
                    Some(json!({ "queue": queue, "max": max })),
                )),
                Err(_) => usage_error("queue max takes an integer from 1 to 8"),
            },
            [action, queue, hold] if action == "hold" => match hold.as_str() {
                "on" | "off" => Ok(Call::new(
                    "queue-hold",
                    Some(json!({ "queue": queue, "hold": hold == "on" })),
                )),
                _ => usage_error("queue hold takes on or off"),
            },
            _ => usage_error(
                "queue expects no argument, remove <item-id>, max <name> <n> or hold <name> on|off",
            ),
        },
        "order" => order_call(positionals, values),
        "followup" => followup_call(positionals, values),
        "schedule" => {
            if positionals[0] == "list" && !values.has("revision") && !values.has("changes") {
                return Ok(Call::new(
                    "schedule-list",
                    Some(json!({"after":positionals[1]})),
                ));
            }
            if positionals[0] == "edit" {
                let revision = values.required("revision")?;
                let changes = v8_json::parse(values.required("changes")?)
                    .or_else(|reason| usage_error(format!("--changes must be JSON: {reason}")))?;
                if !changes.is_object() {
                    return usage_error("--changes must be a JSON object");
                }
                return Ok(Call::new(
                    "schedule-edit",
                    Some(json!({
                        "id":positionals[1], "revision":revision, "changes":changes
                    })),
                )
                .within(WAIT_TIMEOUT_MS));
            }
            if positionals[0] != "show" || values.has("revision") || values.has("changes") {
                return usage_error(
                    "schedule expects show <id> or edit <id> --revision=<sha256> --changes=<json>",
                );
            }
            Ok(
                Call::new("schedule-show", Some(json!({"id":positionals[1]})))
                    .within(WAIT_TIMEOUT_MS),
            )
        }
        "automation" => match positionals {
            [action] if action == "list" => Ok(Call::new("automation-list", None)),
            [action, event] if action == "acknowledge" => Ok(Call::new(
                "automation-acknowledge",
                Some(json!({ "event": event })),
            )),
            _ => usage_error("automation expects list or acknowledge <event>"),
        },
        "ahead" => {
            let action = positionals[0].as_str();
            if action == "list" && positionals.len() == 1 && !values.has("head") {
                return Ok(Call::new("ahead-list", None));
            }
            if positionals.len() != 2
                || !["show", "cancel", "retry", "settle", "publish"].contains(&action)
                || (action != "publish" && values.has("head"))
            {
                return usage_error(
                    "ahead expects list, show/cancel/retry/settle <id>, or publish <id> --head <sha>",
                );
            }
            let params = if action == "publish" {
                json!({"id":positionals[1],"head":values.required("head")?})
            } else {
                json!({"id":positionals[1]})
            };
            Ok(Call::new(&format!("ahead-{action}"), Some(params)).within(THREAD_TIMEOUT_MS))
        }
        "topo" if values.has("json") => {
            if !positionals.is_empty() {
                return usage_error("topo --json takes no topic");
            }
            Ok(Call::new("board", None).feed().within(FEED_TIMEOUT_MS))
        }
        "topo" => Ok(Call::new("board", None).topo(positionals.first().cloned())),
        "control" => Ok(Call::new("board", None).control(values.has("once"))),
        "logs" => logs_call(positionals, values),
        "phone" => phone_call(positionals, values),
        "merge" => {
            Ok(Call::new("merge", Some(json!({"pr": positionals[0]}))).within(THREAD_TIMEOUT_MS))
        }
        "metrics" => {
            let since = values.text("since").unwrap_or("7d");
            if crate::daemon::threads::prune_age_ms(since).is_none_or(|ms| ms == 0) {
                return usage_error(
                    "metrics --since needs a positive integer s, m, h or d (at most 36500d)",
                );
            }
            Ok(Call::new("metrics", Some(json!({"since": since}))))
        }
        "day" => {
            let mut params = json!({});
            if let Some(specialist) = positionals.first() {
                params["specialist"] = json!(specialist);
            }
            if let Some(since) = values.text("since") {
                params["since"] = json!(since);
            }
            Ok(Call::new("day", Some(params)))
        }
        "ask" => ask_call(positionals, values),
        "ask-result" => Ok(by_id(name, positionals)),
        "approve" => {
            let mut params = Map::new();
            params.insert("id".to_string(), json!(positionals[0]));
            insert_text(&mut params, values, "shows");
            Ok(Call::new("approve", Some(Value::Object(params))))
        }
        "thread" => thread_call(positionals, values),
        "project" => project_call(positionals, values),
        "config" => config_call(positionals, values),
        "answer" => {
            let answer = bounded(values.text_of("text", "file")?, "answer", MAX_ASK_BYTES)?;
            Ok(Call::new(
                "answer",
                Some(json!({ "id": positionals[0], "answer": answer })),
            ))
        }
        "inbox" => {
            let mut params = json!({"operation":positionals[0]});
            if values.has("file") {
                params["reply"] = json!(bounded(values.text_of("text", "file")?, "reply", 8192)?);
            }
            Ok(Call::new("agent-inbox", Some(params)))
        }
        "activity" => {
            let Ok(report @ Value::Object(_)) = serde_json::from_str(values.required("json")?)
            else {
                return usage_error("activity --json requires a JSON object");
            };
            Ok(Call::new("work-report", Some(report)))
        }
        "proof" => proof_call(values),
        "question" => question_call(values),
        "withdraw-question" => Ok(Call::new(name, Some(json!({ "id": positionals[0] })))),
        "answer-question" | "answer-worker" => {
            if !values.has("key") && !values.has("text") {
                return usage_error(format!("{name} needs --key or --text"));
            }
            let mut params = Map::new();
            params.insert("id".to_string(), json!(positionals[0]));
            insert_text(&mut params, values, "key");
            insert_text(&mut params, values, "text");
            insert_text(&mut params, values, "shows");
            insert_text(&mut params, values, "seen");
            Ok(Call::new(name, Some(Value::Object(params))))
        }
        "escalate" => {
            if values.has("recommend") == values.has("recommend-text") {
                return usage_error(
                    "escalate needs exactly one of --recommend or --recommend-text",
                );
            }
            let mut params = Map::new();
            params.insert("id".to_string(), json!(positionals[0]));
            params.insert("text".to_string(), json!(values.required("text")?));
            insert_text(&mut params, values, "recommend");
            if let Some(text) = values.text("recommend-text") {
                params.insert("recommendText".to_string(), json!(text));
            }
            Ok(Call::new("escalate", Some(Value::Object(params))))
        }
        "propose" => {
            let args_file = values.required("args-file")?;
            let summary = values.required("summary")?;
            let args = read_json(args_file, "proposal args")?;
            let preconditions = match values.text("preconditions-file") {
                Some(file) => read_json(file, "preconditions")?,
                None => json!([]),
            };
            Ok(Call::new(
                "propose",
                Some(json!({
                    "tool": positionals[0],
                    "args": args,
                    "summary": summary,
                    "preconditions": preconditions,
                })),
            ))
        }
        "note" => match (values.text("text"), values.flag("clear")) {
            (Some(text), false) => {
                // The daemon counts characters after cleaning; this bounds the raw line.
                let text = bounded(text.to_string(), "note", MAX_NOTE_BYTES)?;
                Ok(Call::new("note", Some(json!({ "text": text }))))
            }
            (None, true) => Ok(Call::new("note", Some(json!({ "clear": true })))),
            _ => usage_error("note needs --text <text> or --clear, not both"),
        },
        "remember" => {
            let text = bounded(
                values.text_of("text", "text-file")?,
                "memory text",
                MAX_MEMORY_BYTES,
            )?;
            let mut params = json!({ "text": text });
            match (values.flag("project"), values.flag("shared")) {
                (true, true) => return usage_error("give --project or --shared, not both"),
                (true, false) => params["scope"] = json!("project"),
                (false, true) => params["scope"] = json!("shared"),
                (false, false) => {}
            }
            Ok(Call::new("remember", Some(params)))
        }
        "run" => {
            let cwd = std::env::current_dir().map_err(|error| {
                Refusal::Input(format!("cannot read the current directory: {error}"))
            })?;
            let env = job_env(std::env::vars_os())?;
            let mut params = json!({
                "thread": values.required("thread")?,
                "command": positionals,
                "cwd": cwd.to_string_lossy(),
                "env": env,
            });
            if let Some(resource) = values.text("resource") {
                params["resource"] = json!(resource);
            }
            Ok(Call::new("run", Some(params)))
        }
        "reject" => {
            let mut params = Map::new();
            params.insert("id".to_string(), json!(positionals[0]));
            params.insert("reason".to_string(), json!(values.required("reason")?));
            insert_text(&mut params, values, "note");
            Ok(Call::new("reject", Some(Value::Object(params))))
        }
        "settle" => {
            let outcome = &positionals[1];
            if outcome != "done" && outcome != "failed" {
                return usage_error(format!("settle outcome must be done or failed: {outcome}"));
            }
            Ok(Call::new(
                "settle",
                Some(json!({ "id": positionals[0], "outcome": outcome })),
            ))
        }
        // Admission may wait for another entry, then start a worker thread.
        "review" => {
            Ok(Call::new("review", Some(json!({ "url": positionals[0] })))
                .within(THREAD_TIMEOUT_MS))
        }
        "react" => {
            let (add, remove) = (values.many("add"), values.many("remove"));
            if add.is_none() && remove.is_none() {
                return usage_error("react needs --add or --remove");
            }
            Ok(Call::new(
                "react",
                Some(json!({
                    "url": positionals[0],
                    "add": add.unwrap_or_default(),
                    "remove": remove.unwrap_or_default(),
                })),
            )
            .within(THREAD_TIMEOUT_MS))
        }
        "say" => {
            let texts = values.many("text").unwrap_or_default();
            if texts.len() > 1 {
                return usage_error("Option '--text' cannot be repeated");
            }
            let files = values.many("text-file").unwrap_or_default();
            if files.len() > 1 {
                return usage_error("Option '--text-file' cannot be repeated");
            }
            let raw = match (texts.first(), files.first()) {
                (Some(_), Some(_)) => {
                    return usage_error("use either --text or --text-file, not both");
                }
                (None, None) => {
                    return usage_error("say needs --text <text> or --text-file <path>");
                }
                (Some(inline), None) => inline.clone(),
                (None, Some(path)) => read_utf8_input(path)?,
            };
            let keys = values.many("key").unwrap_or_default();
            if keys.len() > 1 {
                return usage_error("Option '--key' cannot be repeated");
            }
            let body = bounded(raw, "say text", MAX_ASK_BYTES)?;
            if body.trim().is_empty() {
                return input_error("say text must not be empty");
            }
            if body.chars().count() > crate::daemon::slack::say::MAX_SAY_CHARS {
                return input_error(format!(
                    "say text must be at most {} characters",
                    crate::daemon::slack::say::MAX_SAY_CHARS
                ));
            }
            let mut params = json!({
                "target": positionals[0],
                "text": body,
            });
            if let Some(key) = keys.first() {
                params["key"] = json!(key);
            }
            Ok(Call::new("say", Some(params)).within(THREAD_TIMEOUT_MS))
        }
        _ => usage_error(format!("unknown command {name}")),
    }
}

fn parse(argv: &[String]) -> Result<Call, Refusal> {
    let mut compact = false;
    let mut pretty = false;
    let mut rest = argv;
    while let Some(first) = rest.first().map(String::as_str) {
        if first == "--compact" {
            compact = true;
            rest = &rest[1..];
        } else if first == "--pretty" {
            pretty = true;
            rest = &rest[1..];
        } else if first.starts_with("--compact=") {
            return usage_error("Option '--compact' does not take an argument");
        } else if first.starts_with("--pretty=") {
            return usage_error("Option '--pretty' does not take an argument");
        } else {
            break;
        }
    }
    let Some(name) = rest.first() else {
        return usage_error("missing command");
    };
    let Some(spec) = command(name) else {
        return usage_error(format!("unknown command {name}"));
    };
    let mut options: Vec<(&str, Kind)> = spec.options.to_vec();
    options.push(("compact", Kind::Flag));
    options.push(("pretty", Kind::Flag));
    let (positionals, mut values) = match parse_args(&rest[1..], &options) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(message),
    };
    compact |= values.0.remove("compact").is_some();
    pretty |= values.0.remove("pretty").is_some();
    let format = match (compact, pretty) {
        (true, true) => return usage_error("give --compact or --pretty, not both"),
        (true, false) => FormatMode::Compact,
        (false, true) => FormatMode::Pretty,
        (false, false) => FormatMode::Auto,
    };
    let (min, max) = spec.positionals;
    if positionals.len() < min || positionals.len() > max {
        let count = if max == usize::MAX {
            format!("at least {min}")
        } else if min == max {
            min.to_string()
        } else {
            format!("{min} to {max}")
        };
        let hint = if max == 0 && spec.options.iter().any(|(option, _)| *option == "text") {
            ": pass the text with --text <text> or --text-file <path>"
        } else {
            ""
        };
        return usage_error(format!(
            "{name} takes {count} argument{}{hint}",
            if max == 1 { "" } else { "s" }
        ));
    }
    let mut call = build(name, &positionals, &values)?;
    call.format = format;
    Ok(call)
}

/// `logs` and `logs daemon`; the journal filters are checked here, so a bad
/// one never reaches the daemon.
fn logs_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let follow = !values.flag("no-follow");
    let what = match positionals {
        [] => {
            let mut filter = Map::new();
            for name in ["thread", "project", "since"] {
                match values.text(name) {
                    Some("") => return usage_error(format!("logs --{name} must not be empty")),
                    Some(value) => {
                        filter.insert(name.to_string(), json!(value));
                    }
                    None => {}
                }
            }
            if values.text("since").is_some_and(|since| {
                crate::daemon::threads::prune_age_ms(since).is_none_or(|ms| ms == 0)
            }) {
                return usage_error(
                    "logs --since needs a positive integer s, m, h or d (at most 36500d)",
                );
            }
            Logs::Journal(filter)
        }
        [daemon] if daemon == "daemon" => {
            if values.0.keys().any(|key| key != "no-follow") {
                return usage_error("logs daemon takes only --no-follow");
            }
            Logs::Daemon
        }
        _ => return usage_error("logs expects no argument or daemon"),
    };
    let mut call = Call::new("timeline", None);
    call.logs = Some((what, follow));
    Ok(call)
}

/// `phone`: only its pairing and its test ask the daemon, which knows the owner's terminal.
fn phone_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let words: Vec<&str> = positionals.iter().map(String::as_str).collect();
    let mut given: Vec<&str> = values.0.keys().map(String::as_str).collect();
    given.sort_unstable();
    let id = |text: &str| {
        if is_id(text) {
            return Ok(text.to_string());
        }
        usage_error(format!("{text} is not the id of a phone"))
    };
    let command = match (&words[..], &given[..]) {
        (["pair"], []) => return Ok(Call::new("phone-pair", None)),
        (["test"], []) => return Ok(phone_test(None)),
        (["test", phone], []) => return Ok(phone_test(Some(json!({ "phone": id(phone)? })))),
        (["list"], []) => phone::Command::List,
        (["revoke", phone], []) => phone::Command::Revoke(id(phone)?),
        (["enroll"], ["pairing"]) => phone::Command::Enroll(id(values.required("pairing")?)?),
        (["bridge"], ["key", "phone"]) => {
            let Some(key @ (Key::Everyday | Key::Decision)) = Key::named(values.required("key")?)
            else {
                return usage_error("phone bridge --key is everyday or decision");
            };
            phone::Command::Bridge(id(values.required("phone")?)?, key)
        }
        _ => {
            return usage_error(
                "phone expects pair, list, test [<phone-id>], revoke <phone-id>, enroll --pairing <pairing-id> or bridge --phone <phone-id> --key <everyday|decision>",
            );
        }
    };
    let mut call = Call::new("phone-pair", None);
    call.phone = Some(command);
    Ok(call)
}

fn phone_test(params: Option<Value>) -> Call {
    let answers = |result: Option<&Value>| {
        let answers = result.and_then(Value::as_array).into_iter().flatten();
        answers
            .map(|answer| {
                let field = |name: &str| answer[name].as_str().unwrap_or_default();
                format!("{}  {}: {}\n", field("id"), field("name"), field("answer"))
            })
            .collect()
    };
    Call::new("phone-test", params)
        .listing(answers)
        .within(WAIT_TIMEOUT_MS)
}

/// `fleet control`: the cockpit on its own current-thread runtime, or one
/// text picture with `--once`.
fn control(once: bool, env: &dyn Fn(&str) -> Option<String>, output: &mut dyn Output) -> i32 {
    if !once && !(output.is_tty() && std::io::stdin().is_terminal()) {
        output.stderr("fleet control needs a terminal; use --once\n");
        return 1;
    }
    let socket = socket_path(env);
    if once {
        let columns = columns_of(env).min(1_000);
        return match on_local_runtime(once_text(socket, None, columns)) {
            Ok((text, code)) => {
                output.stdout(&text);
                code
            }
            Err(error) => cannot_start(output, &error),
        };
    }
    let color = color_wanted(true, env);
    let truecolor = truecolor_wanted(env);
    on_local_runtime(async move {
        let io = terminal_io();
        let running = start_control(ControlOptions {
            socket,
            fetch: None,
            call: None,
            input: io.stdin,
            output: io.stdout,
            on: io.on,
            now: None,
            repaint_ms: None,
            fetch_every_ms: None,
            timeline: Some(crate::control::journal::default_timeline()),
            timeline_every_ms: None,
            log_path: None,
            series: None,
            series_every_ms: None,
            open: None,
            color,
            truecolor,
        });
        running.done().await
    })
    .unwrap_or_else(|error| cannot_start(output, &error))
}

fn cannot_start(output: &mut dyn Output, error: &std::io::Error) -> i32 {
    output.stderr(&format!("fleet: cannot start the runtime: {error}\n"));
    1
}

/// `String(value)` of a JSON value, as the refusal text prints it.
fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
        Some(other) => js_stringify(other),
    }
}

fn print_topo(
    result: Option<&Value>,
    topic: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
    output: &mut dyn Output,
) -> i32 {
    let home = env("HOME").filter(|home| !home.is_empty());
    let width = columns_of(env) as i64;
    match topo_text(
        result.cloned().unwrap_or(Value::Null),
        topic,
        width,
        home.as_deref(),
    ) {
        Ok(Some(mut lines)) => {
            if topic.is_none() {
                lines
                    .extend(needs_text(result.cloned().unwrap_or(Value::Null)).unwrap_or_default());
            }
            output.stdout(&format!("{}\n", lines.join("\n")));
            0
        }
        Ok(None) => {
            let names = topic_names(result.cloned().unwrap_or(Value::Null)).unwrap_or_default();
            let known = if names.is_empty() {
                "no topic is open".to_string()
            } else {
                format!("topics: {}", names.join(", "))
            };
            output.stderr(&format!(
                "no topic matches {}; {known}\n",
                topic.unwrap_or_default()
            ));
            1
        }
        Err(error) => {
            output.stderr(&format!("fleet: {error}\n"));
            1
        }
    }
}

fn followup_call(positionals: &[String], values: &Values) -> Result<Call, Refusal> {
    let only = |names: &[&str]| values.0.keys().all(|key| names.contains(&key.as_str()));
    match positionals {
        [action] if action == "add" => {
            if !only(&["text", "at", "on", "thread"]) {
                return usage_error("followup add takes --text, --at, --on and --thread");
            }
            let mut params = Map::new();
            for name in ["text", "at", "on", "thread"] {
                insert_text(&mut params, values, name);
            }
            Ok(Call::new("followup-add", Some(Value::Object(params))))
        }
        [action] if action == "list" && values.0.is_empty() => {
            Ok(Call::new("followup-list", None).listing(followup_lines))
        }
        [action, id] if action == "cancel" && values.0.is_empty() => {
            Ok(Call::new("followup-cancel", Some(json!({ "id": id }))))
        }
        _ => usage_error("followup expects add <options>, list or cancel <id>"),
    }
}

fn followup_lines(result: Option<&Value>) -> String {
    let items = result
        .and_then(|result| result.get("followups"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if items.is_empty() {
        return "no open follow-up\n".to_string();
    }
    items
        .iter()
        .map(|item| {
            let field = |name: &str| item.get(name).and_then(Value::as_str).unwrap_or_default();
            let when = if field("dueAt").is_empty() {
                format!("on {}", field("onEvent"))
            } else {
                format!("at {}", field("dueAt"))
            };
            let thread = if field("thread").is_empty() {
                String::new()
            } else {
                format!("  thread {}", field("thread"))
            };
            format!("{}  {when}{thread}  {}\n", field("id"), field("text"))
        })
        .collect()
}

/// One line per queued start: id, queue, state, project/slug, then the
/// thread it started or its error.
fn queue_lines(result: Option<&Value>) -> String {
    let items = result
        .and_then(|result| result.get("items"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if items.is_empty() {
        return "no queued start\n".to_string();
    }
    items
        .iter()
        .map(|item| {
            let field = |name: &str| item.get(name).and_then(Value::as_str).unwrap_or_default();
            let mut line = format!(
                "{}  {}  {}  {}/{}",
                field("id"),
                field("queue"),
                field("state"),
                field("project"),
                field("slug")
            );
            if !field("thread").is_empty() {
                line.push_str(&format!("  thread {}", field("thread")));
            } else if !field("error").is_empty() {
                line.push_str(&format!("  {}", field("error")));
            }
            line + "\n"
        })
        .collect()
}

const MAX_JOB_ENV_BYTES: usize = 512 * 1024;
/// The raw `fleet note --text` line before the daemon cleans and counts it.
const MAX_NOTE_BYTES: usize = 4096;

fn job_env(
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> Result<Map<String, Value>, Refusal> {
    let mut env = Map::new();
    for (key, value) in vars {
        let (Ok(key), Ok(value)) = (key.clone().into_string(), value.into_string()) else {
            return Err(Refusal::Input(format!(
                "cannot run: environment variable {} is not valid UTF-8",
                key.to_string_lossy()
            )));
        };
        env.insert(key, json!(value));
    }
    let size = Value::Object(env.clone()).to_string().len();
    if size > MAX_JOB_ENV_BYTES {
        let largest = env
            .iter()
            .max_by_key(|(_, value)| value.as_str().map_or(0, str::len))
            .map(|(key, _)| key.clone())
            .unwrap_or_default();
        return Err(Refusal::Input(format!(
            "cannot run: the environment is {size} bytes, over {MAX_JOB_ENV_BYTES}; its largest variable is {largest}"
        )));
    }
    Ok(env)
}

/// The pause before the one retry of an `unavailable` reply.
pub(super) const UNAVAILABLE_BACKOFF: Duration = Duration::from_secs(1);

/// The daemon's retryable refusal: the caller's identity was not ready.
pub(super) fn is_unavailable(reply: &Value) -> bool {
    reply.get("ok") == Some(&Value::Bool(false))
        && reply.get("code").and_then(Value::as_str) == Some("unavailable")
}

/// Run `fleet` with `argv` (without the program name); `env` looks a
/// variable up. Returns the exit code.
fn repeatable_read(method: &str, timeout_ms: u64) -> bool {
    timeout_ms == TIMEOUT_MS
        && matches!(
            method,
            "status"
                | "context"
                | "config-show"
                | "ask-result"
                | "day"
                | "automation-list"
                | "ahead-list"
        )
}

/// Start a second repeatable read only if the first misses the soft deadline.
/// Keep the first connection eligible to answer until the original deadline.
fn request_read(
    budget: Duration,
    retry_after: Duration,
    request: impl Fn(u64) -> Result<Value, ClientError> + Send + Sync + 'static,
) -> Result<Value, ClientError> {
    use std::sync::Arc;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    let deadline = Instant::now() + budget;
    let remaining = move || deadline.saturating_duration_since(Instant::now());
    let request = Arc::new(request);
    let (replies, received) = channel();
    let primary = replies.clone();
    let send = Arc::clone(&request);
    if std::thread::Builder::new()
        .spawn(move || {
            let _ = primary.send(send(remaining().as_millis() as u64));
        })
        .is_err()
    {
        return request(remaining().as_millis() as u64);
    }

    let mut failure = match received.recv_timeout(retry_after.min(remaining())) {
        Ok(Err(error @ ClientError::Timeout(_))) => Some(error),
        Ok(result) => return result,
        Err(RecvTimeoutError::Timeout) => None,
        Err(RecvTimeoutError::Disconnected) => {
            return Err(ClientError::Failed("daemon request worker closed".into()));
        }
    };
    let timeout = || ClientError::Timeout(format!("no answer within {} ms", budget.as_millis()));
    if remaining().as_millis() == 0 {
        return Err(failure.unwrap_or_else(timeout));
    }
    let pending = if failure.is_some() { 1 } else { 2 };
    // Each worker owns its socket and shares the original deadline. A slow
    // redundant read cannot hold up the reply that did make it back.
    let _ = std::thread::Builder::new().spawn(move || {
        let _ = replies.send(request(remaining().as_millis() as u64));
    });
    for _ in 0..pending {
        match received.recv_timeout(remaining()) {
            Ok(Ok(reply)) => return Ok(reply),
            Ok(Err(error)) => failure = Some(error),
            Err(_) => break,
        }
    }
    Err(failure.unwrap_or_else(timeout))
}

fn no_reply_text(error: &ClientError, socket: &Path) -> String {
    match error {
        ClientError::Unreachable(reason) => format!(
            "cannot reach the fleet daemon at {}: {reason}{SEE_DAEMON_LOG}",
            socket.to_string_lossy()
        ),
        ClientError::Timeout(reason) => format!(
            "daemon is busy: {reason}; the command may still run: if it changes something, check that before you repeat it"
        ),
        ClientError::Failed(reason) => reason.clone(),
    }
}

pub fn run(argv: &[String], env: &dyn Fn(&str) -> Option<String>, output: &mut dyn Output) -> i32 {
    if argv.first().is_some_and(|first| first == "help")
        || argv
            .iter()
            .take_while(|arg| *arg != "--")
            .any(|arg| arg == "--help" || arg == "-h")
    {
        output.stdout(&format!("{USAGE}\n"));
        return 0;
    }
    let call = match parse(argv) {
        Ok(call) => call,
        Err(Refusal::Usage(message)) => {
            output.stderr(&format!("fleet: {message}\n{}\n", usage_of(argv)));
            return 2;
        }
        Err(Refusal::Input(message)) => {
            output.stderr(&format!("fleet: {message}\n"));
            return 1;
        }
    };
    if let Some(once) = call.control {
        return control(once, env, output);
    }
    if let Some((what, follow)) = call.logs {
        return match what {
            Logs::Journal(filter) => logs::journal(
                &socket_path(env),
                &filter,
                follow,
                color_wanted(output.is_tty(), env),
                output,
            ),
            Logs::Daemon => {
                let home = env("HOME").unwrap_or_default();
                logs::daemon_log(&crate::service::daemon_log(home.as_ref()), follow, output)
            }
        };
    }
    if let Some(command) = call.phone {
        return phone::run(command, env, output);
    }
    let socket = socket_path(env);
    let index_read = call.method == "context"
        && call
            .params
            .as_ref()
            .is_some_and(|params| params["index"] == true);
    let ids_read = call.method == "context"
        && call
            .params
            .as_ref()
            .is_some_and(|params| params.get("ids").is_some());
    let mut body = Map::new();
    body.insert("method".to_string(), json!(&call.method));
    if let Some(params) = call.params {
        body.insert("params".to_string(), params);
    }
    let session = env("FLEET_SESSION_ID").filter(|session| !session.is_empty());
    let has_session = session.is_some();
    // `topo` reads the board without claiming a session: the daemon knows its
    // caller by process, and a claim inherited by a shell outside that
    // session gets the read refused (`daemon/socket.rs` `claim_refusal`).
    let reads_board = call.feed || call.topo.is_some();
    if let Some(session) = session.filter(|_| !reads_board) {
        body.insert("session".to_string(), json!(session));
    }
    let body = Value::Object(body);
    let budget = call.timeout_ms.unwrap_or(TIMEOUT_MS);
    let destination = socket.clone();
    let request = move |attempt| request(&destination, &body, attempt);
    let again = request.clone();
    let reply = if repeatable_read(&call.method, budget) {
        request_read(
            Duration::from_millis(budget),
            Duration::from_millis(budget - 2_000),
            request,
        )
    } else {
        request(budget)
    };
    // The daemon could not classify the caller yet and decided nothing: ask
    // once more after a short pause. The board feed keeps its own deadline.
    let reply = match reply {
        Ok(first) if !call.feed && is_unavailable(&first) => {
            std::thread::sleep(UNAVAILABLE_BACKOFF);
            again(budget)
        }
        other => other,
    };
    if call.feed {
        let fetched = match reply {
            Ok(reply) if reply.get("ok") == Some(&Value::Bool(true)) => {
                Ok(reply.get("result").cloned().unwrap_or(Value::Null))
            }
            Ok(reply) => Err(("error", js_string(reply.get("error")))),
            Err(ClientError::Unreachable(cause)) => Err(("down", cause)),
            Err(ClientError::Timeout(cause)) => Err(("timeout", cause)),
            Err(ClientError::Failed(cause)) => Err(("error", cause)),
        };
        let home = env("HOME").filter(|home| !home.is_empty());
        output.stdout(&format!("{}\n", feed_json(fetched, home.as_deref())));
        return 0;
    }
    let reply = match reply {
        Ok(reply) => reply,
        Err(error) => {
            output.stderr(&format!("fleet: {}\n", no_reply_text(&error, &socket)));
            return 1;
        }
    };
    if reply.get("ok") == Some(&Value::Bool(true)) {
        if let Some(topic) = call.topo {
            return print_topo(reply.get("result"), topic.as_deref(), env, output);
        }
        if let Some(lines) = call.listing {
            output.stdout(&lines(reply.get("result")));
            return 0;
        }
        let result = reply.get("result");
        if call.method == "phone-pair" {
            let fleet = result.and_then(|result| result.get("fleet")?.as_str());
            let command = phone::Command::Pair(fleet.unwrap_or_default().into());
            return phone::run(command, env, output);
        }
        if ids_read
            && !result.and_then(Value::as_object).is_some_and(|object| {
                object.len() == 2
                    && ["threads", "questions"]
                        .iter()
                        .all(|key| object.get(*key).is_some_and(Value::is_array))
            })
        {
            output
                .stderr("fleet: daemon did not return an --ids view; update Fleet and try again\n");
            return 1;
        }
        if let (Some(thread), Some(id), Some(reason)) = (
            call.deferred_of.as_deref(),
            result.and_then(|result| result.get("deferred")?.as_str()),
            result.and_then(|result| result.get("waitsOn")?.as_str()),
        ) {
            output.stdout(&format!(
                "handover {id} of thread {thread} is waiting on {reason}; the thread is not handed over yet\n"
            ));
            return 0;
        }
        if let (Some(thread), Some(id)) = (
            call.cancelled_of.as_deref(),
            result.and_then(|result| result.get("cancelled")?.as_str()),
        ) {
            output.stdout(&format!("handover {id} of thread {thread} cancelled\n"));
            return 0;
        }
        let compact = match call.format {
            FormatMode::Compact => true,
            FormatMode::Pretty => false,
            FormatMode::Auto => index_read || has_session || !output.is_tty(),
        };
        let mut rendered = match result {
            Some(result) if compact => js_stringify(result),
            Some(result) => js_stringify_pretty(result),
            None => "undefined".into(),
        };
        if index_read && rendered.len() >= crate::daemon::coordination_context::INDEX_BYTES {
            rendered = js_stringify(result.unwrap_or(&Value::Null));
            if rendered.len() >= crate::daemon::coordination_context::INDEX_BYTES {
                output.stderr(
                    "fleet: daemon returned an oversized index; update Fleet and try again\n",
                );
                return 1;
            }
        }
        rendered.push('\n');
        output.stdout(&rendered);
        return 0;
    }
    output.stderr(&format!("fleet: {}\n", js_string(reply.get("error"))));
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn proof_upload_requires_a_pair_and_limits_bytes_before_connecting() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("capture.png");
        let path = file.to_str().unwrap();
        let args = ["proof", "--json", "{}", "--before", path, "--after", path].map(String::from);
        fs::write(&file, vec![0; 300 * 1024]).unwrap();
        assert!(parse(&args[..5]).is_err());
        let call = parse(&args).unwrap_or_else(|_| panic!("expected proof command"));
        assert_eq!(call.timeout_ms, Some(THREAD_TIMEOUT_MS));
        assert_eq!(
            call.params.unwrap()["images"][0].as_str().unwrap().len(),
            400 * 1024
        );
        fs::write(&file, vec![0; 300 * 1024 + 1]).unwrap();
        assert!(matches!(parse(&args), Err(Refusal::Input(_))));
    }
    #[test]
    fn phone_takes_its_own_forms_only() {
        let parsed = |line: &str| {
            let argv: Vec<String> = line.split(' ').map(String::from).collect();
            parse(&argv)
        };
        for line in [
            "phone pair",
            "phone list",
            "phone test",
            "phone test 0123456789ab",
            "phone revoke 0123456789ab",
            "phone enroll --pairing 0123456789ab",
            "phone bridge --phone 0123456789ab --key everyday",
            "phone bridge --key decision --phone 0123456789ab",
        ] {
            assert!(parsed(line).is_ok(), "{line}");
        }
        for line in [
            "phone",
            "phone pair now",
            "phone pair --key everyday",
            "phone test Pixel",
            "phone test 0123456789ab 0123456789ab",
            "phone revoke",
            "phone revoke Pixel",
            "phone revoke ../../../../",
            "phone enroll 0123456789ab",
            "phone enroll --pairing 0123",
            "phone bridge --phone 0123456789ab",
            "phone bridge --phone 0123 --key everyday",
            "phone bridge --phone 0123456789ab --key enrolling",
        ] {
            assert!(matches!(parsed(line), Err(Refusal::Usage(_))), "{line}");
        }
    }

    #[test]
    fn a_test_of_the_alerts_has_one_line_for_each_phone() {
        let args = ["phone", "test", "0123456789ab"].map(String::from);
        let call = parse(&args).unwrap_or_else(|_| panic!("expected phone test"));
        assert_eq!(call.method, "phone-test");
        assert_eq!(call.params, Some(json!({"phone": "0123456789ab"})));
        let answers = json!([
            {"id": "0123456789ab", "name": "Pixel 9", "answer": "sent"},
            {"id": "ba9876543210", "name": "Tab", "answer": "not sent: Google is down"},
        ]);
        assert_eq!(
            call.listing.expect("lines")(Some(&answers)),
            "0123456789ab  Pixel 9: sent\nba9876543210  Tab: not sent: Google is down\n"
        );
    }

    #[test]
    fn a_call_without_a_reply_names_the_next_step() {
        let socket = Path::new("/run/fleet.sock");
        for (error, text) in [
            (
                ClientError::Unreachable("connect ENOENT".into()),
                "cannot reach the fleet daemon at /run/fleet.sock: connect ENOENT; the owner can check `fleet logs daemon --no-follow`",
            ),
            (
                ClientError::Timeout("no answer within 10000 ms".into()),
                "daemon is busy: no answer within 10000 ms; the command may still run: if it changes something, check that before you repeat it",
            ),
        ] {
            assert_eq!(no_reply_text(&error, socket), text);
        }
    }

    #[test]
    fn only_read_commands_hedge_within_the_default_deadline() {
        assert!(repeatable_read("status", TIMEOUT_MS));
        assert!(repeatable_read("context", TIMEOUT_MS));
        assert!(!repeatable_read("context", WAIT_TIMEOUT_MS));
        assert!(!repeatable_read("note", TIMEOUT_MS));
        assert!(!repeatable_read("board", TIMEOUT_MS));
    }

    #[test]
    fn a_read_keeps_its_original_reply_eligible_after_starting_a_retry() {
        use std::sync::{Arc, Condvar, Mutex};
        let joined = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
        let workers = Arc::clone(&joined);
        let reply = request_read(
            Duration::from_secs(2),
            Duration::from_millis(25),
            move |budget| {
                let (budgets, retrying) = &*workers;
                let mut seen = budgets.lock().unwrap();
                seen.push(budget);
                if seen.len() == 1 {
                    let (seen, _) = retrying
                        .wait_timeout_while(seen, Duration::from_secs(1), |seen| seen.len() == 1)
                        .unwrap();
                    assert_eq!(seen.len(), 2, "retry started while the primary was pending");
                    Ok(json!("primary reply"))
                } else {
                    retrying.notify_one();
                    Err(ClientError::Timeout("retry timed out".into()))
                }
            },
        )
        .unwrap();
        assert_eq!(reply, "primary reply");
        let budgets = joined.0.lock().unwrap();
        assert!(budgets[0] > budgets[1]);
        assert!(budgets[0] <= 2_000);
    }

    #[test]
    fn a_winning_retry_does_not_wait_for_the_primary_worker() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        };
        let started = Arc::new(AtomicUsize::new(0));
        let (release, blocked) = mpsc::channel();
        let blocked = Arc::new(std::sync::Mutex::new(blocked));
        let workers = Arc::clone(&started);
        let reply = request_read(
            Duration::from_secs(2),
            Duration::from_millis(25),
            move |_| {
                if workers.fetch_add(1, Ordering::SeqCst) == 0 {
                    let _ = blocked.lock().unwrap().recv_timeout(Duration::from_secs(1));
                    workers.fetch_add(1, Ordering::SeqCst);
                    Err(ClientError::Timeout("slow primary".into()))
                } else {
                    Ok(json!("retry reply"))
                }
            },
        )
        .unwrap();
        let running = started.load(Ordering::SeqCst);
        let _ = release.send(());
        assert_eq!(reply, "retry reply");
        assert_eq!(running, 2, "primary still waiting when retry returned");
    }

    #[test]
    fn job_env_refuses_a_variable_that_is_not_utf8_and_names_it() {
        let bad = OsString::from_vec(vec![b'B', 0xff]);
        let vars = vec![
            (OsString::from("A"), OsString::from("1")),
            (OsString::from("K"), bad.clone()),
        ];
        let Err(Refusal::Input(message)) = job_env(vars.into_iter()) else {
            panic!("expected a refusal");
        };
        assert!(message.contains('K'), "{message}");
        let bad_key = vec![(bad, OsString::from("1"))];
        assert!(matches!(
            job_env(bad_key.into_iter()),
            Err(Refusal::Input(_))
        ));
        let Ok(ok) = job_env(vec![(OsString::from("A"), OsString::from("1"))].into_iter()) else {
            panic!("expected env");
        };
        assert_eq!(ok["A"], json!("1"));
        let big = vec![
            (OsString::from("A"), OsString::from("1")),
            (
                OsString::from("BLOB"),
                OsString::from("x".repeat(MAX_JOB_ENV_BYTES)),
            ),
        ];
        let Err(Refusal::Input(message)) = job_env(big.into_iter()) else {
            panic!("expected a refusal");
        };
        assert!(
            message.ends_with("its largest variable is BLOB"),
            "{message}"
        );
        let fits = vec![(
            OsString::from("B"),
            OsString::from("x".repeat(MAX_JOB_ENV_BYTES - 8)),
        )];
        assert!(job_env(fits.into_iter()).is_ok());
        let escaped = vec![(
            OsString::from("B"),
            OsString::from("\u{1}".repeat(MAX_JOB_ENV_BYTES / 4)),
        )];
        assert!(matches!(
            job_env(escaped.into_iter()),
            Err(Refusal::Input(_))
        ));
    }
}

#[test]
fn escalation_text_reaches_the_daemon_as_typed() {
    for typed in ["It's ready.", "L’été est là.", r"JSON writes ' as \u0027"] {
        let args = ["escalate", "q1", "--text", typed, "--recommend-text", typed];
        let params = parse(&args.map(String::from))
            .ok()
            .and_then(|call| call.params)
            .expect("escalation");
        assert_eq!(params["text"], typed);
        assert_eq!(params["recommendText"], typed);
    }
}

#[test]
fn group_questions_needs_only_one_inline_command() {
    let parse_group =
        |args: &[&str]| parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let call = parse_group(&["question", "--group", r#"{"title":"it\u0027s mine"}"#])
        .ok()
        .expect("group");
    assert_eq!(call.method, "group-questions");
    assert_eq!(call.params.unwrap()["title"], "it's mine");
    assert!(parse_group(&["question", "--group", "{}", "--plan"]).is_err());
    assert!(parse_group(&["question", "--group", "["]).is_err());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("group.json");
    fs::write(&path, r#"{"title":"visual choice"}"#).unwrap();
    let path = path.to_str().unwrap();
    let file = parse_group(&["question", "--group-file", path])
        .ok()
        .unwrap();
    assert_eq!(file.params.unwrap()["title"], "visual choice");
    assert!(parse_group(&["question", "--group-file", path, "--group", "{}"]).is_err());
    assert!(parse_group(&["question", "--group-file", path, "--plan"]).is_err());
}

#[test]
fn activity_requires_one_structured_report() {
    let report = |payload: &str| parse(&["activity", "--json", payload].map(String::from));
    assert!(report("[]").is_err());
    let call = report(r#"{"phase":"tests"}"#).ok().unwrap();
    assert_eq!(call.method, "work-report");
    assert_eq!(call.params.unwrap()["phase"], "tests");
}

#[test]
fn inbox_reads_by_operation_and_takes_the_reply_from_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reply.txt");
    std::fs::write(&path, "Réponse privée").unwrap();
    let call = parse(&["inbox", "op"].map(String::from)).ok().unwrap();
    assert_eq!(call.method, "agent-inbox");
    assert_eq!(call.params, Some(json!({"operation":"op"})));
    let reply = parse(&["inbox", "op", "--file", path.to_str().unwrap()].map(String::from))
        .ok()
        .unwrap();
    assert_eq!(
        reply.params,
        Some(json!({"operation":"op","reply":"Réponse privée"}))
    );
    assert!(parse(&["inbox", "op", "--text", "message"].map(String::from)).is_err());
}
