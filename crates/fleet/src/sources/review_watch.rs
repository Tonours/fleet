//! Read the review watcher state into the `ReviewWatch` snapshot used by
//! the daemon, board, exchange context and Slack topo.

use super::watcher::{self, WatchHealth, WatchRow, WatchSnapshot, WatchState};
use crate::errno;
use crate::time::{iso_string, parse_ms};
use regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::LazyLock;

const PR_LIMIT: usize = 100;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("valid pattern")
}

pub(crate) static REPO: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$"));
pub(crate) static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[1-9][0-9]{0,9}$"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewState {
    Queued,
    Running,
    Settling,
    Done,
    Failed,
    Skipped,
    Unknown,
}

/// Which watcher a row comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewSource {
    Watcher,
}

/// One watcher's health in the snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatcherHealth {
    pub name: ReviewSource,
    pub health: WatchHealth,
    pub last_tick: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewMode {
    Council,
    Verify,
    DryRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPr {
    pub repo: String,
    pub number: u64,
    pub state: ReviewState,
    pub sha: Option<String>,
    pub mode: Option<ReviewMode>,
    pub attempt: Option<u64>,
    pub exit_code: Option<u64>,
    pub updated_at: Option<String>,
    pub approval_pending: bool,
    pub clean: bool,
    pub too_big: Option<String>,
    pub report: Option<String>,
    pub seen_sha: Option<String>,
    pub seen_at: Option<String>,
    pub source: ReviewSource,
    /// The reason of a `Skipped` state, or the raw text of an `Unknown` one.
    pub reason: Option<String>,
}

/// Serializes as `{dir, off, watched, prs, more, watchers}` or `{dir, error}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ReviewWatch {
    Watching {
        dir: String,
        off: bool,
        watched: usize,
        prs: Vec<ReviewPr>,
        more: usize,
        watchers: Vec<WatcherHealth>,
        #[serde(skip)]
        readable: bool,
    },
    Failed {
        dir: String,
        error: String,
    },
}

impl ReviewWatch {
    /// True only when the configured watcher's `state.json` was read and parsed
    /// cleanly (independent of whether `paused` or `mode = off` overrides display
    /// health), so source freshness does not advance through read failures.
    pub fn is_readable(&self) -> bool {
        matches!(self, Self::Watching { readable: true, .. })
    }
}

pub(crate) struct Small {
    pub(crate) text: String,
    pub(crate) line: String,
    pub(crate) cut: bool,
}

pub(crate) struct Unreadable {
    pub(crate) missing: bool,
    pub(crate) reason: String,
}

fn is_missing(reason: &str) -> bool {
    matches!(reason, "ENOENT" | "ELOOP" | "ENOTDIR")
}

fn unreadable(error: &io::Error) -> Unreadable {
    let reason = errno::code_name(error).map_or_else(|| error.to_string(), str::to_string);
    Unreadable {
        missing: is_missing(&reason),
        reason,
    }
}

/// `trimEnd()` of the first line of `text`.
fn first_line_of(text: &str) -> String {
    let line = text.split('\n').next().unwrap_or("");
    line.trim_end_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .to_string()
}

fn mtime_ms(metadata: &fs::Metadata) -> f64 {
    metadata.mtime() as f64 * 1000.0 + metadata.mtime_nsec() as f64 / 1e6
}

pub(crate) fn read_small(path: &Path, limit: usize) -> Result<Small, Unreadable> {
    let (buffer, _mtime_ms, cut) = read_small_bytes(path, limit)?;
    let text = String::from_utf8_lossy(&buffer).into_owned();
    Ok(Small {
        line: first_line_of(&text),
        text,
        cut,
    })
}

pub(crate) fn read_small_bytes(
    path: &Path,
    limit: usize,
) -> Result<(Vec<u8>, f64, bool), Unreadable> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| unreadable(&error))?;
    let metadata = file.metadata().map_err(|error| unreadable(&error))?;
    if !metadata.is_file() {
        return Err(Unreadable {
            missing: true,
            reason: "not a regular file".to_string(),
        });
    }
    let mut buffer = vec![0u8; limit];
    let read = file
        .read_at(&mut buffer, 0)
        .map_err(|error| unreadable(&error))?;
    buffer.truncate(read);
    Ok((buffer, mtime_ms(&metadata), metadata.len() > limit as u64))
}

pub(crate) fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// A reference without its case: GitHub names are case-insensitive.
fn normalised(repo: &str, number: u64) -> (String, u64) {
    (repo.to_ascii_lowercase(), number)
}

/// The decision with which the review watcher says a PR is the owner's.
const WATCHER_OWN: &str = "skipped own pull request";

fn watcher_pr(row: WatchRow) -> ReviewPr {
    let state = match row.state {
        WatchState::Queued => ReviewState::Queued,
        WatchState::Starting | WatchState::Running => ReviewState::Running,
        WatchState::Settling => ReviewState::Settling,
        WatchState::Done => ReviewState::Done,
        WatchState::Failed => ReviewState::Failed,
        WatchState::Skipped => ReviewState::Skipped,
        WatchState::Unknown => ReviewState::Unknown,
    };
    ReviewPr {
        repo: row.repo,
        number: row.number,
        state,
        sha: row.head,
        mode: None,
        attempt: None,
        exit_code: None,
        updated_at: row.since.map(iso_string),
        approval_pending: false,
        clean: false,
        too_big: None,
        report: None,
        seen_sha: None,
        seen_at: None,
        source: ReviewSource::Watcher,
        reason: row.reason,
    }
}

/// When the row last changed, for the cut.
fn recency(pr: &ReviewPr) -> Option<i64> {
    pr.updated_at
        .as_deref()
        .or(pr.seen_at.as_deref())
        .and_then(parse_ms)
}

/// Filter, deduplicate and cut the review watcher's rows to [`PR_LIMIT`]:
/// own PRs decided `skipped own pull request` are omitted, case-colliding refs
/// keep the most recent row, and rows past [`PR_LIMIT`] drop the oldest.
pub fn watcher_rows(snapshot: &WatchSnapshot) -> (Vec<ReviewPr>, usize) {
    let own: HashSet<(String, u64)> = snapshot
        .seen
        .iter()
        .filter(|seen| seen.decision == WATCHER_OWN)
        .map(|seen| normalised(&seen.repo, seen.number))
        .collect();
    let mut rows: HashMap<(String, u64), ReviewPr> = HashMap::new();
    for row in &snapshot.rows {
        let key = normalised(&row.repo, row.number);
        if own.contains(&key) {
            continue;
        }
        let pr = watcher_pr(row.clone());
        if rows
            .get(&key)
            .is_some_and(|kept| recency(kept) > recency(&pr))
        {
            continue;
        }
        rows.insert(key, pr);
    }
    let mut sorted: Vec<_> = rows.into_iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut prs: Vec<ReviewPr> = sorted.into_iter().map(|(_, pr)| pr).collect();

    let more = prs.len().saturating_sub(PR_LIMIT);
    if more > 0 {
        let mut order: Vec<usize> = (0..prs.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(recency(&prs[index])));
        let mut kept: Vec<usize> = order.into_iter().take(PR_LIMIT).collect();
        kept.sort_unstable();
        let mut slots: Vec<Option<ReviewPr>> = prs.into_iter().map(Some).collect();
        prs = kept
            .into_iter()
            .filter_map(|index| slots[index].take())
            .collect();
    }
    (prs, more)
}

/// Read the review watcher folder at time `now` (ms since the epoch); `None`
/// when unconfigured.
pub fn read_watchers(dir: Option<&str>, now: i64) -> Option<ReviewWatch> {
    read_watchers_in_orgs(dir, now, &[])
}

pub fn read_watchers_in_orgs(dir: Option<&str>, now: i64, orgs: &[String]) -> Option<ReviewWatch> {
    let dir = dir?;
    let mut snapshot = watcher::read(Path::new(dir), now);
    snapshot
        .rows
        .retain(|row| crate::config::in_orgs(orgs, &row.repo));
    let watchers = vec![WatcherHealth {
        name: ReviewSource::Watcher,
        health: snapshot.health,
        last_tick: snapshot.last_tick,
    }];
    let (prs, more) = watcher_rows(&snapshot);
    Some(ReviewWatch::Watching {
        dir: dir.to_string(),
        off: false,
        watched: prs.len() + more,
        more,
        prs,
        watchers,
        readable: snapshot.state_readable,
    })
}
