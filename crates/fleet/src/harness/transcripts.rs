//! The context size of a harness session, read from the tail of its newest
//! transcript.
//!
//! Intentional differences from the TS: the functions are synchronous (plain
//! `std::fs`, bounded to 16 MiB per transcript); the daemon calls them
//! through `tokio::task::spawn_local`/`spawn_blocking` when it must not
//! block. Token counts are `u64`. Claude and Pi folder names replace each
//! UTF-16 code unit like the JS regex does.

pub(crate) mod discussion;
use super::kinds::whole_count;
use super::reply::{INBOX, words};
use crate::config::schema::ConfiguredHomes;
use crate::time::iso_string;
use jiff::Timestamp;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

const CHUNK_BYTES: usize = 1024 * 1024;
const MAX_SCAN_BYTES: usize = 16 * CHUNK_BYTES;
const MTIME_SLACK_MS: f64 = 1000.0;
const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TranscriptKind {
    Claude,
    Codex,
    Pi,
}

impl TranscriptKind {
    pub fn parse(kind: &str) -> Option<Self> {
        Some(match kind {
            "claude" => Self::Claude,
            "codex" => Self::Codex,
            "pi" => Self::Pi,
            _ => return None,
        })
    }

    /// The environment variable that moves this harness's home.
    pub fn home_env(self) -> &'static str {
        match self {
            Self::Claude => "CLAUDE_CONFIG_DIR",
            Self::Codex => "CODEX_HOME",
            Self::Pi => "PI_CODING_AGENT_DIR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Homes {
    pub claude: String,
    pub codex: String,
    pub pi: String,
}

impl Homes {
    pub(crate) fn of(&self, kind: TranscriptKind) -> &str {
        match kind {
            TranscriptKind::Claude => &self.claude,
            TranscriptKind::Codex => &self.codex,
            TranscriptKind::Pi => &self.pi,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContextSize {
    pub tokens: u64,
    pub transcript: String,
    pub at: String,
    /// Claude Code's auto-compactions in the transcript's last 16 MiB; zero
    /// for the other kinds, which leave no marker.
    pub compactions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failed {
    pub at: String,
    pub message: String,
    /// When a usage limit stopped the turn, the time it resets.
    pub until: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Turn {
    pub tool: Option<String>,
    pub running: bool,
    pub failed: Option<Failed>,
    pub at: String,
    /// When the newest tool call was written, if its entry says.
    pub tool_at: Option<String>,
}

fn join(parts: &[&str]) -> String {
    let mut path = PathBuf::new();
    for part in parts {
        path.push(part);
    }
    path.to_string_lossy().into_owned()
}

/// `homedir()`.
pub fn homedir() -> String {
    std::env::home_dir()
        .map(|home| home.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Each harness home: the configured one, else its default under `home`
/// (the user's home when `None`).
pub fn resolve_homes(configured: &ConfiguredHomes, home: Option<&str>) -> Homes {
    let home = home.map_or_else(homedir, str::to_string);
    Homes {
        claude: configured
            .claude
            .clone()
            .unwrap_or_else(|| join(&[&home, ".claude"])),
        codex: configured
            .codex
            .clone()
            .unwrap_or_else(|| join(&[&home, ".codex"])),
        pi: configured
            .pi
            .clone()
            .unwrap_or_else(|| join(&[&home, ".pi", "agent"])),
    }
}

mod resume;
mod turn_line;
mod usage;
pub(crate) use usage::study_files;
pub use usage::{Budget, FILE_BYTES, REQUEST_BYTES, UsageEntry, UsageRead, read_usage};

type Json = Map<String, Value>;

fn count(value: Option<&Value>) -> Option<u64> {
    value.and_then(whole_count)
}

fn sum(usage: &Json, keys: &[&str], optional: bool) -> Option<u64> {
    let mut total = 0u64;
    for key in keys {
        if optional && !usage.contains_key(*key) {
            continue;
        }
        total += count(usage.get(*key))?;
    }
    Some(total)
}

fn positive(value: Option<u64>) -> Option<u64> {
    value.filter(|value| *value > 0)
}

fn parse(line: &str) -> Option<Json> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

fn object(value: Option<&Value>) -> Option<&Json> {
    value.and_then(Value::as_object)
}

fn str_of<'a>(entry: &'a Json, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Value::as_str)
}

/// The lines of a file from its end, read in chunks, at most 16 MiB.
struct LinesFromEnd {
    file: File,
    position: usize,
    scanned: usize,
    rest: Vec<u8>,
    chunk: Vec<u8>,
    start: usize,
    cursor: usize,
    done: bool,
    /// A read failed: the lines stop short of the file's start.
    failed: bool,
}

impl LinesFromEnd {
    fn open(path: &str) -> io::Result<Self> {
        let file = File::open(path)?;
        let size = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
        Ok(Self {
            file,
            position: size,
            scanned: 0,
            rest: Vec::new(),
            chunk: Vec::new(),
            start: 0,
            cursor: 0,
            done: false,
            failed: false,
        })
    }

    fn next_line(&mut self) -> Option<Cow<'_, str>> {
        loop {
            while self.cursor > self.start {
                let slice = &self.chunk[self.start..self.cursor];
                let (next_cursor, line_start) = match slice.iter().rposition(|&byte| byte == b'\n')
                {
                    Some(pos) => (self.start + pos, self.start + pos + 1),
                    None => (self.start, self.start),
                };
                let line_end = self.cursor;
                self.cursor = next_cursor;
                if line_start < line_end {
                    return Some(String::from_utf8_lossy(&self.chunk[line_start..line_end]));
                }
            }
            if self.done || self.position == 0 || self.scanned >= MAX_SCAN_BYTES {
                return None;
            }
            let length = CHUNK_BYTES
                .min(self.position)
                .min(MAX_SCAN_BYTES - self.scanned);
            self.position -= length;
            self.scanned += length;
            let mut chunk = vec![0u8; length];
            if self
                .file
                .read_exact_at(&mut chunk, self.position as u64)
                .is_err()
            {
                self.done = true;
                self.failed = true;
                return None;
            }
            chunk.extend_from_slice(&self.rest);
            let first = if self.position == 0 {
                None
            } else {
                chunk.iter().position(|byte| *byte == b'\n')
            };
            if first.is_none() && self.position > 0 {
                self.rest = chunk;
                continue;
            }
            self.start = first.map_or(0, |first| first + 1);
            self.cursor = chunk.len();
            self.rest = match first {
                None => Vec::new(),
                Some(first) => chunk[..first].to_vec(),
            };
            self.chunk = chunk;
        }
    }
}

/// Reads the first line (up to `max_bytes`), stopping as soon as `\n` or EOF
/// is reached. Returns `(line_without_newline, found_newline, bytes_read)`.
pub(super) fn read_first_line(path: &str, max_bytes: usize) -> io::Result<(Vec<u8>, bool, usize)> {
    let mut file = File::open(path)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut total = 0usize;
    while total < max_bytes {
        let want = buf.len().min(max_bytes - total);
        let read = match file.read(&mut buf[..want]) {
            Ok(0) => return Ok((out, false, total)),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        total += read;
        if let Some(pos) = buf[..read].iter().position(|&byte| byte == b'\n') {
            out.extend_from_slice(&buf[..pos]);
            return Ok((out, true, total));
        }
        out.extend_from_slice(&buf[..read]);
    }
    Ok((out, false, total))
}

fn head(path: &str) -> io::Result<String> {
    let file = File::open(path)?;
    let cap = usize::try_from(file.metadata()?.len())
        .unwrap_or(CHUNK_BYTES)
        .min(CHUNK_BYTES);
    let mut buffer = Vec::with_capacity(cap);
    file.take(CHUNK_BYTES as u64).read_to_end(&mut buffer)?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

fn first_line(path: &str) -> io::Result<Option<Json>> {
    let (line, _, _) = read_first_line(path, CHUNK_BYTES)?;
    Ok(parse(&String::from_utf8_lossy(&line)))
}

fn prompted(path: &str, kind: TranscriptKind, marker: &str) -> io::Result<bool> {
    let text = head(path)?;
    if !text.contains(marker) {
        return Ok(false);
    }
    Ok(text.split('\n').any(|line| {
        line.contains(marker)
            && parse(line).is_some_and(|entry| prompt(kind, &entry).contains(marker))
    }))
}

struct Candidate {
    identity: (u64, u64, i64, i64),
    path: String,
    mtime_ms: f64,
    len: u64,
}

fn entries(dir: &str) -> Vec<String> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// `stat().mtimeMs`.
fn mtime_ms(metadata: &fs::Metadata) -> f64 {
    let elapsed = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    match elapsed {
        Some(elapsed) => {
            elapsed.as_secs() as f64 * 1000.0 + f64::from(elapsed.subsec_nanos()) / 1e6
        }
        None => 0.0,
    }
}

fn candidates_in(dirs: &[String], matches: impl Fn(&str) -> bool, since_ms: f64) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for dir in dirs {
        if !seen.insert(dir.as_str()) {
            continue;
        }
        for name in entries(dir) {
            if !matches(&name) {
                continue;
            }
            let path = join(&[dir, &name]);
            if let Ok(info) = fs::metadata(&path) {
                let mtime = mtime_ms(&info);
                if info.is_file() && mtime >= since_ms - MTIME_SLACK_MS {
                    found.push(Candidate {
                        identity: (info.dev(), info.ino(), info.ctime(), info.ctime_nsec()),
                        path,
                        mtime_ms: mtime,
                        len: info.len(),
                    });
                }
            }
        }
    }
    found.sort_by(|a, b| b.mtime_ms.total_cmp(&a.mtime_ms));
    found
}

/// The local date `YYYY-MM-DD` of `ms`.
fn local_date(ms: f64) -> String {
    let timestamp = Timestamp::from_millisecond(ms.floor() as i64).unwrap_or(Timestamp::UNIX_EPOCH);
    timestamp
        .to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d")
        .to_string()
}

/// Turn lookup is best effort. Usage and studies also track unreadable
/// directories so they can distinguish incomplete coverage from no activity.
fn codex_day_dirs(
    home: &str,
    since_ms: f64,
    through_ms: Option<i64>,
    mut list: impl FnMut(&str) -> Vec<String>,
) -> Vec<String> {
    let floor = local_date(since_ms - DAY_MS);
    let ceiling = through_ms.map(|end| local_date(end as f64 + DAY_MS));
    let later = |date: &str| ceiling.as_deref().is_some_and(|last| date > last);
    let root = join(&[home, "sessions"]);
    let mut dirs = Vec::new();
    let digits = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    for year in list(&root) {
        if !digits(&year, 4) || format!("{year}-12-31") < floor || later(&year) {
            continue;
        }
        for month in list(&join(&[&root, &year])) {
            if !digits(&month, 2)
                || format!("{year}-{month}-31") < floor
                || later(&format!("{year}-{month}"))
            {
                continue;
            }
            for day in list(&join(&[&root, &year, &month])) {
                let date = format!("{year}-{month}-{day}");
                if digits(&day, 2) && date >= floor && !later(&date) {
                    dirs.push(join(&[&root, &year, &month, &day]));
                }
            }
        }
    }
    dirs
}

fn is_jsonl(name: &str) -> bool {
    name.ends_with(".jsonl")
}

fn texts(content: Option<&Value>, kind: &str) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(Value::as_object)
            .filter(|part| str_of(part, "type") == Some(kind))
            .map(|part| str_of(part, "text").unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// `form.replace(/[^A-Za-z0-9]/g, "-")`, one dash per UTF-16 code unit.
fn claude_folder(form: &str) -> String {
    let mut name = String::new();
    for character in form.chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character);
        } else {
            name.push_str(&"-".repeat(character.len_utf16()));
        }
    }
    name
}

fn pi_folder(form: &str) -> String {
    let trimmed = form
        .strip_prefix(['/', '\\'])
        .unwrap_or(form)
        .replace(['/', '\\', ':'], "-");
    format!("--{trimmed}--")
}

/// The system entry Claude Code writes each time it compacts a conversation.
const COMPACT_BOUNDARY: &str = "\"subtype\":\"compact_boundary\"";

fn marker(kind: TranscriptKind) -> &'static str {
    match kind {
        TranscriptKind::Claude | TranscriptKind::Pi => "\"usage\"",
        TranscriptKind::Codex => "\"token_count\"",
    }
}

fn candidates(kind: TranscriptKind, forms: &[String], since_ms: f64, home: &str) -> Vec<Candidate> {
    match kind {
        TranscriptKind::Claude => candidates_in(
            &forms
                .iter()
                .map(|form| join(&[home, "projects", &claude_folder(form)]))
                .collect::<Vec<_>>(),
            is_jsonl,
            since_ms,
        ),
        TranscriptKind::Codex => candidates_in(
            &codex_day_dirs(home, since_ms, None, entries),
            |name| name.starts_with("rollout-") && is_jsonl(name),
            since_ms,
        ),
        TranscriptKind::Pi => candidates_in(
            &forms
                .iter()
                .map(|form| join(&[home, "sessions", &pi_folder(form)]))
                .collect::<Vec<_>>(),
            is_jsonl,
            since_ms,
        ),
    }
}

fn owns(kind: TranscriptKind, path: &str, forms: &HashSet<String>) -> io::Result<bool> {
    Ok(match kind {
        TranscriptKind::Claude => true,
        TranscriptKind::Codex => first_line(path)?.is_some_and(|meta| {
            str_of(&meta, "type") == Some("session_meta")
                && object(meta.get("payload"))
                    .and_then(|payload| str_of(payload, "cwd"))
                    .is_some_and(|cwd| forms.contains(cwd))
        }),
        TranscriptKind::Pi => first_line(path)?.is_some_and(|header| {
            str_of(&header, "type") == Some("session")
                && str_of(&header, "cwd").is_some_and(|cwd| forms.contains(cwd))
        }),
    })
}

fn prompt(kind: TranscriptKind, entry: &Json) -> String {
    match kind {
        TranscriptKind::Claude => match object(entry.get("message")) {
            Some(message) if str_of(entry, "type") == Some("user") => {
                texts(message.get("content"), "text")
            }
            _ => String::new(),
        },
        TranscriptKind::Codex => match object(entry.get("payload")) {
            Some(payload)
                if str_of(entry, "type") == Some("response_item")
                    && str_of(payload, "type") == Some("message")
                    && str_of(payload, "role") == Some("user") =>
            {
                texts(payload.get("content"), "input_text")
            }
            _ => String::new(),
        },
        TranscriptKind::Pi => match object(entry.get("message")) {
            Some(message)
                if str_of(entry, "type") == Some("message")
                    && str_of(message, "role") == Some("user") =>
            {
                texts(message.get("content"), "text")
            }
            _ => String::new(),
        },
    }
}

fn size(kind: TranscriptKind, entry: &Json, forms: &HashSet<String>) -> Option<u64> {
    match kind {
        TranscriptKind::Claude => {
            if str_of(entry, "type") != Some("assistant")
                || entry.get("isSidechain") == Some(&Value::Bool(true))
            {
                return None;
            }
            if !str_of(entry, "cwd").is_some_and(|cwd| forms.contains(cwd)) {
                return None;
            }
            let usage = object(object(entry.get("message"))?.get("usage"))?;
            count(usage.get("input_tokens"))?;
            positive(sum(
                usage,
                &[
                    "input_tokens",
                    "cache_creation_input_tokens",
                    "cache_read_input_tokens",
                    "output_tokens",
                ],
                true,
            ))
        }
        TranscriptKind::Codex => {
            let payload = object(entry.get("payload"))?;
            if str_of(entry, "type") != Some("event_msg") {
                return None;
            }
            if str_of(payload, "type") != Some("token_count") {
                return None;
            }
            let info = object(payload.get("info"))?;
            let last = object(info.get("last_token_usage"))?;
            positive(count(last.get("total_tokens")))
        }
        TranscriptKind::Pi => {
            let message = object(entry.get("message"))?;
            if str_of(entry, "type") != Some("message") {
                return None;
            }
            if str_of(message, "role") != Some("assistant") {
                return None;
            }
            let usage = object(message.get("usage"))?;
            if matches!(str_of(message, "stopReason"), Some("aborted" | "error")) {
                return None;
            }
            positive(count(usage.get("totalTokens"))).or_else(|| {
                positive(sum(
                    usage,
                    &["input", "output", "cacheRead", "cacheWrite"],
                    false,
                ))
            })
        }
    }
}

pub(crate) fn cwd_forms(cwd: &str) -> Vec<String> {
    match fs::canonicalize(cwd) {
        Ok(real) => {
            let real = real.to_string_lossy().into_owned();
            if real == cwd {
                vec![cwd.to_string()]
            } else {
                vec![cwd.to_string(), real]
            }
        }
        Err(_) => vec![cwd.to_string()],
    }
}

fn read_candidate(
    kind: TranscriptKind,
    candidate: &Candidate,
    known: &HashSet<String>,
    marker_text: Option<&str>,
) -> io::Result<(Option<ContextSize>, bool)> {
    if !owns(kind, &candidate.path, known)? {
        return Ok((None, true));
    }
    if let Some(text) = marker_text
        && !prompted(&candidate.path, kind, text)?
    {
        return Ok((None, true));
    }
    let mut lines = LinesFromEnd::open(&candidate.path)?;
    let mut found = None;
    let mut compactions = 0;
    while let Some(line) = lines.next_line() {
        if kind == TranscriptKind::Claude && line.contains(COMPACT_BOUNDARY) {
            compactions += 1;
        }
        if found.is_none() && line.contains(marker(kind)) {
            found = parse(&line).and_then(|entry| size(kind, &entry, known));
        }
        if found.is_some() && kind != TranscriptKind::Claude {
            break;
        }
    }
    if lines.failed && found.is_none() {
        return Err(io::Error::other("transcript read stopped short"));
    }
    Ok((
        found.map(|tokens| ContextSize {
            tokens,
            transcript: candidate.path.clone(),
            at: iso_string(candidate.mtime_ms as i64),
            compactions,
        }),
        !lines.failed,
    ))
}

#[derive(Hash, PartialEq, Eq)]
struct TailKey {
    kind: TranscriptKind,
    forms: Vec<String>,
    path: String,
    identity: (u64, u64, i64, i64),
    marker: Option<String>,
    mtime: u64,
    len: u64,
}

type Tails<T> = std::sync::Mutex<HashMap<TailKey, Option<T>>>;

// Never hold the cache lock while touching disk. Old versions age out
// together so many short-lived jobs cannot grow the cache indefinitely.
fn memo<T: Clone>(
    cache: &Tails<T>,
    kind: TranscriptKind,
    forms: &[String],
    file: &Candidate,
    marker: Option<&str>,
    read: impl FnOnce() -> io::Result<(Option<T>, bool)>,
) -> io::Result<Option<T>> {
    let key = TailKey {
        kind,
        forms: forms.to_vec(),
        path: file.path.clone(),
        identity: file.identity,
        marker: marker.map(str::to_owned),
        mtime: file.mtime_ms.to_bits(),
        len: file.len,
    };
    let lock = || cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = lock().get(&key).cloned() {
        return Ok(hit);
    }
    let (result, complete) = read()?;
    if !complete {
        return Ok(result);
    }
    let mut entries = lock();
    if entries.len() >= 256 {
        entries.clear();
    }
    entries.insert(key, result.clone());
    Ok(result)
}

/// The latest context size in the newest transcript of `kind` for `cwd`
/// written since `since_ms` (and, with `marker_text`, opened by a user
/// message naming it); `None` for an unknown `kind`.
pub fn read_context_size(
    kind: &str,
    cwd: &str,
    since_ms: f64,
    homes: &Homes,
    marker_text: Option<&str>,
) -> Option<ContextSize> {
    let kind = TranscriptKind::parse(kind)?;
    let forms = cwd_forms(cwd);
    let known: HashSet<String> = forms.iter().cloned().collect();
    for candidate in candidates(kind, &forms, since_ms, homes.of(kind)) {
        static SIZES: LazyLock<Tails<ContextSize>> = LazyLock::new(Default::default);
        if let Ok(Some(found)) = memo(&SIZES, kind, &forms, &candidate, marker_text, || {
            read_candidate(kind, &candidate, &known, marker_text)
        }) {
            return Some(found);
        }
    }
    None
}

const TOOL_SUMMARY_KEYS: [&str; 6] = [
    "command",
    "description",
    "file_path",
    "pattern",
    "prompt",
    "url",
];
const TOOL_SUMMARY_CHARS: usize = 120;
const FAILED_CHARS: usize = 200;
const TURN_SCAN_LINES: usize = 1000;

struct Call {
    text: String,
    id: Option<String>,
}

enum Seen {
    Tool(Call, Option<Failed>),
    Result(Vec<String>),
    User,
    Assistant(Option<Failed>),
}

/// The first line only, since any session reads it: what a command writes
/// stands below. A reply to the owner can stand on that line too: its command
/// is named alone, and so is the tool when another name can run that command.
fn tool_text(name: &str, input: Option<&Value>) -> String {
    static OTHER_NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\binbox\b").expect("valid pattern"));
    let summary = object(input).and_then(|input| {
        TOOL_SUMMARY_KEYS.iter().find_map(|key| {
            let text = str_of(input, key).filter(|text| !text.is_empty())?;
            Some((*key, text, words(text)))
        })
    });
    match summary {
        Some((_, _, words)) if words.contains(INBOX) => format!("{name}: {INBOX}"),
        Some(("command", text, words))
            if OTHER_NAME.is_match(&words) || text.contains(['$', '`']) =>
        {
            name.to_string()
        }
        Some((_, text, _)) => {
            let line = text.trim_start().lines().next().unwrap_or_default();
            let short: String = line.chars().take(TOOL_SUMMARY_CHARS).collect();
            format!("{name}: {short}")
        }
        None => name.to_string(),
    }
}

fn newest_call(content: Option<&Value>, call: &str, input: &str) -> Option<Call> {
    let Some(Value::Array(blocks)) = content else {
        return None;
    };
    blocks
        .iter()
        .rev()
        .filter_map(Value::as_object)
        .find(|block| str_of(block, "type") == Some(call))
        .map(|block| Call {
            text: tool_text(str_of(block, "name").unwrap_or(call), block.get(input)),
            id: str_of(block, "id").map(str::to_string),
        })
}

fn result_ids(content: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(blocks)) = content else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter_map(Value::as_object)
        .filter(|block| str_of(block, "type") == Some("tool_result"))
        .filter_map(|block| str_of(block, "tool_use_id").map(str::to_string))
        .collect()
}

fn has_block(content: Option<&Value>, kind: &str) -> bool {
    matches!(content, Some(Value::Array(blocks)) if blocks
        .iter()
        .filter_map(Value::as_object)
        .any(|block| str_of(block, "type") == Some(kind)))
}

fn seen(kind: TranscriptKind, entry: &Json) -> Option<Seen> {
    match kind {
        TranscriptKind::Claude => {
            if entry.get("isSidechain") == Some(&Value::Bool(true)) {
                return None;
            }
            let content = object(entry.get("message"))?.get("content");
            match str_of(entry, "type")? {
                "assistant" => Some(match newest_call(content, "tool_use", "input") {
                    Some(call) => Seen::Tool(call, None),
                    None => Seen::Assistant(claude_limit(entry, content)),
                }),
                "user" if has_block(content, "tool_result") => {
                    Some(Seen::Result(result_ids(content)))
                }
                "user" => Some(Seen::User),
                _ => None,
            }
        }
        TranscriptKind::Pi => {
            match str_of(entry, "type") {
                Some("message") => {}
                Some("branch_summary") => return Some(Seen::User),
                _ => return None,
            }
            let message = object(entry.get("message"))?;
            match str_of(message, "role")? {
                "assistant" => {
                    let failed = failure(entry, message);
                    Some(
                        match newest_call(message.get("content"), "toolCall", "arguments") {
                            Some(call) => Seen::Tool(call, failed),
                            None => Seen::Assistant(failed),
                        },
                    )
                }
                "toolResult" => Some(Seen::Result(
                    str_of(message, "toolCallId")
                        .map(str::to_string)
                        .into_iter()
                        .collect(),
                )),
                "user" => Some(Seen::User),
                _ => None,
            }
        }
        TranscriptKind::Codex => None,
    }
}

fn failure(entry: &Json, message: &Json) -> Option<Failed> {
    if str_of(message, "stopReason") != Some("error") {
        return None;
    }
    let at = str_of(entry, "timestamp")?;
    let text = str_of(message, "errorMessage").unwrap_or_default();
    Some(failed(at, text, is_limit(text)))
}

/// Claude Code writes a usage-limit stop as a `rate_limit` API error entry
/// naming the limit; its other API errors are retried by Claude Code
/// itself, so they stay unread.
fn claude_limit(entry: &Json, content: Option<&Value>) -> Option<Failed> {
    if entry.get("isApiErrorMessage") != Some(&Value::Bool(true))
        || str_of(entry, "error") != Some("rate_limit")
    {
        return None;
    }
    let text = match content {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(Value::as_object)
            .find_map(|block| str_of(block, "text"))
            .unwrap_or_default(),
        _ => "",
    };
    if !is_limit(text) {
        return None;
    }
    Some(failed(str_of(entry, "timestamp")?, text, true))
}

fn failed(at: &str, text: &str, limit: bool) -> Failed {
    Failed {
        at: at.to_string(),
        message: text.chars().take(FAILED_CHARS).collect(),
        until: limit
            .then(|| at.parse::<Timestamp>().ok())
            .flatten()
            .map(|at| iso_string(limit_reset(text, at).as_millisecond())),
    }
}

/// Words a provider's usage limit carries. A transient 429 (`Rate limit
/// reached for requests`, `overloaded`, a per-minute quota) carries none:
/// Pi retries it, then fleet wakes it as a failed turn.
const LIMIT_WORDS: [&str; 6] = [
    "usage limit",
    "hit your limit",
    "spend limit",
    "exhausted your capacity",
    "exceeded your current quota",
    "insufficient balance",
];
/// When a limit names no reset time, the next try.
const LIMIT_RETRY_MS: i64 = 60 * 60_000;

fn is_limit(text: &str) -> bool {
    let text = text.to_lowercase();
    LIMIT_WORDS.iter().any(|word| text.contains(word))
}

/// `reset after 1h49m1s`.
static RESET_AFTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)reset after ((?:\d+[dhms])+)").expect("reset-after pattern"));
static DURATION_PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)([dhms])").expect("duration pattern"));
/// `resets 3pm (Europe/Paris)`, `resets 12:30am (…)`, `resets Oct 5 at 9am (…)`.
static RESETS_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)resets (?:([a-z]{3}) (\d{1,2}) at )?(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\s*\(([^)\s]+)\)",
    )
    .expect("resets pattern")
});
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// When the limit in `text`, hit at `at`, resets: the time it names, the
/// next one after `at` when it names a clock time, else `at` plus an hour.
pub fn limit_reset(text: &str, at: Timestamp) -> Timestamp {
    reset_after(text, at)
        .or_else(|| resets_at(text, at))
        .unwrap_or_else(|| at + jiff::SignedDuration::from_millis(LIMIT_RETRY_MS))
}

fn reset_after(text: &str, at: Timestamp) -> Option<Timestamp> {
    let spec = RESET_AFTER.captures(text)?.get(1)?.as_str();
    let mut secs: i64 = 0;
    for part in DURATION_PART.captures_iter(spec) {
        let count: i64 = part[1].parse().ok()?;
        let unit = match &part[2] {
            "d" => 86_400,
            "h" => 3_600,
            "m" => 60,
            _ => 1,
        };
        secs = secs.checked_add(count.checked_mul(unit)?)?;
    }
    at.checked_add(jiff::SignedDuration::from_secs(secs)).ok()
}

fn resets_at(text: &str, at: Timestamp) -> Option<Timestamp> {
    let found = RESETS_AT.captures(text)?;
    let zone = TimeZone::get(&found[6]).ok()?;
    // `\d{1,2}` fits a `u8`; `Time::new` refuses an hour or minute out of range.
    let mut hour = i8::try_from(found[3].parse::<u8>().ok()?).ok()?;
    let minute = match found.get(4) {
        Some(minute) => i8::try_from(minute.as_str().parse::<u8>().ok()?).ok()?,
        None => 0,
    };
    match found.get(5).map(|m| m.as_str().to_lowercase()).as_deref() {
        Some("am") if hour == 12 => hour = 0,
        Some("pm") if hour < 12 => hour += 12,
        _ => {}
    }
    let time = Time::new(hour, minute, 0, 0).ok()?;
    let now = at.to_zoned(zone.clone());
    let reset = |date: Date| date.to_datetime(time).to_zoned(zone.clone()).ok();
    match (found.get(1), found.get(2)) {
        (Some(month), Some(day)) => {
            let month = MONTHS
                .iter()
                .position(|name| name.eq_ignore_ascii_case(month.as_str()))?;
            let day = i8::try_from(day.as_str().parse::<u8>().ok()?).ok()?;
            let on = |year: i16| Date::new(year, month as i8 + 1, day).ok().and_then(reset);
            let this = on(now.year())?;
            if this.timestamp() > at {
                Some(this.timestamp())
            } else {
                Some(on(now.year() + 1)?.timestamp())
            }
        }
        _ => {
            let today = reset(now.date())?;
            if today.timestamp() > at {
                Some(today.timestamp())
            } else {
                Some(reset(now.date().tomorrow().ok()?)?.timestamp())
            }
        }
    }
}

fn scan_turn(kind: TranscriptKind, path: &str, at: String) -> io::Result<Turn> {
    let mut lines = LinesFromEnd::open(path)?;
    let mut tool = None;
    let mut tool_at = None;
    let mut running = false;
    let mut failed = None;
    let mut user_after = false;
    let mut settled = false;
    let mut results: Vec<String> = Vec::new();
    let mut anonymous = false;
    let mut after = 0;
    while let Some(line) = lines.next_line() {
        if settled {
            after += 1;
            if after > TURN_SCAN_LINES {
                break;
            }
        }
        let Some(entry) = turn_line::project(&line) else {
            continue;
        };
        let Some(found) = seen(kind, &entry) else {
            continue;
        };
        let error = match found {
            Seen::Result(ids) => {
                anonymous |= ids.is_empty();
                results.extend(ids);
                continue;
            }
            Seen::User => {
                user_after = true;
                continue;
            }
            Seen::Assistant(error) => error,
            Seen::Tool(call, error) => {
                running = match &call.id {
                    Some(id) => !results.contains(id),
                    None => results.is_empty() && !anonymous,
                };
                tool = Some(call.text);
                tool_at = str_of(&entry, "timestamp").map(str::to_string);
                error
            }
        };
        if !settled {
            settled = true;
            if !user_after {
                failed = error;
            }
        }
        if tool.is_some() {
            break;
        }
    }
    if lines.failed {
        return Err(io::Error::other("transcript read stopped short"));
    }
    Ok(Turn {
        tool,
        running,
        failed,
        at,
        tool_at,
    })
}

#[derive(Debug)]
struct CachedTurn {
    mtime: u64,
    len: u64,
    round: u64,
    turn: Option<Turn>,
}

/// Turns already read, by `(cwd, transcript path, marker)`: kept while the
/// file keeps its modification time and length. Only successful reads are kept.
#[derive(Debug, Default)]
pub struct TurnCache {
    entries: HashMap<(TranscriptKind, String, String, Option<String>), CachedTurn>,
    round: u64,
    /// How many transcripts were opened (a cache hit opens none).
    pub reads: usize,
}

impl TurnCache {
    /// Starts a round: `finish` then drops what the round did not use.
    pub fn begin(&mut self) {
        self.round += 1;
    }

    pub fn finish(&mut self) {
        let round = self.round;
        self.entries.retain(|_, entry| entry.round == round);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The newest main-chain tool call, whether it still runs, and a Pi turn
/// that stopped on an API error, in the newest transcript of `kind` for
/// `cwd` written since `since_ms` (opened by a user message naming
/// `marker_text`); `None` for `codex` or an unknown `kind`.
pub fn read_turn(
    kind: &str,
    cwd: &str,
    since_ms: f64,
    homes: &Homes,
    marker_text: Option<&str>,
) -> Option<Turn> {
    read_turn_cached(kind, cwd, since_ms, homes, marker_text, None)
}

/// `read_turn`, skipping the files `cache` holds (as of `now_ms`).
pub fn read_turn_cached(
    kind: &str,
    cwd: &str,
    since_ms: f64,
    homes: &Homes,
    marker_text: Option<&str>,
    mut cache: Option<(&mut TurnCache, i64)>,
) -> Option<Turn> {
    let kind = TranscriptKind::parse(kind).filter(|kind| *kind != TranscriptKind::Codex)?;
    let forms = cwd_forms(cwd);
    let known: HashSet<String> = forms.iter().cloned().collect();
    let marker_key = marker_text.map(str::to_string);
    for candidate in candidates(kind, &forms, since_ms, homes.of(kind)) {
        let key = (candidate.mtime_ms.to_bits(), candidate.len);
        let cache_key = (
            kind,
            cwd.to_string(),
            candidate.path.clone(),
            marker_key.clone(),
        );
        if let Some((cache, _)) = cache.as_mut()
            && let Some(entry) = cache.entries.get_mut(&cache_key)
            && (entry.mtime, entry.len) == key
        {
            entry.round = cache.round;
            match &entry.turn {
                Some(turn) => return Some(turn.clone()),
                None => continue,
            }
        }
        let scan = || -> io::Result<Option<Turn>> {
            if !owns(kind, &candidate.path, &known)? {
                return Ok(None);
            }
            if let Some(text) = marker_text
                && !prompted(&candidate.path, kind, text)?
            {
                return Ok(None);
            }
            scan_turn(kind, &candidate.path, iso_string(candidate.mtime_ms as i64)).map(Some)
        };
        static TURNS: LazyLock<Tails<Turn>> = LazyLock::new(Default::default);
        let read = if cache.is_none() {
            memo(&TURNS, kind, &forms, &candidate, marker_text, || {
                scan().map(|turn| (turn, true))
            })
        } else {
            scan()
        };
        if let Some((cache, _)) = cache.as_mut() {
            cache.reads += 1;
            // An error is not an answer: the next read tries again.
            if let Ok(turn) = &read {
                cache.entries.insert(
                    cache_key,
                    CachedTurn {
                        mtime: key.0,
                        len: key.1,
                        round: cache.round,
                        turn: turn.clone(),
                    },
                );
            }
        }
        if let Ok(Some(turn)) = read {
            return Some(turn);
        }
    }
    None
}

#[test]
fn tail_memo_reuses_only_complete_results_with_the_same_marker_and_version() {
    let cache: Tails<u32> = Default::default();
    let mut file = Candidate {
        identity: (1, 2, 3, 4),
        path: "test".into(),
        len: 1,
        mtime_ms: 5.0,
    };
    let read = |file: &Candidate, marker, value, complete| {
        memo(
            &cache,
            TranscriptKind::Claude,
            &[],
            file,
            Some(marker),
            || Ok((Some(value), complete)),
        )
        .unwrap()
    };
    assert_eq!(read(&file, "a", 1, false), Some(1));
    assert_eq!(read(&file, "a", 2, true), Some(2));
    assert_eq!(read(&file, "a", 3, true), Some(2));
    assert_eq!(read(&file, "b", 4, true), Some(4));
    file.len += 1;
    assert_eq!(read(&file, "a", 5, true), Some(5));
}
