//! The commands Fleet spawns, as this same binary under another name.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const REAL_GIT: &str = "/usr/bin/git";
/// Production means over seven days on the owner's machine.
pub const FETCH_MS: u64 = 2_600;
const AGENT_BOOT_MS: u64 = 1_500;
pub const HANG: &str = "claude.hang";

/// Runs the double this process was called as, or returns when it is the bench.
pub fn dispatch() {
    let args: Vec<String> = std::env::args().collect();
    let called = Path::new(&args[0]);
    if called.ends_with("claude") {
        crate::wakes::before_boot();
    }
    let code = match called.file_name().and_then(|name| name.to_str()) {
        Some("hc") => crate::hc::main(&args[1..]),
        Some("gh") => gh(&bin_dir(called), &args[1..]),
        Some("git") => git(&args[1..]),
        Some(kind @ ("claude" | "codex")) => agent(&bin_dir(called), kind, &args[1..]),
        _ => return,
    };
    std::process::exit(code);
}

fn bin_dir(called: &Path) -> PathBuf {
    called.parent().expect("called by its path").to_path_buf()
}

pub fn install(bin: &Path) {
    let me = std::env::current_exe().expect("own path");
    for name in ["hc", "gh", "git", "claude", "codex"] {
        symlink(&me, bin.join(name)).expect("link a double");
    }
}

const HEARD: &str = "heard";
/// What an agent records at the end of the turn `Work for <ms> ms.` asked for.
pub const RESTS: &str = "At rest after";

/// The state an agent reports, then its empty input box.
fn at_rest(kind: &str) -> String {
    let input = match kind {
        "codex" => "\r\n›\r\n\r\n",
        _ => "────\r\n❯\r\n────\r\n",
    };
    format!("\r\n\x1b]7501;state=idle:app={kind}\x1b\\\r\n{input}")
}

/// A message an agent has read, and the folder and commit it was in by then.
#[derive(Debug, Deserialize, Serialize)]
pub struct Heard {
    pub text: String,
    pub place: PathBuf,
    pub head: String,
}

/// Every message the agents of this run have read, in order.
pub fn heard(root: &Path) -> Vec<Heard> {
    let lines = fs::read_to_string(root.join(HEARD)).unwrap_or_default();
    // A line without its end is still being written.
    lines
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .map(|line| serde_json::from_str(line).expect("a message"))
        .collect()
}

fn hear(text: &str) {
    let root = PathBuf::from(std::env::var_os(crate::INSIDE).expect("a bench root"));
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(root.join(HEARD))
        .expect("open the messages");
    let place = std::env::current_dir().expect("the agent's folder");
    let head = if place.join(".git").exists() {
        let read = Command::new(REAL_GIT).args(["rev-parse", "HEAD"]).output();
        String::from_utf8(read.expect("read the commit").stdout).expect("a commit")
    } else {
        String::new()
    };
    let heard = json!(Heard {
        text: text.into(),
        place,
        head: head.trim().into(),
    });
    file.write_all(format!("{heard}\n").as_bytes())
        .expect("record the message");
}

/// How the `gh` double fails.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Fault {
    Offline,
    /// The connection drops during a call about several PRs.
    Cut,
    Limited,
}

impl Fault {
    fn said(self) -> &'static str {
        match self {
            Self::Offline => {
                "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com"
            }
            Self::Cut => "Post \"https://api.github.com/graphql\": unexpected EOF",
            Self::Limited => "GraphQL: API rate limit exceeded",
        }
    }
}

/// The GitHub the `gh` double answers from.
pub struct GitHub {
    bin: PathBuf,
    pub prs: Vec<Value>,
    pub delay_ms: u64,
    /// What each more PR adds to a call about several.
    pub per_pr_ms: u64,
    pub fault: Option<Fault>,
}

impl GitHub {
    pub fn new(bin: &Path) -> Self {
        Self {
            bin: bin.to_path_buf(),
            prs: Vec::new(),
            delay_ms: 0,
            per_pr_ms: 0,
            fault: None,
        }
    }

    pub fn save(&self) {
        let state = json!({"prs": self.prs, "delayMs": self.delay_ms, "perPrMs": self.per_pr_ms, "fault": self.fault});
        fs::write(self.bin.join("gh.json"), state.to_string()).expect("write the GitHub state");
        fs::write(self.bin.join("gh.calls"), "").expect("reset the calls");
    }

    /// Fleet survives a `gh` that fails; a bench whose double refused a command
    /// measured something else.
    pub fn assert_understood(&self) {
        let refused = fs::read_to_string(self.bin.join("gh.refused")).unwrap_or_default();
        assert!(refused.is_empty(), "the gh double refused:\n{refused}");
    }

    /// The commands since the last `save`, one line each.
    pub fn calls(&self) -> usize {
        fs::read_to_string(self.bin.join("gh.calls"))
            .expect("read the calls")
            .lines()
            .count()
    }

    pub fn update(&self) {
        let calls = fs::read(self.bin.join("gh.calls")).unwrap_or_default();
        self.save();
        fs::write(self.bin.join("gh.calls"), calls).expect("keep the calls");
    }
}

fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.get(at + 1).map(String::as_str)
}

fn gh(bin: &Path, args: &[String]) -> i32 {
    let mut calls = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(bin.join("gh.calls"))
        .expect("open the calls");
    writeln!(calls, "{}", args.join(" ").replace('\n', " ")).expect("record the call");
    let state: Value =
        serde_json::from_slice(&fs::read(bin.join("gh.json")).expect("read the GitHub state"))
            .expect("a GitHub state");
    let fault: Option<Fault> = serde_json::from_value(state["fault"].clone()).expect("a fault");
    let asked: usize = args
        .iter()
        .map(|arg| arg.matches(": repository(").count())
        .sum();
    let ms = |name: &str| state[name].as_u64().unwrap_or(0);
    let wait = ms("delayMs") + ms("perPrMs") * asked.saturating_sub(1) as u64;
    std::thread::sleep(Duration::from_millis(wait));
    match reply(state["prs"].as_array().expect("prs"), args) {
        Ok(answer) => match fault.filter(|fault| *fault != Fault::Cut || asked > 0) {
            Some(fault) => {
                eprintln!("{}", fault.said());
                1
            }
            None => {
                println!("{answer}");
                0
            }
        },
        Err(why) => {
            let mut refused = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(bin.join("gh.refused"))
                .expect("open the refusals");
            writeln!(refused, "{why}: gh {}", args.join(" ")).expect("record the refusal");
            eprintln!("the gh double: {why}");
            1
        }
    }
}

/// What Fleet may ask of a PR. An unknown field is refused without any PR too.
const FIELDS: [&str; 11] = [
    "number",
    "url",
    "state",
    "headRefOid",
    "headRefName",
    "isCrossRepository",
    "isDraft",
    "reviewDecision",
    "statusCheckRollup",
    "author",
    "reviews",
];

/// The fields `--json` asks for, as `gh` prints them.
fn project(pr: &Value, fields: &str) -> Result<Value, String> {
    let picked: Result<serde_json::Map<String, Value>, String> = fields
        .split(',')
        .map(|field| match pr.get(field) {
            Some(value) => Ok((field.to_string(), value.clone())),
            None => Err(format!("no field {field} in the synthetic PR")),
        })
        .collect();
    picked.map(Value::Object)
}

fn reply(prs: &[Value], args: &[String]) -> Result<Value, String> {
    let fields = || {
        let fields = after(args, "--json").ok_or("no --json")?;
        match fields.split(',').find(|field| !FIELDS.contains(field)) {
            Some(unknown) => Err(format!("no field {unknown} in a PR")),
            None => Ok(fields),
        }
    };
    let words: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    match words[..] {
        ["pr", "view"] => {
            let pr = prs.iter().find(|pr| pr["url"] == args[2].as_str());
            project(pr.ok_or("unknown PR")?, fields()?)
        }
        ["pr", "list"] => {
            let head = after(args, "--head").ok_or("no --head")?;
            let fields = fields()?;
            let state = after(args, "--state").unwrap_or("open").to_uppercase();
            if !["OPEN", "CLOSED", "MERGED", "ALL"].contains(&state.as_str()) {
                return Err(format!("no state {state}"));
            }
            prs.iter()
                .filter(|pr| pr["headRefName"] == head)
                .filter(|pr| state == "ALL" || pr["state"] == state)
                .map(|pr| project(pr, fields))
                .collect()
        }
        ["api", "graphql"] => answer(prs, after(args, "-f").ok_or("no query")?),
        _ => Err("unknown command".into()),
    }
}

/// One field of a GraphQL selection. A fragment is named `...Type`.
struct Field {
    key: String,
    name: String,
    args: Vec<(String, Value)>,
    fields: Vec<Field>,
}

/// A GraphQL value; an enum name reads as its text.
fn literal(word: &str) -> Value {
    serde_json::from_str(word).unwrap_or_else(|_| word.into())
}

/// Reads the fields up to the `}` that closes them.
fn selection(words: &mut std::iter::Peekable<std::slice::Iter<'_, String>>) -> Vec<Field> {
    let mut fields = Vec::new();
    while let Some(word) = words.next().filter(|word| *word != "}") {
        let mut field = Field {
            key: word.clone(),
            name: word.clone(),
            args: Vec::new(),
            fields: Vec::new(),
        };
        if word == "..." {
            field.name = format!("...{}", words.nth(1).expect("a type after `on`"));
        }
        if words.next_if(|word| *word == ":").is_some() {
            field.name = words.next().expect("a field after its alias").clone();
        }
        if words.next_if(|word| *word == "(").is_some() {
            while let Some(name) = words.next().filter(|word| *word != ")") {
                words.next();
                let value = match words.next().expect("a value").as_str() {
                    "[" => words
                        .by_ref()
                        .take_while(|word| *word != "]")
                        .map(|word| literal(word))
                        .collect(),
                    word => literal(word),
                };
                field.args.push((name.clone(), value));
            }
        }
        if words.next_if(|word| *word == "{").is_some() {
            field.fields = selection(words);
        }
        fields.push(field);
    }
    fields
}

/// What GitHub's GraphQL API answers to `query`, with the asked fields only.
fn answer(prs: &[Value], query: &str) -> Result<Value, String> {
    let word = regex::Regex::new(r#""(?:[^"\\]|\\.)*"|\.\.\.|\w+|[{}():\[\]]"#).expect("a pattern");
    let (_, query) = query.split_once('{').ok_or("no selection")?;
    let words: Vec<String> = word
        .find_iter(query)
        .map(|word| word.as_str().into())
        .collect();
    let github = json!({ "prs": prs });
    Ok(json!({ "data": resolve(&github, &selection(&mut words.iter().peekable()))? }))
}

fn resolve(object: &Value, fields: &[Field]) -> Result<Value, String> {
    let mut found = serde_json::Map::new();
    for field in fields {
        let arg = |name: &str| {
            let arg = field.args.iter().find(|(known, _)| known == name);
            arg.map(|(_, value)| value).ok_or(format!("no {name}"))
        };
        let page = |nodes: Vec<Value>| json!({"totalCount": nodes.len(), "nodes": nodes});
        let listed = |name: &str| object[name].as_array().cloned().unwrap_or_default();
        let value = match field.name.as_str() {
            "...CheckRun" | "...StatusContext" => {
                if object.get("status").is_some() == (field.name == "...CheckRun") {
                    let fragment = resolve(object, &field.fields)?;
                    found.extend(fragment.as_object().cloned().expect("an object"));
                }
                continue;
            }
            "repository" => {
                let (owner, name) = (arg("owner")?, arg("name")?);
                let home = format!(
                    "https://github.com/{}/{}/pull/",
                    owner.as_str().unwrap_or_default(),
                    name.as_str().unwrap_or_default()
                );
                let ours =
                    |pr: &Value| pr["url"].as_str().is_some_and(|url| url.starts_with(&home));
                json!({"prs": listed("prs").into_iter().filter(ours).collect::<Vec<_>>()})
            }
            "pullRequest" => {
                let number = arg("number")?;
                let pr = listed("prs").into_iter().find(|pr| pr["number"] == *number);
                let mut pr = pr.ok_or("unknown PR")?;
                let checks = page(pr["statusCheckRollup"].as_array().cloned().expect("checks"));
                pr["commits"] =
                    json!({"nodes": [{"commit": {"statusCheckRollup": {"contexts": checks}}}]});
                pr["reviews"] = page(pr["reviews"].as_array().cloned().expect("reviews"));
                pr
            }
            "pullRequests" => {
                let head = arg("headRefName")?;
                let states = arg("states").ok().and_then(Value::as_array);
                let known = [json!("OPEN"), json!("CLOSED"), json!("MERGED")];
                if let Some(odd) =
                    states.and_then(|all| all.iter().find(|one| !known.contains(one)))
                {
                    return Err(format!("no state {odd}"));
                }
                page(
                    listed("prs")
                        .into_iter()
                        .filter(|pr| pr["headRefName"] == *head)
                        .filter(|pr| states.is_none_or(|states| states.contains(&pr["state"])))
                        .collect(),
                )
            }
            name => object
                .get(name)
                .cloned()
                .ok_or(format!("no field {name}"))?,
        };
        let value = match value {
            value if field.fields.is_empty() => value,
            Value::Array(items) => items
                .iter()
                .map(|item| resolve(item, &field.fields))
                .collect::<Result<_, _>>()?,
            value => resolve(&value, &field.fields)?,
        };
        found.insert(field.key.clone(), value);
    }
    Ok(Value::Object(found))
}

fn git(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "fetch" || arg == "ls-remote") {
        let ms = std::env::var("QUEUE_FETCH_MS").map(|ms| ms.parse().expect("milliseconds"));
        std::thread::sleep(Duration::from_millis(ms.unwrap_or(FETCH_MS)));
        if args.iter().any(|arg| arg == "fetch") && std::env::var_os("QUEUE_FETCH_FAILS").is_some()
        {
            eprintln!("fatal: unable to access the origin");
            return 128;
        }
    }
    let error = Command::new(REAL_GIT).args(args).exec();
    panic!("cannot run git: {error}");
}

/// An agent that reports its state with OSC 7501, echoes what it is sent and
/// records each message it has read to the end. It shows an empty input box
/// when it rests. The first one to find the file [`HANG`] takes it and never
/// comes up.
fn agent(bin: &Path, kind: &str, args: &[String]) -> i32 {
    if fs::remove_file(bin.join(HANG)).is_ok() {
        std::thread::sleep(Duration::from_secs(600));
    }
    std::thread::sleep(Duration::from_millis(AGENT_BOOT_MS));
    // SAFETY: termios is plain data, and stdin is this process's own terminal.
    unsafe {
        let mut mode: libc::termios = std::mem::zeroed();
        assert_eq!(libc::tcgetattr(0, &mut mode), 0, "the agent needs a tty");
        libc::cfmakeraw(&mut mode);
        libc::tcsetattr(0, libc::TCSANOW, &mode);
    }
    let mut out = std::io::stdout();
    let mut say = |text: &str| {
        out.write_all(text.as_bytes()).expect("print");
        out.flush().expect("flush");
    };
    // A harness also takes its first message on its command line.
    if !args.is_empty() {
        hear(&args.join(" "));
    }
    say("agent ready");
    say(&at_rest(kind));
    let mut typed = [0; 4096];
    let mut message = Vec::new();
    while let Ok(read @ 1..) = std::io::stdin().read(&mut typed) {
        say(&String::from_utf8_lossy(&typed[..read]));
        message.extend_from_slice(&typed[..read]);
        while let Some(end) = message.iter().position(|byte| *byte == b'\r') {
            let read: Vec<u8> = message.drain(..=end).collect();
            let read = String::from_utf8_lossy(&read[..end]).into_owned();
            hear(&read);
            say(&format!("\r\n\x1b]7501;state=working:app={kind}\x1b\\"));
            let work = read.split_once("Work for ").and_then(|(_, rest)| {
                let (ms, _) = rest.split_once(" ms.")?;
                ms.parse().ok()
            });
            if let Some(ms) = work {
                std::thread::sleep(Duration::from_millis(ms));
                hear(&format!("{RESTS} {ms} ms."));
            }
            say(&at_rest(kind));
        }
    }
    0
}
