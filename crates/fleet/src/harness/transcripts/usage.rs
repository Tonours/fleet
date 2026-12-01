//! The tokens a harness spent in a folder: every usage entry of its
//! transcripts, read forward, for the token cost of a thread.
//!
//! Counts follow `SessionTokens`: `input` is every input token, cache reads
//! and writes included, `cached` the cache reads, `output` the output.

use super::{
    Homes, Json, MTIME_SLACK_MS, TranscriptKind, claude_folder, codex_day_dirs, count, cwd_forms,
    head, is_jsonl, join, mtime_ms, object, parse, pi_folder, str_of,
};
use crate::time::parse_ms;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read as _};

/// The default cap on the bytes read of one transcript.
pub const FILE_BYTES: u64 = 256 * 1024 * 1024;
/// The default cap on the bytes one cost request reads, probes included.
pub const REQUEST_BYTES: u64 = 1024 * 1024 * 1024;
/// The bytes an ownership probe reads at most (`head`).
const PROBE_BYTES: u64 = 1024 * 1024;

/// The bytes a cost request may still read.
#[derive(Debug, Clone)]
pub struct Budget {
    pub file_bytes: u64,
    pub left: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            file_bytes: FILE_BYTES,
            left: REQUEST_BYTES,
        }
    }
}

impl Budget {
    /// Charges `bytes`; whether they fitted.
    fn take(&mut self, bytes: u64) -> bool {
        if bytes > self.left {
            self.left = 0;
            return false;
        }
        self.left -= bytes;
        true
    }
}

/// One model call's tokens, at the instant it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UsageEntry {
    pub at_ms: i64,
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

/// What the transcripts of one harness and folder hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsageRead {
    pub entries: Vec<UsageEntry>,
    /// The instants of every timestamped line of an owned transcript, sorted:
    /// a session whose window holds none has no transcript.
    pub lines: Vec<i64>,
    /// The number of owned transcripts read.
    pub files: usize,
    /// A transcript was unreadable, over its cap, or left unread by the budget.
    pub partial: bool,
    /// The harness home does not exist.
    pub no_home: bool,
}

/// Every usage entry of `kind`'s transcripts for `cwd`, in files written
/// since `from_ms`; Codex rollouts are searched in the day folders from
/// `codex_since_ms`. `None` for an unknown `kind`.
pub fn read_usage(
    kind: &str,
    cwd: &str,
    from_ms: f64,
    codex_since_ms: f64,
    homes: &Homes,
    budget: &mut Budget,
) -> Option<UsageRead> {
    let kind = TranscriptKind::parse(kind)?;
    let home = homes.of(kind);
    let mut read = UsageRead::default();
    if !fs::metadata(home).is_ok_and(|info| info.is_dir()) {
        read.no_home = true;
        return Some(read);
    }
    let forms = cwd_forms(cwd);
    let known: HashSet<String> = forms.iter().cloned().collect();
    let mut scan = Scan {
        kind,
        known: &known,
        entries: Vec::new(),
        keyed: HashMap::new(),
        lines: Vec::new(),
    };
    let (paths, unlisted) = files(kind, &forms, home, from_ms, codex_since_ms);
    read.partial = unlisted;
    for path in paths {
        let Ok(info) = fs::metadata(&path) else {
            read.partial = true;
            continue;
        };
        if kind != TranscriptKind::Claude {
            if !budget.take(info.len().min(PROBE_BYTES)) {
                read.partial = true;
                continue;
            }
            match owned(kind, &path, info.len(), &known) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => {
                    read.partial = true;
                    continue;
                }
            }
        }
        let size = info.len().min(budget.file_bytes);
        if !budget.take(size) {
            read.partial = true;
            continue;
        }
        let scanned = scan.file(&path, size);
        if scanned.is_err() || info.len() > budget.file_bytes {
            read.partial = true;
        }
        read.files += 1;
    }
    read.entries = scan.entries;
    read.entries.extend(scan.keyed.into_values());
    read.entries.sort_by_key(|entry| entry.at_ms);
    scan.lines.sort_unstable();
    scan.lines.dedup();
    read.lines = scan.lines;
    Some(read)
}

/// The names in `dir`; `None` when it exists but cannot be listed.
fn listing(dir: &str) -> Option<Vec<String>> {
    match fs::read_dir(dir) {
        Ok(found) => Some(
            found
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

/// The candidate transcripts of `kind` for the cwd `forms`, and whether a
/// folder could not be listed.
fn files(
    kind: TranscriptKind,
    forms: &[String],
    home: &str,
    from_ms: f64,
    codex_since_ms: f64,
) -> (Vec<String>, bool) {
    let mut unlisted = false;
    let mut dirs: Vec<String> = Vec::new();
    match kind {
        TranscriptKind::Claude => {
            for form in forms {
                let folder = join(&[home, "projects", &claude_folder(form)]);
                let names = listing(&folder).unwrap_or_else(|| {
                    unlisted = true;
                    Vec::new()
                });
                for name in names {
                    let agents = join(&[&folder, &name, "subagents"]);
                    if fs::metadata(&agents).is_ok_and(|info| info.is_dir()) {
                        dirs.push(agents);
                    }
                }
                dirs.push(folder);
            }
        }
        TranscriptKind::Codex => dirs = codex_day_dirs(home, codex_since_ms),
        TranscriptKind::Pi => {
            dirs = forms
                .iter()
                .map(|form| join(&[home, "sessions", &pi_folder(form)]))
                .collect();
        }
    }
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for dir in dirs {
        if !seen.insert(dir.clone()) {
            continue;
        }
        let Some(names) = listing(&dir) else {
            unlisted = true;
            continue;
        };
        for name in names {
            let wanted = match kind {
                TranscriptKind::Codex => name.starts_with("rollout-") && is_jsonl(&name),
                _ => is_jsonl(&name),
            };
            if !wanted {
                continue;
            }
            let path = join(&[&dir, &name]);
            if fs::metadata(&path)
                .is_ok_and(|info| info.is_file() && mtime_ms(&info) >= from_ms - MTIME_SLACK_MS)
            {
                found.push(path);
            }
        }
    }
    found.sort();
    (found, unlisted)
}

/// Whether a Codex or Pi transcript belongs to the cwd: its first line
/// names it, and a Codex rollout is not a `codex exec` run. A first line
/// longer than the probe cannot be judged: an error.
fn owned(
    kind: TranscriptKind,
    path: &str,
    len: u64,
    known: &HashSet<String>,
) -> std::io::Result<bool> {
    let text = head(path)?;
    if !text.contains('\n') && len > text.len() as u64 {
        return Err(std::io::Error::other("first line longer than the probe"));
    }
    let first = parse(text.split('\n').next().unwrap_or(""));
    Ok(first.is_some_and(|meta| match kind {
        TranscriptKind::Codex => {
            str_of(&meta, "type") == Some("session_meta")
                && object(meta.get("payload")).is_some_and(|payload| {
                    str_of(payload, "cwd").is_some_and(|cwd| known.contains(cwd))
                        && str_of(payload, "source") != Some("exec")
                })
        }
        TranscriptKind::Pi => {
            str_of(&meta, "type") == Some("session")
                && str_of(&meta, "cwd").is_some_and(|cwd| known.contains(cwd))
        }
        TranscriptKind::Claude => true,
    }))
}

fn instant(entry: &Json) -> Option<i64> {
    str_of(entry, "timestamp").and_then(parse_ms)
}

/// The entries found so far across the files of one read.
struct Scan<'a> {
    kind: TranscriptKind,
    known: &'a HashSet<String>,
    entries: Vec<UsageEntry>,
    /// Calls by key: a streamed Claude call repeats on several lines, and a
    /// forked Pi session copies its parent's entries with their ids.
    keyed: HashMap<String, UsageEntry>,
    lines: Vec<i64>,
}

impl Scan<'_> {
    /// Reads the first `size` bytes of `path` forward.
    fn file(&mut self, path: &str, size: u64) -> std::io::Result<()> {
        let mut reader = BufReader::new(File::open(path)?.take(size));
        let mut buffer = Vec::new();
        let mut codex_before = [0u64; 3];
        loop {
            buffer.clear();
            if reader.read_until(b'\n', &mut buffer)? == 0 {
                return Ok(());
            }
            let Some(entry) = parse(&String::from_utf8_lossy(&buffer)) else {
                continue;
            };
            if self.kind == TranscriptKind::Claude
                && !str_of(&entry, "cwd").is_some_and(|cwd| self.known.contains(cwd))
            {
                continue;
            }
            let Some(at_ms) = instant(&entry) else {
                continue;
            };
            self.lines.push(at_ms);
            match self.kind {
                TranscriptKind::Claude => {
                    if let Some((key, usage)) = claude_usage(&entry, at_ms, path) {
                        self.keyed
                            .entry(key)
                            .and_modify(|call| *call = merged(*call, usage))
                            .or_insert(usage);
                    }
                }
                TranscriptKind::Codex => {
                    if let Some(total) = codex_total(&entry) {
                        let [input, cached, output] = increase(total, codex_before);
                        codex_before = total;
                        if input + cached + output > 0 {
                            self.entries.push(UsageEntry {
                                at_ms,
                                input,
                                cached,
                                output,
                            });
                        }
                    }
                }
                TranscriptKind::Pi => {
                    if let Some(usage) = pi_usage(&entry, at_ms) {
                        match str_of(&entry, "id") {
                            Some(id) => {
                                self.keyed.entry(format!("{id}@{at_ms}")).or_insert(usage);
                            }
                            None => self.entries.push(usage),
                        }
                    }
                }
            }
        }
    }
}

/// One Claude call seen twice: the snapshot with the most output, at the
/// earliest instant the call was written.
fn merged(call: UsageEntry, seen: UsageEntry) -> UsageEntry {
    let kept = if seen.output > call.output {
        seen
    } else {
        call
    };
    UsageEntry {
        at_ms: call.at_ms.min(seen.at_ms),
        ..kept
    }
}

/// What a cumulative Codex total added since `before`; a counter that went
/// down started again from zero, so all of `total` is new.
fn increase(total: [u64; 3], before: [u64; 3]) -> [u64; 3] {
    if total.iter().zip(before).any(|(now, was)| *now < was) {
        return total;
    }
    [
        total[0] - before[0],
        total[1] - before[1],
        total[2] - before[2],
    ]
}

/// A Claude assistant entry's call key and tokens; print-mode runs
/// (`entrypoint` `sdk-cli`) are left out.
fn claude_usage(entry: &Json, at_ms: i64, path: &str) -> Option<(String, UsageEntry)> {
    if str_of(entry, "type") != Some("assistant") || str_of(entry, "entrypoint") == Some("sdk-cli")
    {
        return None;
    }
    let message = object(entry.get("message"))?;
    let usage = object(message.get("usage"))?;
    let field = |key: &str| count(usage.get(key)).unwrap_or(0);
    let cached = field("cache_read_input_tokens");
    let key = str_of(message, "id")
        .or_else(|| str_of(entry, "requestId"))
        .map(str::to_string)
        .or_else(|| str_of(entry, "uuid").map(|uuid| format!("{path}#{uuid}")))?;
    Some((
        key,
        UsageEntry {
            at_ms,
            input: field("input_tokens") + field("cache_creation_input_tokens") + cached,
            cached,
            output: field("output_tokens"),
        },
    ))
}

/// A Codex `token_count` event's cumulative input, cached and output.
fn codex_total(entry: &Json) -> Option<[u64; 3]> {
    if str_of(entry, "type") != Some("event_msg") {
        return None;
    }
    let payload = object(entry.get("payload"))?;
    if str_of(payload, "type") != Some("token_count") {
        return None;
    }
    let total = object(object(payload.get("info"))?.get("total_token_usage"))?;
    let field = |key: &str| count(total.get(key)).unwrap_or(0);
    Some([
        field("input_tokens"),
        field("cached_input_tokens"),
        field("output_tokens"),
    ])
}

/// A Pi assistant message's tokens; Pi's `input` leaves the cache out.
fn pi_usage(entry: &Json, at_ms: i64) -> Option<UsageEntry> {
    if str_of(entry, "type") != Some("message") {
        return None;
    }
    let message = object(entry.get("message"))?;
    if str_of(message, "role") != Some("assistant") {
        return None;
    }
    let usage = object(message.get("usage"))?;
    let field = |key: &str| count(usage.get(key)).unwrap_or(0);
    let cached = field("cacheRead");
    Some(UsageEntry {
        at_ms,
        input: field("input") + cached + field("cacheWrite"),
        cached,
        output: field("output"),
    })
}
