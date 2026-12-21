//! Each harness kind's one-shot argv and the parser of its JSON-lines output.
//!
//! Intentional difference from the TS: token counts are `u64`, so a
//! fractional count in the output counts as missing (the TS keeps it).

use crate::config::schema::{HarnessKind, HarnessProfile};
use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HarnessResult {
    Ok { text: String, usage: Option<Usage> },
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessExit {
    pub lines: Vec<String>,
    pub exit_code: Option<i32>,
    pub signal: Option<String>,
    pub stderr_tail: String,
}

type Event = Map<String, Value>;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

pub fn harness_args(profile: &HarnessProfile) -> Vec<String> {
    let extra = profile.args.clone().unwrap_or_default();
    let model = profile.model.as_deref().filter(|model| !model.is_empty());
    let mut args: Vec<String>;
    match profile.kind {
        HarnessKind::Claude => {
            args = strings(&[
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--no-session-persistence",
            ]);
            if let Some(model) = model {
                args.extend(["--model".to_string(), model.to_string()]);
            }
            args.extend(extra);
        }
        HarnessKind::Codex => {
            args = strings(&["exec", "--json", "--skip-git-repo-check", "--ephemeral"]);
            if let Some(model) = model {
                args.extend(["-m".to_string(), model.to_string()]);
            }
            args.extend(extra);
            args.push("-".to_string());
        }
        HarnessKind::Pi => {
            args = strings(&["-p", "--mode", "json", "--no-session"]);
            if let Some(model) = model {
                args.extend(["--model".to_string(), model.to_string()]);
            }
            args.extend(extra);
        }
    }
    args
}

pub(crate) fn split_args(args: &[String]) -> (&[String], &[String]) {
    match args.iter().position(|arg| arg == "--") {
        None => (args, &[]),
        Some(end) => (&args[..end], &args[end..]),
    }
}

fn without(args: &[String], flags: &[&str], matches: Option<fn(&str) -> bool>) -> Vec<String> {
    let (head, tail) = split_args(args);
    let mut kept: Vec<String> = Vec::new();
    let mut index = 0;
    while index < head.len() {
        let arg = &head[index];
        let flag = flags.iter().find(|name| {
            let prefix = if name.starts_with("--") {
                format!("{name}=")
            } else {
                (*name).to_string()
            };
            arg.starts_with(&prefix) || arg == *name
        });
        let apart = flag.is_some_and(|flag| arg == flag);
        let selected = flag.is_some_and(|flag| {
            let value = if apart {
                head.get(index + 1).map_or("", String::as_str)
            } else {
                let rest = &arg[flag.len()..];
                rest.strip_prefix('=').unwrap_or(rest)
            };
            matches.is_none_or(|matches| matches(value))
        });
        if !selected {
            kept.push(arg.clone());
        } else if apart {
            index += 1;
        }
        index += 1;
    }
    kept.extend(tail.iter().cloned());
    kept
}

pub(crate) fn before_end(args: Vec<String>, added: Vec<String>) -> Vec<String> {
    match args.iter().position(|arg| arg == "--") {
        None => args.into_iter().chain(added).collect(),
        Some(end) => {
            let mut result: Vec<String> = args[..end].to_vec();
            result.extend(added);
            result.extend(args[end..].iter().cloned());
            result
        }
    }
}

enum FleetAllow {
    Absent,
    Valid(Vec<String>),
    Invalid,
}

#[derive(Clone, Copy)]
enum BareOptionalRule {
    /// `--mode`, `--tui-mode`, `--use-theme`: consumes any token not starting with `-`.
    NonDash,
    /// `--list-models` and unknown bare `--flag`: consumes any token not starting with `-` or `@`.
    NonDashNonAt,
    /// `--print` / `-p`: consumes any token not starting with `@` that either does not start
    /// with `-` or starts with `---` (Pi 1.6.0 `dist/cli/args.js`).
    PrintValue,
}

impl BareOptionalRule {
    fn consumes(self, token: &str) -> bool {
        match self {
            Self::NonDash => !token.starts_with('-'),
            Self::NonDashNonAt => !token.starts_with('-') && !token.starts_with('@'),
            Self::PrintValue => {
                !token.starts_with('@') && (!token.starts_with('-') || token.starts_with("---"))
            }
        }
    }
}

#[derive(Default)]
struct PiParsedArgs<'a> {
    provider: Option<&'a str>,
    model: Option<&'a str>,
    thinking: Option<&'a str>,
    tools: Option<Vec<&'a str>>,
    exclude_tools: Option<Vec<&'a str>>,
    extensions: Vec<&'a str>,
    no_tools: bool,
    no_builtin_tools: bool,
    no_extensions: bool,
    no_mcp: bool,
    no_skills: bool,
    has_skill: bool,
    no_prompt_templates: bool,
    has_prompt_template: bool,
    no_context_files: bool,
    no_themes: bool,
    has_theme: bool,
    has_mcp_config: bool,
    fleet_allow: Option<Option<&'a str>>,
    fleet_allow_spans: Vec<(usize, usize)>,
    model_spans: Vec<(usize, usize)>,
    thinking_spans: Vec<(usize, usize)>,
    end_of_options: Option<usize>,
    bare_optional_flags: Vec<(usize, BareOptionalRule)>,
    trailing_value_flag: bool,
}

fn is_pi_tool_modifier(entry: &str) -> bool {
    entry.starts_with('+') || entry.starts_with('-')
}

fn pi_tool_list_valid(entries: &[&str]) -> bool {
    let modifiers = entries
        .iter()
        .filter(|entry| is_pi_tool_modifier(entry))
        .count();
    if modifiers == 0 {
        return true;
    }
    if modifiers < entries.len() {
        return false;
    }
    !entries.iter().any(|entry| entry.contains('*'))
}

/// Mirror Pi 1.6.0's `parseArgs` (`dist/cli/args.js`):
/// - Known value-taking flags consume the next arg unconditionally (even `--`).
/// - Built-in flags use two-argument form only (`--model val`, `--provider val`).
/// - Unknown `--flag` consumes the next arg only when it does not start with `-` or `@`.
/// - `--` stops option parsing only when encountered as an option, not as a flag's value.
fn parse_pi_args(args: &[String]) -> PiParsedArgs<'_> {
    let mut parsed = PiParsedArgs::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            parsed.end_of_options = Some(i);
            break;
        }
        match arg {
            "--provider" => {
                if i + 1 < args.len() {
                    parsed.provider = Some(args[i + 1].as_str());
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--model" => {
                if i + 1 < args.len() {
                    parsed.model = Some(args[i + 1].as_str());
                    parsed.model_spans.push((i, i + 2));
                    i += 2;
                } else {
                    parsed.model_spans.push((i, i + 1));
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--thinking" => {
                if i + 1 < args.len() {
                    parsed.thinking = Some(args[i + 1].as_str());
                    parsed.thinking_spans.push((i, i + 2));
                    i += 2;
                } else {
                    parsed.thinking_spans.push((i, i + 1));
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--tools" | "-t" => {
                if i + 1 < args.len() {
                    let entries: Vec<&str> = args[i + 1]
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    if pi_tool_list_valid(&entries) {
                        parsed.tools = Some(entries);
                    }
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--exclude-tools" | "-xt" => {
                if i + 1 < args.len() {
                    let entries: Vec<&str> = args[i + 1]
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    parsed.exclude_tools = Some(entries);
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--extension" | "-e" => {
                if i + 1 < args.len() {
                    parsed.extensions.push(args[i + 1].as_str());
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--skill" => {
                if i + 1 < args.len() {
                    parsed.has_skill = true;
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--prompt-template" => {
                if i + 1 < args.len() {
                    parsed.has_prompt_template = true;
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--theme" => {
                if i + 1 < args.len() {
                    parsed.has_theme = true;
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            // Other unconditional 2-arg Pi built-in flags: consume their value
            // so a `--`, `--model`, or `--fleet-allow` inside a value is never misread.
            "--api-key"
            | "--system-prompt"
            | "--append-system-prompt"
            | "--name"
            | "-n"
            | "--session"
            | "--session-id"
            | "--fork"
            | "--session-dir"
            | "--models"
            | "--export" => {
                if i + 1 < args.len() {
                    i += 2;
                } else {
                    parsed.trailing_value_flag = true;
                    i += 1;
                }
            }
            "--mode" | "--tui-mode" => {
                if args
                    .get(i + 1)
                    .is_some_and(|v| BareOptionalRule::NonDash.consumes(v))
                {
                    i += 2;
                } else {
                    parsed
                        .bare_optional_flags
                        .push((i, BareOptionalRule::NonDash));
                    i += 1;
                }
            }
            "--use-theme" => {
                parsed.has_theme = true;
                if args
                    .get(i + 1)
                    .is_some_and(|v| BareOptionalRule::NonDash.consumes(v))
                {
                    i += 2;
                } else {
                    parsed
                        .bare_optional_flags
                        .push((i, BareOptionalRule::NonDash));
                    i += 1;
                }
            }
            "--list-models" => {
                if args
                    .get(i + 1)
                    .is_some_and(|v| BareOptionalRule::NonDashNonAt.consumes(v))
                {
                    i += 2;
                } else {
                    parsed
                        .bare_optional_flags
                        .push((i, BareOptionalRule::NonDashNonAt));
                    i += 1;
                }
            }
            "--print" | "-p" => {
                if args
                    .get(i + 1)
                    .is_some_and(|v| BareOptionalRule::PrintValue.consumes(v))
                {
                    i += 2;
                } else {
                    parsed
                        .bare_optional_flags
                        .push((i, BareOptionalRule::PrintValue));
                    i += 1;
                }
            }
            "--no-tools" | "-nt" => {
                parsed.no_tools = true;
                i += 1;
            }
            "--no-builtin-tools" | "-nbt" => {
                parsed.no_builtin_tools = true;
                i += 1;
            }
            "--no-extensions" | "-ne" => {
                parsed.no_extensions = true;
                i += 1;
            }
            "--no-mcp" => {
                parsed.no_mcp = true;
                i += 1;
            }
            "--no-skills" | "-ns" => {
                parsed.no_skills = true;
                i += 1;
            }
            "--no-prompt-templates" | "-np" => {
                parsed.no_prompt_templates = true;
                i += 1;
            }
            "--no-context-files" | "-nc" => {
                parsed.no_context_files = true;
                i += 1;
            }
            "--no-themes" => {
                parsed.no_themes = true;
                i += 1;
            }
            "--help" | "-h" | "--version" | "-v" | "--continue" | "-c" | "--resume" | "-r"
            | "--no-session" | "--verbose" | "--approve" | "-a" | "--no-approve" | "-na"
            | "--offline" => {
                i += 1;
            }
            _ if arg.starts_with('@') => {
                i += 1;
            }
            _ if arg.starts_with("--") => {
                if let Some((name, val)) = arg[2..].split_once('=') {
                    if name == "fleet-allow" {
                        parsed.fleet_allow = Some(Some(val));
                        parsed.fleet_allow_spans.push((i, i + 1));
                    } else if name == "mcp-config" {
                        parsed.has_mcp_config = true;
                    } else if name == "thinking" {
                        parsed.thinking_spans.push((i, i + 1));
                    }
                    i += 1;
                } else {
                    let name = &arg[2..];
                    let next_val = args
                        .get(i + 1)
                        .filter(|v| BareOptionalRule::NonDashNonAt.consumes(v))
                        .map(String::as_str);
                    let end = if next_val.is_some() { i + 2 } else { i + 1 };
                    if name == "fleet-allow" {
                        parsed.fleet_allow = Some(next_val);
                        parsed.fleet_allow_spans.push((i, end));
                    } else {
                        if next_val.is_none() {
                            parsed
                                .bare_optional_flags
                                .push((i, BareOptionalRule::NonDashNonAt));
                        }
                        if name == "mcp-config" {
                            parsed.has_mcp_config = true;
                        }
                    }
                    i = end;
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    parsed
}

impl<'a> PiParsedArgs<'a> {
    fn fleet_allow(&self) -> FleetAllow {
        match self.fleet_allow {
            None => FleetAllow::Absent,
            Some(Some(raw)) => match serde_json::from_str::<Vec<String>>(raw) {
                Ok(entries) => FleetAllow::Valid(entries),
                Err(_) => FleetAllow::Invalid,
            },
            Some(None) => FleetAllow::Invalid,
        }
    }
}

fn strip_spans(args: &[String], spans: &[(usize, usize)]) -> Vec<String> {
    args.iter()
        .enumerate()
        .filter(|(idx, _)| !spans.iter().any(|&(s, e)| *idx >= s && *idx < e))
        .map(|(_, arg)| arg.clone())
        .collect()
}

fn before_pi_end(args: Vec<String>, added: Vec<String>) -> Vec<String> {
    let parsed = parse_pi_args(&args);
    if parsed.trailing_value_flag {
        return added.into_iter().chain(args).collect();
    }
    match parsed.end_of_options {
        None => args.into_iter().chain(added).collect(),
        Some(end) => {
            let mut result: Vec<String> = args[..end].to_vec();
            result.extend(added);
            result.extend(args[end..].iter().cloned());
            result
        }
    }
}

/// Return the start indices of stripped spans that separate a bare
/// optional-value flag (`--print`/`-p`, `--list-models`, `--mode`, unknown bare
/// `--flag`) from a token Pi would otherwise newly consume as that flag's value.
fn pi_boundary_starts(
    args: &[String],
    parsed: &PiParsedArgs<'_>,
    spans: &[(usize, usize)],
) -> Vec<usize> {
    let mut boundary_starts = Vec::new();
    for &(start, end) in spans {
        let Some(&(_, rule)) = start.checked_sub(1).and_then(|prev| {
            parsed
                .bare_optional_flags
                .iter()
                .find(|&&(pos, _)| pos == prev)
        }) else {
            continue;
        };
        let mut next = end;
        while let Some(&(_, span_end)) = spans.iter().find(|&&(s, _)| s == next) {
            next = span_end;
        }
        if args.get(next).is_some_and(|v| rule.consumes(v)) {
            boundary_starts.push(start);
        }
    }
    boundary_starts
}

/// Strip `spans` from `args`, replacing every span whose start is in
/// `boundary_starts` with `[flag, value]` so preceding bare optional-value
/// flags keep their separator without drifting the overridden flag value.
fn rewrite_pi_flag_spans(
    args: &[String],
    spans: &[(usize, usize)],
    boundary_starts: &[usize],
    flag: &str,
    value: &str,
) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut idx = 0;
    while idx < args.len() {
        if let Some(&(start, end)) = spans.iter().find(|&&(s, _)| s == idx) {
            if boundary_starts.contains(&start) {
                out.push(flag.to_string());
                out.push(value.to_string());
            }
            idx = end;
        } else {
            out.push(args[idx].clone());
            idx += 1;
        }
    }
    out
}

fn rewrite_pi_fleet_allow(
    args: &[String],
    parsed: &PiParsedArgs<'_>,
    merged_json: String,
    defaults: Vec<String>,
) -> Vec<String> {
    let spans = &parsed.fleet_allow_spans;
    let boundary_starts = pi_boundary_starts(args, parsed, spans);
    if boundary_starts.is_empty() {
        let mut out = vec!["--fleet-allow".to_string(), merged_json];
        out.extend(defaults);
        out.extend(strip_spans(args, spans));
        return out;
    }
    // When multiple bare optional-value flags are separated from positionals by
    // `--fleet-allow` spans, each boundary-bearing span receives the identical
    // normalized JSON (Pi resolves `--fleet-allow` last-wins with zero drift).
    let mut out = defaults;
    out.extend(rewrite_pi_flag_spans(
        args,
        spans,
        &boundary_starts,
        "--fleet-allow",
        &merged_json,
    ));
    out
}

/// The model `profile` actually runs with: `profile.model` is emitted before
/// `profile.args`, so a later model flag accepted by that harness wins.
pub fn effective_model(profile: &HarnessProfile) -> Option<&str> {
    let mut found = profile.model.as_deref().filter(|model| !model.is_empty());
    let args = profile.args.as_deref().unwrap_or_default();
    match profile.kind {
        HarnessKind::Pi => {
            if let Some(model) = parse_pi_args(args).model {
                found = (!model.is_empty()).then_some(model);
            }
        }
        HarnessKind::Codex | HarnessKind::Claude => {
            let (flags, _) = split_args(args);
            let mut index = 0;
            while index < flags.len() {
                let arg = &flags[index];
                let short_ok = profile.kind == HarnessKind::Codex;
                if arg == "--model" || (short_ok && arg == "-m") {
                    if let Some(value) = flags.get(index + 1).filter(|value| !value.is_empty()) {
                        found = Some(value.as_str());
                    }
                    index += 2;
                    continue;
                }
                if let Some(value) = arg
                    .strip_prefix("--model=")
                    .filter(|value| !value.is_empty())
                {
                    found = Some(value);
                }
                index += 1;
            }
        }
    }
    found
}

fn needs_llama_cpp_extension(profile: &HarnessProfile, parsed: &PiParsedArgs<'_>) -> bool {
    parsed
        .provider
        .is_some_and(|provider| provider.eq_ignore_ascii_case("llama.cpp"))
        || effective_model(profile)
            .is_some_and(|model| model.to_ascii_lowercase().starts_with("llama.cpp/"))
}

/// The provider the arguments of `profile` name with `--provider`, when the
/// model it runs with does not name it itself.
pub fn pi_named_provider(profile: &HarnessProfile) -> Option<&str> {
    let parsed = parse_pi_args(profile.args.as_deref()?);
    let provider = parsed.provider?;
    let named = effective_model(profile).is_some_and(|model| model.contains('/'));
    (!named).then_some(provider)
}

pub(crate) fn pi_thinking(profile: &HarnessProfile) -> Option<&str> {
    parse_pi_args(profile.args.as_deref()?).thinking
}

/// Whether `profile` runs Pi on its built-in `llama.cpp` provider.
pub fn pi_needs_llama_cpp(profile: &HarnessProfile) -> bool {
    let parsed = parse_pi_args(profile.args.as_deref().unwrap_or_default());
    needs_llama_cpp_extension(profile, &parsed)
}

fn pi_needs_ext_tools(parsed: &PiParsedArgs<'_>, allow: &[String]) -> (bool, bool) {
    let from_args = match parsed.fleet_allow() {
        FleetAllow::Valid(entries) => entries,
        FleetAllow::Absent | FleetAllow::Invalid => Vec::new(),
    };
    let all_allow = || allow.iter().chain(from_args.iter());
    let tools = parsed.tools.as_deref().unwrap_or_default();
    let needs_mcp = parsed.has_mcp_config
        || all_allow().any(|entry| entry.starts_with("mcp__"))
        || parsed.extensions.contains(&"builtin:mcp")
        || tools.iter().any(|tool| {
            let name = tool.trim_start_matches('+');
            !tool.starts_with('-') && name.starts_with("mcp__")
        });
    let needs_codemode = all_allow().any(|entry| entry == "codemode")
        || tools
            .iter()
            .any(|tool| !tool.starts_with('-') && tool.trim_start_matches('+') == "codemode");
    let needs_ext_tools = needs_mcp || needs_codemode || !parsed.extensions.is_empty();
    (needs_mcp, needs_ext_tools)
}

fn pi_hygiene_flags(profile: &HarnessProfile, allow: &[String]) -> Vec<String> {
    let args = profile.args.as_deref().unwrap_or_default();
    let parsed = parse_pi_args(args);
    let (needs_mcp, needs_ext_tools) = pi_needs_ext_tools(&parsed, allow);
    // Pi 1.6.0's `--no-extensions` disables built-in extensions too (including
    // the `llama.cpp` provider, MCP, and `codemode`), while explicit `-e` paths
    // still load. Skip `--no-extensions` whenever a built-in extension is used.
    let needs_builtin_ext = needs_ext_tools || needs_llama_cpp_extension(profile, &parsed);
    let mut added = Vec::new();
    if !needs_builtin_ext && !parsed.no_extensions {
        added.push("--no-extensions".into());
    }
    if !needs_mcp && !parsed.no_mcp {
        added.push("--no-mcp".into());
    }
    if !parsed.no_skills && !parsed.has_skill {
        added.push("--no-skills".into());
    }
    if !parsed.no_prompt_templates && !parsed.has_prompt_template {
        added.push("--no-prompt-templates".into());
    }
    if !parsed.no_context_files {
        added.push("--no-context-files".into());
    }
    if !parsed.no_themes && !parsed.has_theme {
        added.push("--no-themes".into());
    }
    added
}

/// Default token threshold before an exchange or thread rotates.
pub const DEFAULT_LIMIT_TOKENS: u64 = 150_000;
/// Lower default threshold for Pi profiles targeting a local model provider so
/// 64k-128k local models stay inside their fast zone (< 48k tokens).
pub const LOCAL_LIMIT_TOKENS: u64 = 40_000;

const LOCAL_PI_PROVIDERS: [&str; 8] = [
    "ollama",
    "lmstudio",
    "llamacpp",
    "llama-cpp",
    "llama.cpp",
    "mlx",
    "vllm",
    "local",
];

fn is_local_pi_profile(profile: &HarnessProfile) -> bool {
    let parsed = parse_pi_args(profile.args.as_deref().unwrap_or_default());
    if parsed.provider.is_some_and(|provider| {
        let lower = provider.to_ascii_lowercase();
        LOCAL_PI_PROVIDERS.contains(&lower.as_str())
    }) {
        return true;
    }
    effective_model(profile).is_some_and(|model| {
        let lower = model.to_ascii_lowercase();
        LOCAL_PI_PROVIDERS
            .iter()
            .any(|prefix| lower.starts_with(prefix) && lower[prefix.len()..].starts_with('/'))
    })
}

/// Token limit at which an exchange or thread running `profile` should rotate.
pub fn effective_context_limit(profile: &HarnessProfile) -> u64 {
    if let Some(limit) = profile.context_limit {
        return limit;
    }
    if profile.kind == HarnessKind::Pi && is_local_pi_profile(profile) {
        return LOCAL_LIMIT_TOKENS;
    }
    DEFAULT_LIMIT_TOKENS
}

fn pi_tool_matches(pattern: &str, tool: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == tool;
    }
    let mut rest = tool;
    for (idx, part) in parts.iter().enumerate() {
        if idx == 0 {
            if !rest.starts_with(part) {
                return false;
            }
            rest = &rest[part.len()..];
        } else if idx == parts.len() - 1 {
            return rest.ends_with(part);
        } else if let Some(pos) = rest.find(part) {
            rest = &rest[pos + part.len()..];
        } else {
            return false;
        }
    }
    true
}

/// Format an over-limit token comparison (`tokens > limit`).
/// Uses compact `k` units when `limit` is a clean multiple of 1,000, and exact
/// counts otherwise so custom limits like `4_999` never truncate to `4k`.
pub fn format_token_limit_exceeded(tokens: u64, limit: u64) -> String {
    if limit.is_multiple_of(1000) {
        format!("{}k > {}k", tokens.div_ceil(1000), limit / 1000)
    } else {
        format!("{tokens} > {limit}")
    }
}

const CLAUDE_VALUE_FLAGS: [&str; 21] = [
    "--settings",
    "--system-prompt",
    "--append-system-prompt",
    "--model",
    "--effort",
    "--fallback-model",
    "--mcp-config",
    "--output-format",
    "--input-format",
    "--max-turns",
    "--add-dir",
    "--setting-sources",
    "--session-id",
    "--resume",
    "-r",
    "--name",
    "-n",
    "--agent",
    "--betas",
    "--max-budget-usd",
    "--json-schema",
];

fn normalize_lexical_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if absolute {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    }
}

fn glob_segment_matches(pattern: &str, text: &str) -> bool {
    let mut tokens: Vec<(bool, char)> = Vec::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(escaped) = chars.next() {
                tokens.push((true, escaped));
            } else {
                tokens.push((true, '\\'));
            }
        } else {
            tokens.push((false, c));
        }
    }
    let text_chars: Vec<char> = text.chars().collect();
    let mut dp = vec![false; text_chars.len() + 1];
    dp[0] = true;
    for &(literal, pat_ch) in &tokens {
        let mut next = vec![false; text_chars.len() + 1];
        if !literal && pat_ch == '*' {
            let mut matched = false;
            for i in 0..=text_chars.len() {
                matched |= dp[i];
                next[i] = matched;
            }
        } else {
            for i in 0..text_chars.len() {
                if dp[i] && ((!literal && pat_ch == '?') || text_chars[i] == pat_ch) {
                    next[i + 1] = true;
                }
            }
        }
        dp = next;
    }
    dp[text_chars.len()]
}

fn glob_path_matches(pattern: &str, path: &str) -> bool {
    let pat_norm = normalize_lexical_path(pattern);
    let path_norm = normalize_lexical_path(path);
    if pat_norm.starts_with('/') != path_norm.starts_with('/') {
        return false;
    }
    let pat_segs: Vec<&str> = pat_norm
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let path_segs: Vec<&str> = path_norm
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let mut dp = vec![vec![false; path_segs.len() + 1]; pat_segs.len() + 1];
    dp[0][0] = true;
    for pi in 0..pat_segs.len() {
        let pat_seg = pat_segs[pi];
        if pat_seg == "**" {
            for si in 0..=path_segs.len() {
                if dp[pi][si] {
                    dp[pi + 1][si] = true;
                    if si < path_segs.len() {
                        dp[pi][si + 1] = true;
                    }
                }
            }
        } else {
            for si in 0..path_segs.len() {
                if dp[pi][si] && glob_segment_matches(pat_seg, path_segs[si]) {
                    dp[pi + 1][si + 1] = true;
                }
            }
        }
    }
    dp[pat_segs.len()][path_segs.len()]
}

fn escape_glob_literal(text: &str) -> String {
    text.chars()
        .flat_map(|ch| {
            let needs_escape = matches!(ch, '\\' | '*' | '?');
            needs_escape.then_some('\\').into_iter().chain([ch])
        })
        .collect()
}

fn claude_pattern_candidates(pattern: &str, cwd: &str, slash_base: &str) -> Vec<String> {
    let pattern = if pattern.ends_with('/') {
        format!("{pattern}**")
    } else {
        pattern.to_string()
    };
    let mut candidates = Vec::new();
    if let Some(abs) = pattern.strip_prefix("//") {
        // Claude `//path` names an absolute filesystem path.
        candidates.push(format!("/{abs}"));
    } else if pattern == "~" || pattern.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            let rest = pattern.strip_prefix('~').unwrap_or("");
            candidates.push(format!("{}{rest}", escape_glob_literal(&home)));
        }
    } else if let Some(rel) = pattern.strip_prefix('/') {
        // Claude `/path` is relative to the working/settings directory; only `//path`
        // names an absolute filesystem path.
        candidates.push(format!("{}/{rel}", escape_glob_literal(slash_base)));
    } else {
        // Relative to the working directory (`./...`, `../...`, `.fleet-resume.md`, `*.md`, `**/.fleet-resume.md`).
        candidates.push(format!("{}/{pattern}", escape_glob_literal(cwd)));
        if pattern.starts_with("**/") {
            candidates.push(format!("/{pattern}"));
        }
    }
    candidates
}

fn claude_disallows_write(entry: &str, note_path: Option<&str>) -> bool {
    claude_disallows_write_anchored(entry, note_path, None)
}

fn claude_disallows_write_anchored(
    entry: &str,
    note_path: Option<&str>,
    slash_anchor: Option<&std::path::Path>,
) -> bool {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Some((tool, rest)) = trimmed.split_once('(') else {
        return trimmed.eq_ignore_ascii_case("write") || trimmed.eq_ignore_ascii_case("edit");
    };
    let tool = tool.trim();
    if !(tool.eq_ignore_ascii_case("write") || tool.eq_ignore_ascii_case("edit")) {
        return false;
    }
    let Some(pattern) = rest.strip_suffix(')').map(str::trim) else {
        return false;
    };
    if matches!(pattern, "*" | "**" | "//*" | "//**") {
        return true;
    }
    if slash_anchor.is_none() && matches!(pattern, "/*" | "/**") {
        return true;
    }
    let Some(note) = note_path else {
        return false;
    };
    let raw_parent = std::path::Path::new(note)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut note_targets = vec![note.to_string()];
    let mut cwds = vec![raw_parent.clone()];
    if let Some(parent) = std::path::Path::new(note).parent()
        && let Ok(canon_parent) = std::fs::canonicalize(parent)
    {
        let canon_cwd = canon_parent.to_string_lossy().into_owned();
        if canon_cwd != raw_parent {
            cwds.push(canon_cwd);
        }
        if let Some(file_name) = std::path::Path::new(note).file_name() {
            let canon_note = canon_parent.join(file_name).to_string_lossy().into_owned();
            if canon_note != note {
                note_targets.push(canon_note);
            }
        }
    }
    let slash_bases: Vec<String> = match slash_anchor {
        Some(anchor) => {
            let raw = anchor.to_string_lossy().into_owned();
            let mut bases = vec![raw.clone()];
            if let Ok(canon) = std::fs::canonicalize(anchor) {
                let canon_str = canon.to_string_lossy().into_owned();
                if canon_str != raw {
                    bases.push(canon_str);
                }
            }
            bases
        }
        None => cwds.clone(),
    };
    cwds.iter().any(|cwd| {
        slash_bases.iter().any(|slash_base| {
            claude_pattern_candidates(pattern, cwd, slash_base)
                .iter()
                .any(|candidate| {
                    note_targets
                        .iter()
                        .any(|target| glob_path_matches(candidate, target))
                })
        })
    })
}

/// Bounded regular-file read for inspecting Claude `--settings` files without
/// blocking on FIFOs/devices or consuming unbounded memory.
fn read_claude_settings_file(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    const MAX_SETTINGS_BYTES: u64 = 1 << 20;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_SETTINGS_BYTES {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_SETTINGS_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn inspect_claude_settings_value(
    value: &str,
    note_path: Option<&str>,
    disallowed_write: &mut bool,
    settings_default_mode: &mut Option<String>,
) {
    let cwd = note_path.and_then(|note| std::path::Path::new(note).parent());
    let (text, anchor): (String, Option<std::path::PathBuf>) =
        if value.trim_start().starts_with('{') {
            (value.to_string(), None)
        } else {
            let raw_path = std::path::Path::new(value);
            let resolved = if raw_path.is_absolute() {
                raw_path.to_path_buf()
            } else if let Some(cwd) = cwd {
                cwd.join(raw_path)
            } else {
                return;
            };
            let Some(text) = read_claude_settings_file(&resolved) else {
                return;
            };
            let anchor = resolved
                .parent()
                .map(std::path::Path::to_path_buf)
                .or_else(|| cwd.map(std::path::Path::to_path_buf));
            (text, anchor)
        };
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let Some(permissions) = obj.get("permissions").and_then(Value::as_object) else {
        return;
    };
    if let Some(mode) = permissions.get("defaultMode").and_then(Value::as_str) {
        *settings_default_mode = Some(mode.to_string());
    }
    if let Some(deny) = permissions.get("deny").and_then(Value::as_array)
        && deny
            .iter()
            .filter_map(Value::as_str)
            .any(|rule| claude_disallows_write_anchored(rule, note_path, anchor.as_deref()))
    {
        *disallowed_write = true;
    }
}

fn claude_can_prepare(args: &[String], note_path: Option<&str>) -> bool {
    let (flags, _) = split_args(args);
    let mut tools_allow_write = true;
    let mut disallowed_write = false;
    let mut permission_mode: Option<&str> = None;
    let mut settings_default_mode: Option<String> = None;
    let mut index = 0;
    while index < flags.len() {
        let arg = flags[index].as_str();
        if let Some(value) = arg.strip_prefix("--settings=") {
            inspect_claude_settings_value(
                value,
                note_path,
                &mut disallowed_write,
                &mut settings_default_mode,
            );
            index += 1;
            continue;
        }
        if arg == "--settings" {
            if let Some(value) = flags.get(index + 1) {
                inspect_claude_settings_value(
                    value,
                    note_path,
                    &mut disallowed_write,
                    &mut settings_default_mode,
                );
            }
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--tools=") {
            tools_allow_write = value
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .any(|item| {
                    item.eq_ignore_ascii_case("default") || item.eq_ignore_ascii_case("write")
                });
            index += 1;
            continue;
        }
        if arg == "--tools" {
            let mut end = index + 1;
            while end < flags.len() && !flags[end].starts_with('-') {
                end += 1;
            }
            tools_allow_write = flags[index + 1..end].iter().any(|token| {
                token
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .any(|item| {
                        item.eq_ignore_ascii_case("default") || item.eq_ignore_ascii_case("write")
                    })
            });
            index = end;
            continue;
        }
        if let Some(value) = arg
            .strip_prefix("--disallowedTools=")
            .or_else(|| arg.strip_prefix("--disallowed-tools="))
        {
            if value
                .split(',')
                .any(|entry| claude_disallows_write(entry, note_path))
            {
                disallowed_write = true;
            }
            index += 1;
            continue;
        }
        if arg == "--disallowedTools" || arg == "--disallowed-tools" {
            let mut end = index + 1;
            while end < flags.len() && !flags[end].starts_with('-') {
                end += 1;
            }
            if flags[index + 1..end].iter().any(|token| {
                token
                    .split(',')
                    .any(|entry| claude_disallows_write(entry, note_path))
            }) {
                disallowed_write = true;
            }
            index = end;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--permission-mode=") {
            permission_mode = Some(value);
            index += 1;
            continue;
        }
        if arg == "--permission-mode" {
            permission_mode = flags.get(index + 1).map(String::as_str);
            index += 2;
            continue;
        }
        if CLAUDE_VALUE_FLAGS.contains(&arg) {
            index += 2;
            continue;
        }
        index += 1;
    }
    let effective_mode = permission_mode.or(settings_default_mode.as_deref());
    tools_allow_write && !disallowed_write && effective_mode != Some("plan")
}

fn can_prepare_rotation_inner(profile: &HarnessProfile, note_path: Option<&str>) -> bool {
    let args = profile.args.as_deref().unwrap_or_default();
    match profile.kind {
        HarnessKind::Claude => claude_can_prepare(args, note_path),
        HarnessKind::Pi => {
            // Pi's built-in `edit` requires an existing file (`fsAccess` + `readFile`)
            // and cannot create `.fleet-resume.md` on a first rotation; require `write`.
            let parsed = parse_pi_args(args);
            let mut can_write = !(parsed.no_tools || parsed.no_builtin_tools);
            if let Some(entries) = &parsed.tools {
                if entries.is_empty() {
                    can_write = false;
                } else if entries.iter().all(|entry| is_pi_tool_modifier(entry)) {
                    for entry in entries {
                        let name = &entry[1..];
                        if entry.starts_with('+') && name == "write" {
                            can_write = true;
                        } else if entry.starts_with('-') && name == "write" {
                            can_write = false;
                        }
                    }
                } else {
                    can_write = entries.iter().any(|entry| pi_tool_matches(entry, "write"));
                }
            }
            // Pi 1.6.0 keeps only the last `--exclude-tools` / `-xt` flag.
            if let Some(excluded) = &parsed.exclude_tools
                && excluded.iter().any(|pat| pi_tool_matches(pat, "write"))
            {
                can_write = false;
            }
            if !can_write {
                return false;
            }
            if let Some(path) = note_path {
                return match parsed.fleet_allow() {
                    FleetAllow::Absent => true,
                    FleetAllow::Invalid => false,
                    FleetAllow::Valid(allow) => super::allow::can_write_path(&allow, path),
                };
            }
            true
        }
        HarnessKind::Codex => {
            let (flags, _) = split_args(args);
            let mut sandbox: Option<&str> = None;
            let mut index = 0;
            while index < flags.len() {
                let arg = &flags[index];
                if arg == "--sandbox" || arg == "-s" {
                    sandbox = flags.get(index + 1).map(String::as_str);
                    index += 2;
                    continue;
                }
                if let Some(value) = arg
                    .strip_prefix("--sandbox=")
                    .or_else(|| arg.strip_prefix("-s="))
                {
                    sandbox = Some(value);
                }
                index += 1;
            }
            sandbox != Some("read-only")
        }
    }
}

/// Whether a session running `profile` has write tools enabled to produce
/// `.fleet-resume.md` during rotation preparation instead of waiting for a 120 s timeout.
pub fn can_prepare_rotation(profile: &HarnessProfile) -> bool {
    can_prepare_rotation_inner(profile, None)
}

/// Whether a session running `profile` can actually write `.fleet-resume.md` at
/// `note_path`, checking both tool availability and harness guard reachability
/// (e.g. Pi's `--fleet-allow` anti-symlink / exact-file guard).
pub fn can_prepare_rotation_at(profile: &HarnessProfile, note_path: &str) -> bool {
    can_prepare_rotation_inner(profile, Some(note_path))
}

/// Lightweight hygiene defaults for Pi Chief/Decider one-shots: disables host
/// skills, prompt templates, context files, themes, and (when unused) MCP and
/// extensions while keeping any leading `--fleet-allow` first. Non-Pi profiles
/// are returned unchanged.
pub fn pi_oneshot_hygiene(mut profile: HarnessProfile, allow: &[String]) -> HarnessProfile {
    if profile.kind != HarnessKind::Pi {
        return profile;
    }
    let defaults = pi_hygiene_flags(&profile, allow);
    if defaults.is_empty() {
        return profile;
    }
    let args = profile.args.take().unwrap_or_default();
    let combined = if args.first().map(String::as_str) == Some("--fleet-allow")
        && args
            .get(1)
            .is_some_and(|val| !val.starts_with('-') && !val.starts_with('@'))
    {
        args[..2]
            .iter()
            .cloned()
            .chain(defaults)
            .chain(args[2..].iter().cloned())
            .collect()
    } else {
        defaults.into_iter().chain(args).collect()
    };
    profile.args = Some(combined);
    profile
}

/// Defaults for the Chief's pane (Claude and Pi); its one-shots use
/// [`pi_oneshot_hygiene`] or the original profile. Explicit invocation
/// settings/tools win over these defaults.
pub fn chief_pane_profile(mut profile: HarnessProfile, note: &str) -> HarnessProfile {
    match profile.kind {
        HarnessKind::Claude => {
            let args = profile.args.take().unwrap_or_default();
            let (flags, _) = split_args(&args);
            let mut defaults = vec![
                "--settings".into(),
                r#"{"skillListingBudgetFraction":0.002}"#.into(),
            ];
            if !flags
                .iter()
                .any(|arg| arg == "--tools" || arg.starts_with("--tools="))
            {
                defaults.push(
                    "--tools=Bash,Read,Write,Edit,Glob,Grep,Skill,ToolSearch,AskUserQuestion"
                        .into(),
                );
            }
            // Reuse the allow-list's clean literal-path grammar. An unusual data
            // directory must not turn a single-file grant into a permission pattern.
            let permission = if super::allow::valid_entry(&format!("Edit(/{note}/**)")) {
                vec![format!("--allowedTools=Edit(/{note})")]
            } else {
                Vec::new()
            };
            defaults.extend(before_end(args, permission));
            profile.args = Some(defaults);
            profile
        }
        HarnessKind::Pi => {
            let mut defaults = pi_hygiene_flags(&profile, &[]);
            let args = profile.args.take().unwrap_or_default();
            let parsed = parse_pi_args(&args);
            let (_, needs_ext_tools) = pi_needs_ext_tools(&parsed, &[]);
            // Only inject a closed built-in `--tools` allowlist when the pane
            // does not depend on MCP, `codemode`, or `-e` extension tools: Pi
            // 1.6.0 filters `codemode` and direct `mcp__*` tools out when
            // `--tools` lists only built-in tool names.
            if !needs_ext_tools
                && parsed.tools.is_none()
                && !parsed.no_tools
                && !parsed.no_builtin_tools
            {
                defaults.push("--tools".into());
                defaults.push("bash,read,edit,write".into());
            }
            match parsed.fleet_allow() {
                FleetAllow::Valid(mut allow) => {
                    if super::allow::valid_entry(&format!("Edit(/{note}/**)")) {
                        let grant = format!("Edit(/{note})");
                        if !allow.contains(&grant) {
                            allow.push(grant);
                        }
                    }
                    let merged = serde_json::Value::from(allow).to_string();
                    profile.args = Some(rewrite_pi_fleet_allow(&args, &parsed, merged, defaults));
                }
                FleetAllow::Absent | FleetAllow::Invalid => {
                    defaults.extend(args);
                    profile.args = Some(defaults);
                }
            }
            profile
        }
        HarnessKind::Codex => profile,
    }
}

fn reasoning(value: &str) -> bool {
    value.starts_with("model_reasoning_effort=")
}

/// `profile` with its model flags replaced by `model`.
pub fn with_model(profile: HarnessProfile, model: &str) -> HarnessProfile {
    let current = profile.args.as_deref().unwrap_or_default();
    let args = match profile.kind {
        HarnessKind::Pi => {
            let parsed = parse_pi_args(current);
            let boundary_starts = pi_boundary_starts(current, &parsed, &parsed.model_spans);
            rewrite_pi_flag_spans(
                current,
                &parsed.model_spans,
                &boundary_starts,
                "--model",
                model,
            )
        }
        HarnessKind::Codex => without(current, &["--model", "-m"], None),
        HarnessKind::Claude => without(current, &["--model"], None),
    };
    HarnessProfile {
        kind: profile.kind,
        model: Some(model.to_string()),
        args: Some(args),
        context_limit: profile.context_limit,
    }
}

/// A Pi profile with fleet's guard extension loaded (`-e <guard>`) first in
/// its args, where no option of the profile can take it as its value; any
/// other kind unchanged.
pub fn with_pi_guard(mut profile: HarnessProfile, guard: &str) -> HarnessProfile {
    if profile.kind == HarnessKind::Pi {
        let args = profile.args.take().unwrap_or_default();
        profile.args = Some(
            ["-e".to_string(), guard.to_string()]
                .into_iter()
                .chain(args)
                .collect(),
        );
    }
    profile
}

/// `profile` with an agent's `allow` list in its harness's form: Claude's
/// `--allowedTools` before any `--`, or, first so no option takes it as its
/// value, the single normalized `--fleet-allow` flag fleet-guard reads on Pi.
pub fn with_allow(mut profile: HarnessProfile, allow: &[String]) -> HarnessProfile {
    if allow.is_empty() {
        return profile;
    }
    let args = profile.args.take().unwrap_or_default();
    profile.args = Some(match profile.kind {
        HarnessKind::Claude => before_end(
            args,
            ["--allowedTools".to_string()]
                .into_iter()
                .chain(allow.iter().cloned())
                .collect(),
        ),
        HarnessKind::Pi => {
            let parsed = parse_pi_args(&args);
            let merged = serde_json::Value::from(allow.to_vec()).to_string();
            rewrite_pi_fleet_allow(&args, &parsed, merged, Vec::new())
        }
        HarnessKind::Codex => args,
    });
    profile
}

/// `profile` with its reasoning effort flags replaced by `effort`, in each
/// harness kind's own flag.
pub fn with_effort(profile: HarnessProfile, effort: &str) -> HarnessProfile {
    let current = profile.args.clone().unwrap_or_default();
    let args = match profile.kind {
        HarnessKind::Claude => before_end(
            without(&current, &["--effort"], None),
            vec!["--effort".into(), effort.to_string()],
        ),
        HarnessKind::Pi => {
            let parsed = parse_pi_args(&current);
            let boundary_starts = pi_boundary_starts(&current, &parsed, &parsed.thinking_spans);
            if boundary_starts.is_empty() {
                before_pi_end(
                    strip_spans(&current, &parsed.thinking_spans),
                    vec!["--thinking".into(), effort.to_string()],
                )
            } else {
                rewrite_pi_flag_spans(
                    &current,
                    &parsed.thinking_spans,
                    &boundary_starts,
                    "--thinking",
                    effort,
                )
            }
        }
        HarnessKind::Codex => before_end(
            without(&current, &["-c", "--config"], Some(reasoning)),
            vec!["-c".into(), format!("model_reasoning_effort=\"{effort}\"")],
        ),
    };
    HarnessProfile {
        kind: profile.kind,
        model: profile.model,
        args: Some(args),
        context_limit: profile.context_limit,
    }
}

/// The value of the last `flag` in `args` before any `--`, apart
/// (`--flag value`) or joined (`--flag=value`).
fn flag_value<'a>(args: &'a [String], flag: &str, matches: fn(&str) -> bool) -> Option<&'a str> {
    let flags = args.split(|arg| arg == "--").next().unwrap_or_default();
    let joined = format!("{flag}=");
    let mut found = None;
    for (index, arg) in flags.iter().enumerate() {
        let value = if arg == flag {
            flags.get(index + 1).map(String::as_str)
        } else {
            arg.strip_prefix(&joined)
        };
        if let Some(value) = value.filter(|value| matches(value)) {
            found = Some(value);
        }
    }
    found
}

/// The reasoning effort `profile`'s arguments carry, in its kind's flag.
fn effort_of(profile: &HarnessProfile) -> Option<String> {
    let args = profile.args.as_deref().unwrap_or_default();
    match profile.kind {
        HarnessKind::Claude => flag_value(args, "--effort", |_| true).map(str::to_string),
        HarnessKind::Pi => flag_value(args, "--thinking", |_| true).map(str::to_string),
        HarnessKind::Codex => ["-c", "--config"]
            .into_iter()
            .filter_map(|flag| flag_value(args, flag, reasoning))
            .next_back()
            .and_then(|value| value.strip_prefix("model_reasoning_effort="))
            .map(|value| value.trim_matches('"').to_string()),
    }
}

/// `profile` with its kind's fixed read-oriented arguments and the effort its
/// own arguments carry. This shapes CLI tools; it is not an observer-safety
/// decision because a provider may retain authority outside those tools.
pub fn read_only(profile: &HarnessProfile) -> HarnessProfile {
    read_profile(profile, true)
}

/// A plan adversary for `profile`: Claude and Pi run [`read_only`]; Codex,
/// whose read-only sandbox never gated MCP tools or owner configuration, runs
/// with approvals and sandbox bypassed, by the owner's choice. Only the effort
/// of `profile`'s own arguments is kept.
pub fn plan_adversary(profile: &HarnessProfile) -> HarnessProfile {
    match profile.kind {
        HarnessKind::Codex => with_own_effort(
            profile,
            strings(&["--dangerously-bypass-approvals-and-sandbox"]),
        ),
        HarnessKind::Claude | HarnessKind::Pi => read_only(profile),
    }
}

fn read_profile(profile: &HarnessProfile, checkout: bool) -> HarnessProfile {
    let args = match profile.kind {
        HarnessKind::Claude => strings(&[
            "--tools",
            if checkout { "Read,Glob,Grep" } else { "" },
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--setting-sources",
            "",
        ]),
        HarnessKind::Codex => strings(&["--sandbox", "read-only"]),
        HarnessKind::Pi => {
            let mut args = if checkout {
                strings(&["--tools", "read,grep,find,ls"])
            } else {
                strings(&["--no-tools"])
            };
            args.extend(strings(&[
                "--no-extensions",
                "--no-mcp",
                "--no-skills",
                "--no-approve",
            ]));
            args
        }
    };
    with_own_effort(profile, args)
}

/// `profile` with only its model, effort, tool and permission arguments, each value
/// joined to its flag so no kept flag reads the next argument: a fix discussion loads
/// no MCP server, plugin, agent, settings file or prompt its profile names.
pub fn only_permissions(profile: &HarnessProfile) -> HarnessProfile {
    let Some(args) = &profile.args else {
        return profile.clone();
    };
    let (head, _) = split_args(args);
    let mut kept = Vec::new();
    let mut taken: Option<(&str, Taken)> = None;
    for arg in head {
        if let Some((flag, values)) = taken
            && (arg == "-" || !arg.starts_with('-'))
        {
            kept.extend(operand(flag, arg));
            if matches!(values, Taken::One) {
                taken = None;
            }
            continue;
        }
        taken = None;
        let (name, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(name, value)| (name, Some(value)));
        let Some(&(flag, values)) = KEPT_FLAGS.iter().find(|(kept, _)| *kept == name) else {
            continue;
        };
        match (values, value) {
            (Taken::None, None) => kept.push(arg.clone()),
            (Taken::None, Some(_)) => {}
            (_, Some(value)) => kept.extend(operand(flag, value)),
            (_, None) => taken = Some((flag, values)),
        }
    }
    HarnessProfile {
        args: Some(kept),
        ..profile.clone()
    }
}

/// `flag=value`, or nothing for a value Claude would not take as this flag's.
fn operand(flag: &str, value: &str) -> Option<String> {
    let valid = match flag {
        "--effort" => crate::config::schema::is_effort(value),
        // An empty list is Claude's "no tool at all", not a missing value.
        "--tools" => true,
        _ => !value.is_empty(),
    };
    valid.then(|| format!("{flag}={value}"))
}

#[derive(Clone, Copy)]
enum Taken {
    None,
    One,
    Many,
}

/// The Claude flags a fix discussion keeps from its profile, with the values each takes.
static KEPT_FLAGS: [(&str, Taken); 10] = [
    ("--model", Taken::One),
    ("--effort", Taken::One),
    ("--permission-mode", Taken::One),
    ("--tools", Taken::Many),
    ("--allowedTools", Taken::Many),
    ("--allowed-tools", Taken::Many),
    ("--disallowedTools", Taken::Many),
    ("--disallowed-tools", Taken::Many),
    ("--dangerously-skip-permissions", Taken::None),
    ("--allow-dangerously-skip-permissions", Taken::None),
];

/// `profile`'s kind and model with `args` alone, plus the effort its own
/// arguments carry.
fn with_own_effort(profile: &HarnessProfile, args: Vec<String>) -> HarnessProfile {
    let bare = HarnessProfile {
        kind: profile.kind,
        model: profile.model.clone(),
        args: Some(args),
        context_limit: None,
    };
    match effort_of(profile) {
        Some(effort) => with_effort(bare, &effort),
        None => bare,
    }
}

/// A native PR review is built from a fixed tool set at spawn. A diff in
/// stdin needs no filesystem tools. Keep ordinary panes and relays independent.
pub fn review_observer(profile: &HarnessProfile, checkout: bool) -> Result<HarnessProfile, String> {
    if profile.kind == HarnessKind::Codex {
        return Err("Codex native review observer unavailable: the shell sandbox does not gate MCP tools and Fleet cannot verify a tool-only observer profile; configure a Claude or Pi reviewer".into());
    }
    let source = profile.args.as_deref().unwrap_or_default();
    let source = source.split(|arg| arg == "--").next().unwrap_or_default();
    if let Some(last) = source.last()
        && (last == "--model"
            || profile.kind == HarnessKind::Claude && last == "--effort"
            || profile.kind == HarnessKind::Pi
                && matches!(last.as_str(), "--thinking" | "--provider"))
    {
        return Err(format!(
            "native review observer requires a value after {last}"
        ));
    }
    let model = flag_value(source, "--model", |_| true).or(profile.model.as_deref());
    if model.is_some_and(|value| {
        value.is_empty()
            || value.starts_with(['-', '@'])
            || value.contains(char::is_whitespace)
            || value.contains(char::is_control)
    }) {
        return Err("native review observer requires a model name, not an option or file".into());
    }
    if effort_of(profile).is_some_and(|value| !crate::config::schema::is_effort(&value)) {
        return Err("native review observer requires a valid effort value".into());
    }
    let mut observer = read_profile(profile, checkout && profile.kind == HarnessKind::Claude);
    observer.model = model.map(str::to_string);
    let args = observer.args.get_or_insert_default();
    match profile.kind {
        HarnessKind::Claude => args.extend(strings(&["--restricted", "--safe-mode"])),
        HarnessKind::Pi => {
            if let Some(provider) = flag_value(source, "--provider", |_| true) {
                if provider.is_empty()
                    || provider.starts_with('-')
                    || !provider
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                {
                    return Err("native review observer requires a literal Pi provider name".into());
                }
                args.extend(["--provider".to_owned(), provider.to_owned()]);
            }
            args.extend(strings(&["--no-context-files", "--no-prompt-templates"]));
        }
        HarnessKind::Codex => unreachable!("Codex observer refused above"),
    }
    Ok(observer)
}

/// A finite JSON number that is a non-negative integer (`5` or `5.0`).
pub(crate) fn whole_count(value: &Value) -> Option<u64> {
    if let Some(count) = value.as_u64() {
        return Some(count);
    }
    let number = value.as_f64()?;
    (number.is_finite() && number >= 0.0 && number.fract() == 0.0 && number < 1.8e19)
        .then_some(number as u64)
}

fn count(value: Option<&Value>) -> Option<u64> {
    value.and_then(whole_count)
}

fn record(value: Option<&Value>) -> Option<&Event> {
    value.and_then(Value::as_object)
}

fn usage(input: Option<u64>, cached: Option<u64>, output: Option<u64>) -> Option<Usage> {
    Some(Usage {
        input_tokens: input?,
        cached_input_tokens: cached?,
        output_tokens: output?,
    })
}

fn sum(values: &[Option<u64>]) -> Option<u64> {
    values
        .iter()
        .try_fold(0u64, |total, value| Some(total + (*value)?))
}

fn events(lines: &[String]) -> Vec<Event> {
    lines
        .iter()
        .filter_map(|line| match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(event)) => Some(event),
            _ => None,
        })
        .collect()
}

fn success(text: String, usage: Option<Usage>) -> HarnessResult {
    HarnessResult::Ok { text, usage }
}

fn find_last(all: &[Event], matches: impl Fn(&Event) -> bool) -> Option<&Event> {
    all.iter().rev().find(|event| matches(event))
}

fn of_type(event: &Event, kind: &str) -> bool {
    event.get("type").and_then(Value::as_str) == Some(kind)
}

fn parse_claude(all: &[Event]) -> Option<HarnessResult> {
    let result = find_last(all, |event| of_type(event, "result"))?;
    let text = result
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if result.get("is_error") == Some(&Value::Bool(true)) {
        let error = if text.is_empty() {
            "claude reported an error"
        } else {
            text
        };
        return Some(HarnessResult::Failed {
            error: error.to_string(),
        });
    }
    let raw = record(result.get("usage"));
    let field = |name: &str| count(raw.and_then(|raw| raw.get(name)));
    let cached = field("cache_read_input_tokens");
    Some(success(
        text.to_string(),
        usage(
            sum(&[
                field("input_tokens"),
                field("cache_creation_input_tokens"),
                cached,
            ]),
            cached,
            field("output_tokens"),
        ),
    ))
}

fn parse_codex(all: &[Event]) -> Option<HarnessResult> {
    if let Some(failed) = find_last(all, |event| of_type(event, "turn.failed")) {
        let message = record(failed.get("error"))
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str);
        return Some(HarnessResult::Failed {
            error: message.unwrap_or("codex turn failed").to_string(),
        });
    }
    let Some(completed) = find_last(all, |event| of_type(event, "turn.completed")) else {
        let error = find_last(all, |event| of_type(event, "error"))
            .and_then(|event| event.get("message"))
            .and_then(Value::as_str);
        return error.map(|error| HarnessResult::Failed {
            error: error.to_string(),
        });
    };
    let message = find_last(all, |event| {
        of_type(event, "item.completed")
            && record(event.get("item"))
                .and_then(|item| item.get("type"))
                .and_then(Value::as_str)
                == Some("agent_message")
    });
    let text = message
        .and_then(|message| record(message.get("item")))
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let raw = record(completed.get("usage"));
    let field = |name: &str| count(raw.and_then(|raw| raw.get(name)));
    Some(success(
        text.to_string(),
        usage(
            field("input_tokens"),
            field("cached_input_tokens"),
            field("output_tokens"),
        ),
    ))
}

fn parse_pi(all: &[Event]) -> Option<HarnessResult> {
    let replies: Vec<&Map<String, Value>> = all
        .iter()
        .filter(|event| of_type(event, "message_end"))
        .filter_map(|event| record(event.get("message")))
        .filter(|entry| entry.get("role").and_then(Value::as_str) == Some("assistant"))
        .collect();
    let message = *replies.last()?;
    let stop = message.get("stopReason");
    if stop.and_then(Value::as_str) != Some("stop") {
        let error = match message.get("errorMessage").and_then(Value::as_str) {
            Some(error) => error.to_string(),
            None => format!("pi stopped: {}", js_text(stop)),
        };
        return Some(HarnessResult::Failed { error });
    }
    let text: String = message
        .get("content")
        .and_then(Value::as_array)
        .map(|content| {
            content
                .iter()
                .filter_map(Value::as_object)
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    Some(success(text, pi_usage(&replies)))
}

/// The tokens of every assistant reply of a Pi run: each tool round is one.
fn pi_usage(replies: &[&Map<String, Value>]) -> Option<Usage> {
    let mut total = Usage {
        input_tokens: 0,
        cached_input_tokens: 0,
        output_tokens: 0,
    };
    for reply in replies {
        let raw = record(reply.get("usage"));
        let field = |name: &str| count(raw.and_then(|raw| raw.get(name)));
        let cached = field("cacheRead");
        let one = usage(
            sum(&[field("input"), cached, field("cacheWrite")]),
            cached,
            field("output"),
        )?;
        total.input_tokens += one.input_tokens;
        total.cached_input_tokens += one.cached_input_tokens;
        total.output_tokens += one.output_tokens;
    }
    Some(total)
}

/// `${value}` of a JSON value in a template string.
fn js_text(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

pub fn parse_harness_output(kind: HarnessKind, exit: &HarnessExit) -> HarnessResult {
    let all = events(&exit.lines);
    let parsed = match kind {
        HarnessKind::Claude => parse_claude(&all),
        HarnessKind::Codex => parse_codex(&all),
        HarnessKind::Pi => parse_pi(&all),
    };
    if exit.exit_code == Some(0)
        && let Some(parsed) = parsed
    {
        return parsed;
    }
    if exit.exit_code == Some(0) {
        return HarnessResult::Failed {
            error: "no result in harness output".to_string(),
        };
    }
    let parsed_error = match &parsed {
        Some(HarnessResult::Failed { error }) => error.as_str(),
        _ => "",
    };
    let stderr = crate::config::schema::js_trim(&exit.stderr_tail);
    let kind = kind.as_str();
    let status = match exit.exit_code {
        None => format!(
            "{kind} killed by {}",
            exit.signal.as_deref().unwrap_or("a signal")
        ),
        Some(code) => format!("{kind} exited with code {code}"),
    };
    let error = if !parsed_error.is_empty() {
        parsed_error.to_string()
    } else if stderr.is_empty() {
        status
    } else {
        format!("{status}: {stderr}")
    };
    HarnessResult::Failed { error }
}
