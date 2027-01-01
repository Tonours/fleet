//! The tokens a harness spent in a folder: every usage entry of its
//! transcripts, read forward, for the token cost of a thread.
//!
//! Counts follow `SessionTokens`: `input` is every input token, cache reads
//! and writes included, `cached` the cache reads, `output` the output.

use super::resume::{Mark, Stamp, stamp};
use super::{
    CHUNK_BYTES, Homes, MTIME_SLACK_MS, TranscriptKind, claude_folder, codex_day_dirs, cwd_forms,
    is_jsonl, join, mtime_ms, object, parse, pi_folder, read_first_line, str_of,
};
use crate::time::parse_ms;
use serde::de::{Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read as _, Seek as _};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

/// The default cap on the bytes read of one transcript.
pub const FILE_BYTES: u64 = 256 * 1024 * 1024;
/// The default cap on the bytes one cost request reads, probes included.
pub const REQUEST_BYTES: u64 = 1024 * 1024 * 1024;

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
    let mut scan = Summary::default();
    let (paths, unlisted) = files(kind, &forms, home, from_ms, codex_since_ms, None);
    read.partial = unlisted;
    for path in paths {
        let Ok(info) = fs::metadata(&path) else {
            read.partial = true;
            continue;
        };
        if kind != TranscriptKind::Claude {
            match owned(kind, &path, info.len(), &known, budget) {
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
        let (part, scanned) = file_summary(kind, &forms, &known, &path, size);
        scan.entries.extend(part.entries);
        scan.lines.extend(part.lines);
        for (key, entry) in part.keyed {
            scan.keyed
                .entry(key)
                .and_modify(|previous| {
                    if kind == TranscriptKind::Claude {
                        *previous = merged(*previous, entry);
                    }
                })
                .or_insert(entry);
        }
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

/// The study shares usage discovery and ownership checks. A file outside
/// the configured home or over budget makes the window incomplete. The
/// reader still has to verify timestamps and disambiguate concurrent roots.
pub(crate) fn study_files(
    kind: TranscriptKind,
    cwd: &str,
    home: &str,
    from: i64,
    to: i64,
    budget: &mut Budget,
) -> Option<Vec<String>> {
    if to < from {
        return None;
    }
    let root = fs::canonicalize(home).ok()?;
    let forms = cwd_forms(cwd);
    let known: HashSet<_> = forms.iter().cloned().collect();
    let (paths, partial) = files(kind, &forms, home, from as f64, from as f64, Some(to));
    if partial || paths.len() > 4096 {
        return None;
    }
    let mut matched = Vec::new();
    for path in paths {
        let absolute = fs::canonicalize(&path).ok()?;
        if !absolute.starts_with(&root) || fs::symlink_metadata(&path).ok()?.is_symlink() {
            return None;
        }
        let size = fs::metadata(&absolute).ok()?.len();
        if kind != TranscriptKind::Claude && !owned(kind, &path, size, &known, budget).ok()? {
            continue;
        }
        if size > budget.file_bytes || matched.len() >= 64 || !budget.take(size) {
            return None;
        }
        matched.push(absolute.to_str()?.to_owned());
    }
    Some(matched)
}

/// A missing component is optional only under a reachable directory.
/// `NotFound` also applies to a dangling link at the path or an ancestor.
fn absent_directory(dir: &Path, error: &io::Error) -> bool {
    if error.kind() != io::ErrorKind::NotFound {
        return false;
    }
    for path in dir.ancestors() {
        let path = if path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            path
        };
        match fs::symlink_metadata(path) {
            Ok(_) => return path != dir && fs::metadata(path).is_ok_and(|info| info.is_dir()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
    }
    false
}

/// The names in `dir`; `None` when discovery could not list it.
fn listing(dir: &str) -> Option<Vec<String>> {
    match fs::read_dir(dir) {
        Ok(found) => found
            .map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect(),
        Err(error) if absent_directory(Path::new(dir), &error) => Some(Vec::new()),
        Err(_) => None,
    }
}

/// A transcript can be resumed after the cutoff. Without a birth time,
/// keep it for the reader to check event times under the usual limits.
fn created_after(birth: Option<std::time::SystemTime>, end_ms: i64) -> bool {
    birth
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|at| at.as_millis() as i128 > i128::from(end_ms))
}

/// The candidate transcripts of `kind` for the cwd `forms`, and whether a
/// folder could not be listed.
fn files(
    kind: TranscriptKind,
    forms: &[String],
    home: &str,
    from_ms: f64,
    codex_since_ms: f64,
    through_ms: Option<i64>,
) -> (Vec<String>, bool) {
    let mut unlisted = false;
    let mut dirs: Vec<String> = Vec::new();
    match kind {
        TranscriptKind::Claude => {
            for form in forms {
                let folder = join(&[home, "projects", &claude_folder(form)]);
                match fs::read_dir(&folder) {
                    Ok(entries) => {
                        for entry in entries {
                            let Ok(entry) = entry else {
                                unlisted = true;
                                continue;
                            };
                            match entry.file_type() {
                                Ok(kind) if kind.is_dir() || kind.is_symlink() => {}
                                Ok(_) => continue,
                                Err(_) => {
                                    unlisted = true;
                                    continue;
                                }
                            }
                            let agents = entry.path().join("subagents");
                            match fs::metadata(&agents) {
                                Ok(m) if m.is_dir() => {
                                    if let Ok(path) = agents.into_os_string().into_string() {
                                        dirs.push(path);
                                    } else {
                                        unlisted = true;
                                    }
                                }
                                Ok(_) => {}
                                Err(error) if absent_directory(&agents, &error) => {}
                                Err(_) => unlisted = true,
                            }
                        }
                    }
                    Err(error) if absent_directory(Path::new(&folder), &error) => {}
                    Err(_) => unlisted = true,
                }
                dirs.push(folder);
            }
        }
        TranscriptKind::Codex => {
            dirs = codex_day_dirs(home, codex_since_ms, through_ms, |dir| {
                listing(dir).unwrap_or_else(|| {
                    unlisted = true;
                    Vec::new()
                })
            });
        }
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
            let Ok(info) = fs::metadata(&path) else {
                unlisted = true;
                continue;
            };
            let modified = mtime_ms(&info);
            if !info.is_file() || modified < from_ms - MTIME_SLACK_MS {
                continue;
            }
            if let Some(end) = through_ms
                && modified.floor() > end as f64
                && created_after(info.created().ok(), end)
            {
                continue;
            }
            found.push(path);
        }
    }
    found.sort();
    (found, unlisted)
}

/// Whether a Codex or Pi transcript belongs to the cwd: its first line
/// names it, and a Codex rollout is not a `codex exec` run. Only a
/// readable header can establish that a transcript belongs elsewhere.
fn owned(
    kind: TranscriptKind,
    path: &str,
    len: u64,
    known: &HashSet<String>,
    budget: &mut Budget,
) -> std::io::Result<bool> {
    // Most foreign rollouts have a short first line. Charge only the
    // chunks read while probing it, even when the file is very large.
    let limit = budget.left.min(CHUNK_BYTES as u64) as usize;
    let (line, found_newline, bytes_read) = read_first_line(path, limit).inspect_err(|_| {
        budget.take(limit as u64);
    })?;
    budget.take(bytes_read as u64);
    if !found_newline && len > bytes_read as u64 {
        return Err(std::io::Error::other("first line longer than the probe"));
    }
    let invalid =
        || std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid transcript header");
    let meta = std::str::from_utf8(&line)
        .ok()
        .and_then(parse)
        .ok_or_else(invalid)?;
    let session = match (kind, str_of(&meta, "type")) {
        (TranscriptKind::Codex, Some("session_meta")) => {
            let payload = object(meta.get("payload")).ok_or_else(invalid)?;
            if str_of(payload, "source") == Some("exec") {
                return Ok(false);
            }
            payload
        }
        (TranscriptKind::Pi, Some("session")) => &meta,
        (TranscriptKind::Claude, _) => return Ok(true),
        _ => return Err(invalid()),
    };
    let cwd = str_of(session, "cwd")
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    Ok(known.contains(cwd))
}

pub(super) struct Key<'de>(pub(super) Cow<'de, str>);

impl<'de> Deserialize<'de> for Key<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct KeyVisitor;
        impl<'de> Visitor<'de> for KeyVisitor {
            type Value = Key<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object key")
            }
            fn visit_borrowed_str<E>(self, value: &'de str) -> Result<Self::Value, E> {
                Ok(Key(Cow::Borrowed(value)))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(Key(Cow::Owned(value.to_string())))
            }
            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(Key(Cow::Owned(value)))
            }
        }
        deserializer.deserialize_str(KeyVisitor)
    }
}

/// Discards any JSON value without heap allocation while preserving full
/// `serde_json::Value` validation (lone surrogates, numeric range, recursion limit).
pub(super) struct StrictDiscard;

impl<'de> Deserialize<'de> for StrictDiscard {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StrictDiscardVisitor;
        impl<'de> Visitor<'de> for StrictDiscardVisitor {
            type Value = StrictDiscard;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any valid JSON value")
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_borrowed_str<E>(self, _: &'de str) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(StrictDiscard)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                drain_seq(seq)?;
                Ok(StrictDiscard)
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                drain_map(map)?;
                Ok(StrictDiscard)
            }
        }
        deserializer.deserialize_any(StrictDiscardVisitor)
    }
}

fn drain_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<(), A::Error> {
    while seq.next_element::<StrictDiscard>()?.is_some() {}
    Ok(())
}

fn drain_map<'de, A: MapAccess<'de>>(mut map: A) -> Result<(), A::Error> {
    while map.next_entry::<StrictDiscard, StrictDiscard>()?.is_some() {}
    Ok(())
}

struct Text<'de>(Option<Cow<'de, str>>);

impl<'de> Deserialize<'de> for Text<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TextVisitor;
        impl<'de> Visitor<'de> for TextVisitor {
            type Value = Text<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_borrowed_str<E>(self, value: &'de str) -> Result<Self::Value, E> {
                Ok(Text(Some(Cow::Borrowed(value))))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(Text(Some(Cow::Owned(value.to_string()))))
            }
            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(Text(Some(Cow::Owned(value))))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(Text(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(Text(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(Text(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(Text(None))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Text(None))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(Text(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                drain_seq(seq)?;
                Ok(Text(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                drain_map(map)?;
                Ok(Text(None))
            }
        }
        deserializer.deserialize_any(TextVisitor)
    }
}

struct OptCount(Option<u64>);

impl<'de> Deserialize<'de> for OptCount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OptCountVisitor;
        impl<'de> Visitor<'de> for OptCountVisitor {
            type Value = OptCount;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(OptCount(Some(value)))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(OptCount(u64::try_from(value).ok()))
            }
            fn visit_f64<E>(self, number: f64) -> Result<Self::Value, E> {
                let whole = (number.is_finite()
                    && number >= 0.0
                    && number.fract() == 0.0
                    && number < 1.8e19)
                    .then_some(number as u64);
                Ok(OptCount(whole))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptCount(None))
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(OptCount(None))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OptCount(None))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OptCount(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                drain_seq(seq)?;
                Ok(OptCount(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                drain_map(map)?;
                Ok(OptCount(None))
            }
        }
        deserializer.deserialize_any(OptCountVisitor)
    }
}

trait MapParse<'de>: Sized {
    fn from_map<A: MapAccess<'de>>(map: A) -> Result<Self, A::Error>;
}

struct OptObj<T>(Option<T>);

impl<'de, T: MapParse<'de>> Deserialize<'de> for OptObj<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OptObjVisitor<T>(std::marker::PhantomData<T>);
        impl<'de, T: MapParse<'de>> Visitor<'de> for OptObjVisitor<T> {
            type Value = OptObj<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                Ok(OptObj(Some(T::from_map(map)?)))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OptObj(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                drain_seq(seq)?;
                Ok(OptObj(None))
            }
        }
        deserializer.deserialize_any(OptObjVisitor(std::marker::PhantomData))
    }
}

#[derive(Default)]
struct ClaudeUsageFields {
    input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

impl<'de> MapParse<'de> for ClaudeUsageFields {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "input_tokens" => out.input_tokens = map.next_value::<OptCount>()?.0,
                "cache_creation_input_tokens" => {
                    out.cache_creation_input_tokens = map.next_value::<OptCount>()?.0
                }
                "cache_read_input_tokens" => {
                    out.cache_read_input_tokens = map.next_value::<OptCount>()?.0
                }
                "output_tokens" => out.output_tokens = map.next_value::<OptCount>()?.0,
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct ClaudeMessageFields<'de> {
    id: Option<Cow<'de, str>>,
    usage: Option<ClaudeUsageFields>,
}

impl<'de> MapParse<'de> for ClaudeMessageFields<'de> {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "id" => out.id = map.next_value::<Text<'de>>()?.0,
                "usage" => out.usage = map.next_value::<OptObj<ClaudeUsageFields>>()?.0,
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct CodexTotalFields {
    input_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

impl<'de> MapParse<'de> for CodexTotalFields {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "input_tokens" => out.input_tokens = map.next_value::<OptCount>()?.0,
                "cached_input_tokens" => out.cached_input_tokens = map.next_value::<OptCount>()?.0,
                "output_tokens" => out.output_tokens = map.next_value::<OptCount>()?.0,
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct CodexInfoFields {
    total_token_usage: Option<CodexTotalFields>,
}

impl<'de> MapParse<'de> for CodexInfoFields {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "total_token_usage" => {
                    out.total_token_usage = map.next_value::<OptObj<CodexTotalFields>>()?.0
                }
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct CodexPayloadFields<'de> {
    kind: Option<Cow<'de, str>>,
    info: Option<CodexInfoFields>,
}

impl<'de> MapParse<'de> for CodexPayloadFields<'de> {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "type" => out.kind = map.next_value::<Text<'de>>()?.0,
                "info" => out.info = map.next_value::<OptObj<CodexInfoFields>>()?.0,
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct PiUsageFields {
    input: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
    output: Option<u64>,
}

impl<'de> MapParse<'de> for PiUsageFields {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "input" => out.input = map.next_value::<OptCount>()?.0,
                "cacheRead" => out.cache_read = map.next_value::<OptCount>()?.0,
                "cacheWrite" => out.cache_write = map.next_value::<OptCount>()?.0,
                "output" => out.output = map.next_value::<OptCount>()?.0,
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct PiMessageFields<'de> {
    role: Option<Cow<'de, str>>,
    usage: Option<PiUsageFields>,
}

impl<'de> MapParse<'de> for PiMessageFields<'de> {
    fn from_map<A: MapAccess<'de>>(mut map: A) -> Result<Self, A::Error> {
        let mut out = Self::default();
        while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
            match key.as_ref() {
                "role" => out.role = map.next_value::<Text<'de>>()?.0,
                "usage" => out.usage = map.next_value::<OptObj<PiUsageFields>>()?.0,
                _ => {
                    let _: StrictDiscard = map.next_value()?;
                }
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
struct UsageLine<'de> {
    timestamp: Option<Cow<'de, str>>,
    cwd: Option<Cow<'de, str>>,
    kind: Option<Cow<'de, str>>,
    entrypoint: Option<Cow<'de, str>>,
    request_id: Option<Cow<'de, str>>,
    uuid: Option<Cow<'de, str>>,
    id: Option<Cow<'de, str>>,
    claude_message: Option<ClaudeMessageFields<'de>>,
    codex_payload: Option<CodexPayloadFields<'de>>,
    pi_message: Option<PiMessageFields<'de>>,
}

struct UsageLineSeed(TranscriptKind);

impl<'de> DeserializeSeed<'de> for UsageLineSeed {
    type Value = UsageLine<'de>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct LineVisitor(TranscriptKind);
        impl<'de> Visitor<'de> for LineVisitor {
            type Value = UsageLine<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = UsageLine::default();
                while let Some(Key(key)) = map.next_key::<Key<'de>>()? {
                    match (self.0, key.as_ref()) {
                        (_, "timestamp") => out.timestamp = map.next_value::<Text<'de>>()?.0,
                        (_, "type") => out.kind = map.next_value::<Text<'de>>()?.0,
                        (TranscriptKind::Claude, "cwd") => {
                            out.cwd = map.next_value::<Text<'de>>()?.0
                        }
                        (TranscriptKind::Claude, "entrypoint") => {
                            out.entrypoint = map.next_value::<Text<'de>>()?.0
                        }
                        (TranscriptKind::Claude, "requestId") => {
                            out.request_id = map.next_value::<Text<'de>>()?.0
                        }
                        (TranscriptKind::Claude, "uuid") => {
                            out.uuid = map.next_value::<Text<'de>>()?.0
                        }
                        (TranscriptKind::Claude, "message") => {
                            out.claude_message =
                                map.next_value::<OptObj<ClaudeMessageFields<'de>>>()?.0
                        }
                        (TranscriptKind::Codex, "payload") => {
                            out.codex_payload =
                                map.next_value::<OptObj<CodexPayloadFields<'de>>>()?.0
                        }
                        (TranscriptKind::Pi, "id") => out.id = map.next_value::<Text<'de>>()?.0,
                        (TranscriptKind::Pi, "message") => {
                            out.pi_message = map.next_value::<OptObj<PiMessageFields<'de>>>()?.0
                        }
                        _ => {
                            let _: StrictDiscard = map.next_value()?;
                        }
                    }
                }
                Ok(out)
            }
        }
        deserializer.deserialize_map(LineVisitor(self.0))
    }
}

fn parse_usage_line(kind: TranscriptKind, line: &str) -> Option<UsageLine<'_>> {
    let mut de = serde_json::Deserializer::from_str(line);
    let entry = UsageLineSeed(kind).deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(entry)
}

#[derive(Clone, Default)]
struct Summary {
    mark: Mark,
    before: [u64; 3],
    entries: Vec<UsageEntry>,
    /// Calls by key: a streamed Claude call repeats on several lines, and a
    /// forked Pi session copies its parent's entries with their ids.
    keyed: HashMap<String, UsageEntry>,
    lines: Vec<i64>,
}

type UsageKey = (TranscriptKind, Vec<String>, String);
struct Saved {
    version: Stamp,
    summary: Summary,
    bytes: usize,
}
static HISTORY: LazyLock<Mutex<HashMap<UsageKey, Saved>>> = LazyLock::new(Default::default);

fn file_summary(
    kind: TranscriptKind,
    forms: &[String],
    known: &HashSet<String>,
    path: &str,
    size: u64,
) -> (Summary, std::io::Result<()>) {
    let mut part = Summary::default();
    let result = (|| {
        let mut file = File::open(path)?;
        let version = stamp(&file.metadata()?);
        let key = (kind, forms.to_vec(), path.to_owned());
        let lock = || HISTORY.lock().unwrap_or_else(|e| e.into_inner());
        if version.6 == size {
            let saved = lock().remove(&key);
            if let Some(saved) = saved
                && (saved.version == version
                    || saved.summary.mark.continues(&file, saved.version, version))
            {
                part = saved.summary;
            }
        }
        part.read(kind, known, path, &mut file, size)?;
        if part.mark.offset == size && size == version.6 && stamp(&file.metadata()?) == version {
            let bytes = part.lines.len() * 8
                + part.entries.len() * 32
                + part.keyed.keys().map(|k| k.len() + 96).sum::<usize>();
            const LIMIT: usize = 32 * 1024 * 1024;
            if bytes <= LIMIT {
                let mut history = lock();
                if history.len() >= 128
                    || history.values().map(|s| s.bytes).sum::<usize>() + bytes > LIMIT
                {
                    history.clear();
                }
                history.insert(
                    key,
                    Saved {
                        version,
                        summary: part.clone(),
                        bytes,
                    },
                );
            }
        }
        Ok(())
    })();
    (part, result)
}

impl Summary {
    fn read(
        &mut self,
        kind: TranscriptKind,
        known: &HashSet<String>,
        path: &str,
        file: &mut File,
        size: u64,
    ) -> std::io::Result<()> {
        if self.mark.offset == size {
            return Ok(());
        }
        file.seek(std::io::SeekFrom::Start(self.mark.offset))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file.take(size - self.mark.offset));
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            if reader.read_until(b'\n', &mut buffer)? == 0 {
                return Ok(());
            }
            // An unterminated record still counts for this request, but
            // may change when the writer finishes it. Never publish that cut.
            if buffer.ends_with(b"\n") {
                self.mark.advance(&buffer);
            }
            let line = String::from_utf8_lossy(&buffer);
            let Some(entry) = parse_usage_line(kind, &line) else {
                continue;
            };
            if kind == TranscriptKind::Claude
                && !entry.cwd.as_deref().is_some_and(|cwd| known.contains(cwd))
            {
                continue;
            }
            let Some(at_ms) = entry.timestamp.as_deref().and_then(parse_ms) else {
                continue;
            };
            self.lines.push(at_ms);
            match kind {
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
                        let [input, cached, output] = increase(total, self.before);
                        self.before = total;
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
                        match entry.id.as_deref() {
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
fn claude_usage(entry: &UsageLine<'_>, at_ms: i64, path: &str) -> Option<(String, UsageEntry)> {
    if entry.kind.as_deref() != Some("assistant") || entry.entrypoint.as_deref() == Some("sdk-cli")
    {
        return None;
    }
    let message = entry.claude_message.as_ref()?;
    let usage = message.usage.as_ref()?;
    let cached = usage.cache_read_input_tokens.unwrap_or(0);
    let key = message
        .id
        .as_deref()
        .or(entry.request_id.as_deref())
        .map(str::to_string)
        .or_else(|| entry.uuid.as_deref().map(|uuid| format!("{path}#{uuid}")))?;
    Some((
        key,
        UsageEntry {
            at_ms,
            input: usage.input_tokens.unwrap_or(0)
                + usage.cache_creation_input_tokens.unwrap_or(0)
                + cached,
            cached,
            output: usage.output_tokens.unwrap_or(0),
        },
    ))
}

/// A Codex `token_count` event's cumulative input, cached and output.
fn codex_total(entry: &UsageLine<'_>) -> Option<[u64; 3]> {
    if entry.kind.as_deref() != Some("event_msg") {
        return None;
    }
    let payload = entry.codex_payload.as_ref()?;
    if payload.kind.as_deref() != Some("token_count") {
        return None;
    }
    let total = payload.info.as_ref()?.total_token_usage.as_ref()?;
    Some([
        total.input_tokens.unwrap_or(0),
        total.cached_input_tokens.unwrap_or(0),
        total.output_tokens.unwrap_or(0),
    ])
}

/// A Pi assistant message's tokens; Pi's `input` leaves the cache out.
fn pi_usage(entry: &UsageLine<'_>, at_ms: i64) -> Option<UsageEntry> {
    if entry.kind.as_deref() != Some("message") {
        return None;
    }
    let message = entry.pi_message.as_ref()?;
    if message.role.as_deref() != Some("assistant") {
        return None;
    }
    let usage = message.usage.as_ref()?;
    let cached = usage.cache_read.unwrap_or(0);
    Some(UsageEntry {
        at_ms,
        input: usage.input.unwrap_or(0) + cached + usage.cache_write.unwrap_or(0),
        cached,
        output: usage.output.unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_study_discovery_cannot_ignore_an_unreadable_subagent_directory() {
        use std::os::unix::fs::symlink;

        let home = tempfile::tempdir().unwrap();
        let dir = home
            .path()
            .join("projects")
            .join(claude_folder("/work"))
            .join("session");
        fs::create_dir_all(&dir).unwrap();
        let end = parse_ms("2020-06-05T00:00:00.000Z").unwrap();
        let mut budget = Budget {
            file_bytes: 4096,
            left: 4096,
        };
        let discover = |budget: &mut Budget| {
            study_files(
                TranscriptKind::Claude,
                "/work",
                home.path().to_str().unwrap(),
                end,
                end,
                budget,
            )
        };
        for target in ["subagents", "missing"] {
            symlink(target, dir.join("subagents")).unwrap();
            assert!(discover(&mut budget).is_none(), "{target}");
            fs::remove_file(dir.join("subagents")).unwrap();
            assert_eq!(discover(&mut budget), Some(Vec::new()));
        }
    }

    #[test]
    fn study_discovery_spends_nothing_on_files_known_to_be_later() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions/--work--");
        fs::create_dir_all(&dir).unwrap();
        let end = parse_ms("2020-06-05T00:00:00.000Z").unwrap();
        let line = b"{\"type\":\"session\",\"cwd\":\"/work\"}\n";
        for (name, at, body) in [
            ("before", end, line.as_slice()),
            ("after", end + 1, b"broken\n"),
        ] {
            let file = dir.join(format!("{name}.jsonl"));
            fs::write(&file, body).unwrap();
            File::open(file)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(at as u64))
                .unwrap();
        }
        let mut budget = Budget {
            file_bytes: line.len() as u64,
            left: line.len() as u64 * 2,
        };
        let files = study_files(
            TranscriptKind::Pi,
            "/work",
            home.path().to_str().unwrap(),
            end,
            end,
            &mut budget,
        );
        if dir
            .join("after.jsonl")
            .metadata()
            .unwrap()
            .created()
            .is_err()
        {
            // The later write could be a resumption. Its broken header
            // makes this window incomplete when we cannot rule it out.
            assert!(files.is_none());
            return;
        }
        assert_eq!(
            files.unwrap(),
            [dir.join("before.jsonl")
                .canonicalize()
                .unwrap()
                .to_str()
                .unwrap()]
        );
        assert_eq!(budget.left, 0);
    }

    #[test]
    fn study_discovery_cannot_exclude_a_resumed_transcript_without_a_birth_time() {
        use std::time::{Duration, UNIX_EPOCH};

        assert!(!created_after(None, 100));
        assert!(!created_after(
            Some(UNIX_EPOCH + Duration::from_millis(100)),
            100
        ));
        assert!(created_after(
            Some(UNIX_EPOCH + Duration::from_millis(101)),
            100
        ));
    }

    #[test]
    fn study_discovery_keeps_a_transcript_resumed_after_the_window() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions/--work--");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("resumed.jsonl");
        fs::write(&path, b"{\"type\":\"session\",\"cwd\":\"/work\"}\n").unwrap();
        let file = File::open(&path).unwrap();
        let born = file
            .metadata()
            .unwrap()
            .created()
            .unwrap_or_else(|_| std::time::SystemTime::now());
        let end = born
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        file.set_modified(born + std::time::Duration::from_secs(60))
            .unwrap();
        let found = study_files(
            TranscriptKind::Pi,
            "/work",
            home.path().to_str().unwrap(),
            end,
            end,
            &mut Budget::default(),
        )
        .unwrap();
        assert_eq!(found, [path.canonicalize().unwrap().to_str().unwrap()]);
    }

    #[test]
    fn a_later_codex_directory_cannot_make_an_earlier_study_incomplete() {
        let home = tempfile::tempdir().unwrap();
        let sessions = home.path().join("sessions");
        fs::create_dir(&sessions).unwrap();
        fs::write(sessions.join("2026"), "").unwrap();
        let end = parse_ms("2025-01-01T00:00:00.000Z").unwrap();
        assert_eq!(
            study_files(
                TranscriptKind::Codex,
                "/work",
                home.path().to_str().unwrap(),
                end,
                end,
                &mut Budget::default()
            ),
            Some(vec![])
        );
    }

    #[test]
    fn study_discovery_distinguishes_missing_and_unreadable_session_folders() {
        use std::os::unix::fs::symlink;

        for (kind, path) in [
            (TranscriptKind::Codex, &["sessions", "2026", "11", "30"][..]),
            (TranscriptKind::Pi, &["sessions", "--work--"][..]),
        ] {
            let home = tempfile::tempdir().unwrap();
            let read = || {
                study_files(
                    kind,
                    "/work",
                    home.path().to_str().unwrap(),
                    0,
                    parse_ms("2099-01-01T00:00:00.000Z").unwrap(),
                    &mut Budget::default(),
                )
            };
            assert_eq!(read(), Some(vec![]));
            let mut dir = home.path().to_path_buf();
            for component in path {
                dir.push(component);
                // These fail to list even when the tests run as root.
                fs::write(&dir, "").unwrap();
                assert_eq!(read(), None, "file {dir:?}");
                fs::remove_file(&dir).unwrap();
                symlink("missing", &dir).unwrap();
                assert_eq!(read(), None, "dangling link {dir:?}");
                fs::remove_file(&dir).unwrap();
                fs::create_dir(&dir).unwrap();
                assert_eq!(read(), Some(vec![]));
            }
        }
    }

    #[test]
    fn study_discovery_distinguishes_corrupt_headers_from_foreign_transcripts() {
        for (kind, path, other) in [
            (
                TranscriptKind::Codex,
                "sessions/2026/11/30/rollout-one.jsonl",
                r#"{"type":"session_meta","payload":{"cwd":"/else","source":"cli"}}"#,
            ),
            (
                TranscriptKind::Pi,
                "sessions/--work--/one.jsonl",
                r#"{"type":"session","cwd":"/else"}"#,
            ),
        ] {
            let home = tempfile::tempdir().unwrap();
            let file = home.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let read = || {
                study_files(
                    kind,
                    "/work",
                    home.path().to_str().unwrap(),
                    0,
                    parse_ms("2099-01-01T00:00:00.000Z").unwrap(),
                    &mut Budget::default(),
                )
            };
            fs::write(&file, other).unwrap();
            assert_eq!(read(), Some(vec![]));
            for header in ["broken", "", "{}"] {
                fs::write(&file, format!("{header}\n{other}\n")).unwrap();
                assert_eq!(read(), None, "{path}: {header}");
            }
        }
    }
}
