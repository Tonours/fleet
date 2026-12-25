use super::proposals::MEMORY_TOOL;
use super::socket::{CallError, CallResult};
use crate::board::detail::HIDDEN;
use crate::exec::shell_quote;
use crate::harness::allow::{allowed, not_allowed, outside_allow};
use crate::json::{js_stringify, sha256_hex};
use crate::storage::db::{ProposalRecord, QuestionOption, QuestionRecord};
use regex::Regex;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::LazyLock;

pub const MAX_SHOWN: usize = 300;
/// The fleet commands the chief-of-staff runs without a permission prompt.
pub const CHIEF_FLEET: [&str; 24] = [
    "status",
    "context",
    "ask",
    "ask-result",
    "answer",
    "thread",
    "project",
    "config",
    "approve",
    "answer-question",
    "reject",
    "settle",
    "review",
    "escalate",
    "topo",
    "pause",
    "resume",
    "fresh",
    "restart",
    "jump",
    "question",
    "remember",
    "job",
    "queue",
];
pub const CHIEF_GH_READS: [&str; 4] = ["pr view", "pr diff", "pr checks", "issue view"];
pub const CHIEF_LINEAR_SERVERS: [&str; 2] = ["mcp__claude_ai_Linear", "mcp__linear"];
pub const CHIEF_LINEAR_READS: [&str; 5] = [
    "get_issue",
    "list_comments",
    "list_issues",
    "get_project",
    "get_document",
];

const GH_BIN: &str = r"(?:\S+=\S*\s+|command\s+)*(?:\S*/)?\bgh(?:\s+(?:-R|--repo)[\s=]+\S+)?";
const SLEEP_CMD: &str = r#"(?m)(?:^|[;&|(\{"']|\b(?:do|then|while|until))\s*sleep\s+["']?[\d$]"#;
const GAP: &str = r"[\s\\]*";
const PR_READ: &str =
    r"\s+(?:pr\s+(?:checks|view|status)|run\s+view|api\s+\S*/(?:check-runs|statuses|status))\b";

static WATCH: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(r"{GH_BIN}\s+(pr\s+checks\b[^|;&\n]*--watch|run\s+watch)\b");
    Regex::new(&pattern).expect("valid pattern")
});
static LOOP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(until|while|for)\b").expect("valid pattern"));
static PR_POLL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("{GH_BIN}{PR_READ}")).expect("valid pattern"));
static SLEEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(SLEEP_CMD).expect("valid pattern"));
static SLEEP_THEN_POLL: LazyLock<Regex> = LazyLock::new(|| {
    let pattern =
        format!(r"{SLEEP_CMD}[^;&|\n]*(?:(?:&&|\|\||;|\n){GAP}(?:true|:)?{GAP})+{GH_BIN}{PR_READ}");
    Regex::new(&pattern).expect("valid pattern")
});
static WATCH_POLL: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(r"\bwatch\b[^|;&\n]*{GH_BIN}{PR_READ}");
    Regex::new(&pattern).expect("valid pattern")
});
static SCHEDULED_PR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bgh\s+pr\b|(?i:\bprs?\b)|\bCI\b|(?i:pull requests?)").expect("valid pattern")
});
/// The command that answers a private message, exactly as Fleet types it. The
/// shell runs no line of that reply. It could run what any other shape holds.
static TYPED_REPLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[ \t\n]*fleet inbox [A-Za-z0-9-]+ --file /dev/stdin <<[ \t]*(?:'[A-Za-z0-9_-]+'|"[A-Za-z0-9_-]+")[ \t]*\n"#)
        .expect("valid pattern")
});

pub fn shown(line: String) -> Option<String> {
    (line.chars().count() <= MAX_SHOWN
        && !HIDDEN.is_match(&line)
        && !line.contains(['"', '$', '`', '\\']))
    .then_some(line)
}

/// `flatShows`: a text too long or too rich for a shows line, flattened:
/// `'` for a double quote or backtick, `·` for `$` or `\`, each run of
/// whitespace one space, and cut with `…` so that `suffix` still fits whole.
fn flat_shows(text: &str, suffix: &str) -> Option<String> {
    let flat = text
        .chars()
        .map(|c| match c {
            '"' | '`' => '\'',
            '$' | '\\' => '·',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if HIDDEN.is_match(&flat) {
        return None;
    }
    let room = MAX_SHOWN.checked_sub(suffix.chars().count())?;
    let body = if flat.chars().count() <= room {
        flat
    } else {
        format!(
            "{}…",
            flat.chars().take(room.checked_sub(1)?).collect::<String>()
        )
    };
    shown(format!("{body}{suffix}"))
}

pub fn proposal_shows(proposal: &ProposalRecord) -> Option<String> {
    if proposal.tool != MEMORY_TOOL {
        return None;
    }
    let field = |name: &str| proposal.args.get(name).and_then(Value::as_str);
    shown(format!(
        "remember for {} {}: {}",
        field("scope")?,
        field("owner")?,
        field("text")?
    ))
}

pub fn check_shows(what: &str, line: Option<String>, shows: &str) -> CallResult<()> {
    match line {
        None => Err(CallError::other(format!(
            "{what} has no one-line form; decide it from the CLI after `fleet context`, or in `fleet control`"
        ))),
        Some(line) if line != shows => Err(CallError::other(format!(
            "--shows does not match {what}, which shows: {line}"
        ))),
        Some(_) => Ok(()),
    }
}

/// The question whole, or flattened when the whole does not fit a line.
pub fn question_shows(question: &QuestionRecord) -> Option<String> {
    shown(question.text.clone()).or_else(|| flat_shows(&question.text, ""))
}

pub fn option_shows(question: &QuestionRecord, option: &QuestionOption) -> Option<String> {
    let suffix = format!(" / {}: {}", option.key, option.label);
    shown(format!("{}{suffix}", question.text)).or_else(|| flat_shows(&question.text, &suffix))
}

/// The token `item` returns with a question and `answer-question` compares:
/// the hash of what `question_json` draws (the escalation in place of the
/// text) and of the opening, so a reopened question needs a fresh `item`.
pub fn question_seen(question: &QuestionRecord) -> String {
    sha256_hex(&js_stringify(&json!({
        "id": question.id,
        "opened": question.opened,
        "text": question.escalation.as_ref().unwrap_or(&question.text),
        "options": question.options,
        "recommended": question.recommended,
        "recommendedText": question.recommended_text,
    })))
}

/// The fleet-guard Pi extension, calling `fleet_bin hook` on each bash call.
pub fn pi_guard(fleet_bin: &str) -> String {
    include_str!("fleet-guard.ts").replace("\"__FLEET__\"", &json!(fleet_bin).to_string())
}

pub fn hook_settings(fleet_bin: &str) -> String {
    json!({
        "disableAllHooks": false,
        "hooks": {
            "PreToolUse": [{
                "matcher": "Bash|Monitor|CronCreate",
                "hooks": [{
                    "type": "command",
                    "command": format!("{} hook", shell_quote(fleet_bin)),
                    "onFailure": "block",
                }],
            }],
        },
    })
    .to_string()
}

/// The largest settings file a `--settings` may name.
const SETTINGS_BYTES: u64 = 1 << 20;

/// Claude applies only the last `--settings`, so this folds every one in
/// `args` (a JSON string, or a file relative to `cwd`) and then the hook into
/// one: objects merged, arrays appended, later scalars winning. The owner's
/// `disableAllHooks: true` drops their own hooks, never fleet's. The fold goes
/// to the private file `out`, named where the first `--settings` was (the
/// hook alone goes before any `--`), so no
/// setting shows on a command line or in a log. An unreadable or invalid value
/// leaves `args` as they are, the hook appended, and is returned.
pub fn with_settings(
    args: &mut Vec<String>,
    hook: &str,
    cwd: &Path,
    out: &Path,
) -> Result<(), String> {
    with_settings_fingerprint(args, hook, cwd, out).map(drop)
}

pub(super) fn with_settings_fingerprint(
    args: &mut Vec<String>,
    hook: &str,
    cwd: &Path,
    out: &Path,
) -> Result<Option<String>, String> {
    let mut rest = Vec::new();
    let mut values = Vec::new();
    let mut at = None;
    let mut each = args.iter();
    while let Some(arg) = each.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(each.by_ref().cloned());
            break;
        }
        let value = match arg.strip_prefix("--settings=") {
            Some(value) => Some(value),
            None if arg == "--settings" => each.next().map(String::as_str),
            None => None,
        };
        match value {
            Some(value) => {
                at.get_or_insert(rest.len());
                values.push(value);
            }
            None => rest.push(arg.clone()),
        }
    }
    let folded = match at {
        None => Ok(None),
        Some(at) => fold_settings(&values, hook, cwd).and_then(|settings| {
            write_private(out, &settings)?;
            Ok(Some((at, sha256_hex(&settings))))
        }),
    };
    let (mut kept, at, flag) = match &folded {
        Ok(Some((at, _))) => (rest, *at, out.to_string_lossy().into_owned()),
        Ok(None) | Err(_) => {
            let kept = args.clone();
            let end = kept
                .iter()
                .position(|arg| arg == "--")
                .unwrap_or(kept.len());
            (kept, end, hook.to_string())
        }
    };
    kept.splice(at..at, ["--settings".to_string(), flag]);
    *args = kept;
    folded.map(|result| result.map(|(_, sha256)| sha256))
}

fn fold_settings(values: &[&str], hook: &str, cwd: &Path) -> Result<String, String> {
    let mut owner = json!({});
    for value in values {
        let shown = if value.contains(['{', '[', '"', '\n']) {
            "JSON"
        } else {
            value
        };
        let (text, anchor) = if value.trim_start().starts_with('{') {
            (value.to_string(), cwd.to_path_buf())
        } else {
            let path = cwd.join(value);
            let text =
                read_settings(&path).map_err(|error| format!("--settings {shown}: {error}"))?;
            (text, path.parent().unwrap_or(cwd).to_path_buf())
        };
        match serde_json::from_str(&text) {
            Ok(mut object @ Value::Object(_)) => {
                anchor_rules(&mut object, &anchor);
                merge(&mut owner, object);
            }
            Ok(_) => return Err(format!("--settings {shown}: not a JSON object")),
            Err(error) => return Err(format!("--settings {shown}: {error}")),
        }
    }
    if owner.get("disableAllHooks") == Some(&Value::Bool(true))
        && let Some(owner) = owner.as_object_mut()
    {
        owner.remove("hooks");
    }
    let hook = serde_json::from_str(hook).map_err(|error| format!("--settings hook: {error}"))?;
    merge(&mut owner, hook);
    Ok(owner.to_string())
}

/// The tools whose rules take a path, where `/path` means the settings
/// source's own folder.
const PATH_TOOLS: [&str; 6] = ["Read", "Edit", "Write", "NotebookEdit", "Glob", "Grep"];

/// Makes each `Tool(/path)` rule absolute (`Tool(//<anchor>/path)`): Claude
/// anchors `/path` at the folder of the `--settings` file, or the working
/// folder for a JSON string, and the fold moves the rule to another file.
fn anchor_rules(settings: &mut Value, anchor: &Path) {
    let Some(permissions) = settings
        .get_mut("permissions")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    // The folder is a literal path; the rule's own path keeps its patterns.
    let root: String = anchor
        .display()
        .to_string()
        .chars()
        .flat_map(|char| {
            let escaped = matches!(char, '\\' | '*' | '?' | '[' | ']');
            escaped.then_some('\\').into_iter().chain([char])
        })
        .collect();
    for key in ["allow", "deny", "ask"] {
        let Some(rules) = permissions.get_mut(key).and_then(Value::as_array_mut) else {
            continue;
        };
        for rule in rules.iter_mut() {
            let Some(text) = rule.as_str() else {
                continue;
            };
            let anchored = PATH_TOOLS.iter().find_map(|tool| {
                let path = text.strip_prefix(tool)?.strip_prefix("(/")?;
                (!path.starts_with('/')).then(|| format!("{tool}(/{root}/{path}"))
            });
            if let Some(anchored) = anchored {
                *rule = Value::String(anchored);
            }
        }
    }
}

/// A regular file only, checked on the open descriptor and bounded, so a FIFO
/// or a device never blocks the daemon.
pub(super) fn read_settings(path: &Path) -> Result<String, String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("not a regular file".into());
    }
    if metadata.len() > SETTINGS_BYTES {
        return Err(format!("larger than {SETTINGS_BYTES} bytes"));
    }
    let mut text = String::new();
    file.take(SETTINGS_BYTES)
        .read_to_string(&mut text)
        .map_err(|error| error.to_string())?;
    Ok(text)
}

pub(super) fn write_private(out: &Path, settings: &str) -> Result<(), String> {
    let fail = |error: std::io::Error| format!("--settings {}: {error}", out.display());
    let scratch = out.with_extension("json.tmp");
    let _ = std::fs::remove_file(&scratch);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&scratch)
        .and_then(|mut file| file.write_all(settings.as_bytes()))
        .and_then(|()| std::fs::rename(&scratch, out))
        .map_err(fail)
}

fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(base), Value::Object(over)) => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (Value::Array(base), Value::Array(over)) => base.extend(over),
        (slot, over) => *slot = over,
    }
}

pub fn chief_rules() -> Vec<String> {
    let fleet = CHIEF_FLEET
        .iter()
        .map(|command| format!("Bash(fleet {command}:*)"));
    let linear = CHIEF_LINEAR_SERVERS.iter().flat_map(|server| {
        CHIEF_LINEAR_READS
            .iter()
            .map(move |tool| format!("{server}__{tool}"))
    });
    let gh = CHIEF_GH_READS
        .iter()
        .map(|command| format!("Bash(gh {command}:*)"));
    fleet.chain(gh).chain(linear).collect()
}

/// The `fleet hook` reply to a `PreToolUse` input: a deny for a session that
/// would poll the PR or its checks, which fleet wakes it for, or, under an `allow` list, for a tool the list does
/// not allow; none lets the tool run.
pub fn hook_reply(input: &str, allow: Option<&[String]>) -> Option<String> {
    hook_refusal(input, allow).map(|refusal| refusal.reply)
}

/// A `fleet hook` deny: the reply to print and what a friction count needs,
/// the rule that denied and the tool's name (never its command).
pub struct HookRefusal {
    pub reply: String,
    pub rule: &'static str,
    pub tool: String,
}

/// The friction rule of a poll deny.
pub const RULE_ANTI_POLL: &str = "anti-poll";
/// The friction rule of an `allow` deny.
pub const RULE_ALLOW: &str = "allow";
/// The friction rule of a private reply that the shell would cut.
pub const RULE_REPLY: &str = "reply";
/// The rules a hook may report.
pub const RULES: [&str; 3] = [RULE_ANTI_POLL, RULE_ALLOW, RULE_REPLY];

/// The tool names a friction line may carry. Any other name, which could
/// be a caller's own text, is counted as `other`.
const FRICTION_TOOLS: &[&str] = &[
    "Bash",
    "CronCreate",
    "Edit",
    "Glob",
    "Grep",
    "Monitor",
    "MultiEdit",
    "NotebookEdit",
    "Read",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// The label of `tool` in a friction line.
pub fn friction_tool(tool: &str) -> &'static str {
    FRICTION_TOOLS
        .iter()
        .find(|known| **known == tool)
        .copied()
        .unwrap_or("other")
}

/// The closing word of a reply in a heredoc, whatever is around its command,
/// and whether the shell runs a part of it: the lines after that word or, when
/// it has no quotes, a `$` or a backtick. The heredoc of another command is
/// skipped.
fn reply_end(command: &str) -> Option<(&str, bool)> {
    static OPENED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<<-?[ \t]*(['"\\]?)([\w-]+)"#).expect("valid pattern"));
    let mut lines = command.split('\n');
    while let Some(line) = lines.next() {
        let Some(opened) = OPENED.captures(line) else {
            continue;
        };
        let (_, [quote, end]) = opened.extract();
        let runs = quote.is_empty() && lines.clone().any(|line| line.contains(['$', '`']));
        lines.find(|line| *line == end)?;
        if line.contains("fleet inbox") {
            return Some((end, runs || lines.any(|line| !line.trim().is_empty())));
        }
    }
    None
}

pub fn hook_refusal(input: &str, allow: Option<&[String]>) -> Option<HookRefusal> {
    let input: Value = serde_json::from_str(input).unwrap_or(Value::Null);
    let tool = match input.get("tool_name").and_then(Value::as_str) {
        Some(tool) => tool,
        None if allow.is_some() => "an unnamed tool",
        None => return None,
    };
    let command = input
        .get("tool_input")
        .and_then(|tool_input| tool_input.get("command"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let paths: Vec<&str> = match tool {
        "Write" | "Edit" => ["file_path", "path"]
            .iter()
            .filter_map(|key| input.get("tool_input")?.get(key))
            .map(Value::as_str)
            .collect::<Option<_>>()
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let reply = reply_end(command);
    let polls = match tool {
        "CronCreate" => {
            let text = input["tool_input"].to_string();
            let text = text
                .replace("\\n", " ")
                .replace("\\t", " ")
                .replace("\\r", " ");
            SCHEDULED_PR.is_match(&text)
        }
        "Monitor" => PR_POLL.is_match(command) || WATCH.is_match(command),
        "Bash" if reply.is_some() && TYPED_REPLY.is_match(command) => false,
        "Bash" => {
            WATCH.is_match(command)
                || WATCH_POLL.is_match(command)
                || SLEEP_THEN_POLL.is_match(command)
                || (LOOP.is_match(command) && PR_POLL.is_match(command) && SLEEP.is_match(command))
        }
        _ => false,
    };
    let (rule, reason) = if polls {
        (RULE_ANTI_POLL, "fleet: do not poll CI or the PR; end your turn: fleet wakes this session when checks finish, a review lands or the PR changes. Waits on anything else (a deploy, a service) are not refused".to_string())
    } else if let Some((end, true)) = reply {
        (
            RULE_REPLY,
            format!(
                "fleet: the shell would run a part of your reply. Put its closing word in quotes, `<<'{end}'`, let no line of the reply be `{end}`, and run this command alone"
            ),
        )
    } else {
        match allow {
            Some(allow) if !allowed(allow, tool, command, &paths) => (
                RULE_ALLOW,
                match paths.as_slice() {
                    [] => not_allowed(tool),
                    paths => outside_allow(tool, &paths.join(", ")),
                },
            ),
            _ => return None,
        }
    };
    let reply = json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        },
    })
    .to_string();
    Some(HookRefusal {
        reply,
        rule,
        tool: tool.to_string(),
    })
}

#[cfg(test)]
mod settings_fingerprint_tests {
    use super::*;

    #[test]
    fn fingerprints_merged_output_larger_than_an_input_file() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["first", "second"] {
            std::fs::write(
                dir.path().join(name),
                json!({ name: "x".repeat(600 * 1024) }).to_string(),
            )
            .unwrap();
        }
        let mut args = ["--settings", "first", "--settings", "second"]
            .map(str::to_string)
            .to_vec();
        let output = dir.path().join("settings.json");
        let fingerprint = with_settings_fingerprint(&mut args, "{}", dir.path(), &output)
            .unwrap()
            .unwrap();
        let settings = std::fs::read_to_string(&output).unwrap();
        assert!(settings.len() > SETTINGS_BYTES as usize);
        assert_eq!(fingerprint, sha256_hex(&settings));
        assert_eq!(args.len(), 2);
    }
}
