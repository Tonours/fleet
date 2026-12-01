//! The review watcher's state folder (`mode`, `paused`, `state.json`):
//! its health, and one row per PR by the rule of its own `queue` command
//! (`QUEUE_JQ` in `review-watch-ctl.sh`). Read-only; the folder is team-owned.
//!
//! Times in `state.json` are epoch seconds; rows and `last_tick` carry ms.
//! No row cap is applied here: `review_watch::watcher_rows` applies the display cut.

use super::review_watch::{NUMBER, REPO, read_small};
use serde::Serialize;
use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const STATE_BYTES: usize = 1024 * 1024;
const MODE_BYTES: usize = 16;
const OWNERS_BYTES: usize = 4096;
const STALE_SECONDS: f64 = 900.0;
/// `REVIEW_WATCH_DONE_HOURS` default of the watcher's `done_cutoff`.
const DONE_SECONDS: f64 = 12.0 * 3600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WatchHealth {
    Unavailable,
    Off,
    Paused,
    Unreadable,
    Stale,
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WatchState {
    Queued,
    Starting,
    Running,
    Settling,
    Done,
    Failed,
    /// A `skipped <reason>` decision; the reason is on the row.
    Skipped,
    /// Any other value; the raw text is on the row as `reason`.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchRow {
    pub repo: String,
    pub number: u64,
    pub state: WatchState,
    /// The run's skill (`validator`, `verify-fixes`); none for a decision.
    pub skill: Option<String>,
    pub head: Option<String>,
    pub since: Option<i64>,
    pub closed: Option<i64>,
    pub log: Option<String>,
    /// The skip reason, or the raw text of an unknown state.
    pub reason: Option<String>,
}

/// A run as stored, before the queue rule (`starting` stays `starting`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchRun {
    pub key: String,
    pub repo: String,
    pub number: u64,
    pub skill: String,
    pub head: String,
    pub state: WatchState,
    pub reason: Option<String>,
    pub since: Option<i64>,
    pub closed: Option<i64>,
    pub log: Option<String>,
}

/// A `seen` decision: the watcher's word on a PR at a head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSeen {
    pub repo: String,
    pub number: u64,
    pub head: Option<String>,
    pub decision: String,
    pub at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSnapshot {
    pub health: WatchHealth,
    /// The watcher's cursor (ms): the last tick whose search succeeded.
    pub last_tick: Option<i64>,
    /// One row per PR by the queue rule, sorted by reference.
    pub rows: Vec<WatchRow>,
    /// Entries dropped for missing fields or an invalid reference.
    pub skipped_entries: usize,
    /// Every valid run, in file order.
    pub runs: Vec<WatchRun>,
    /// `skips["ref@head"]` reasons.
    pub skips: BTreeMap<String, String>,
    /// The same skips in file order, as the watcher's `to_entries` lists them.
    skips_in_order: Vec<(String, String)>,
    pub seen: Vec<WatchSeen>,
    pub needs_person: Map<String, Value>,
    /// Keys of `runs` entries dropped for a missing or invalid field.
    pub bad_keys: Vec<String>,
    /// True only when `state.json` itself was read and parsed cleanly, regardless
    /// of whether `paused` or `mode = off` overrides the displayed `health`.
    #[serde(skip)]
    pub state_readable: bool,
}

/// What the runs of a snapshot say about one PR at one head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadRuns {
    /// No run, no set-aside entry: the watcher has nothing at this head.
    Clear,
    /// An entry that names this PR cannot be attributed, or a key cannot be read.
    CannotTell,
    /// A run `queued`, `starting`, `running` or `settling`.
    Active(WatchState),
    /// `skips["<ref>@<head>"]`, with its reason.
    SetAside(String),
    /// A run `failed`; `retry` holds the reference the watcher's `retry`
    /// command is sure to pick, when it is sure to pick this run.
    Failed {
        reference: String,
        retry: bool,
    },
    Done,
}

/// `(repo, number, skill, head)` of a run key built by the watcher:
/// `<ref>|validator|<head>` or `<ref>|verify-fixes|<activity>@<head>`.
fn key_parts(key: &str) -> Option<(String, u64, &str, &str)> {
    let mut parts = key.split('|');
    let (reference, skill, tail) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || tail.is_empty() {
        return None;
    }
    let (repo, number) = parse_ref(reference)?;
    let head = match skill {
        "validator" => tail,
        "verify-fixes" => tail.rsplit_once('@')?.1,
        _ => return None,
    };
    (!head.is_empty()).then_some((repo, number, skill, head))
}

impl WatchSnapshot {
    /// Every entry of `runs`, attributed by its key, for `repo#number` at
    /// `head` (`repo` in lower case). The display rule is not used: it picks
    /// one row per PR and can hide a run of this head.
    pub fn head_runs(&self, repo: &str, number: u64, head: &str) -> HeadRuns {
        let names = |other: &str, n: u64| other.eq_ignore_ascii_case(repo) && n == number;
        for key in &self.bad_keys {
            match key_parts(key) {
                Some((other, n, ..)) if !names(&other, n) => {}
                _ => return HeadRuns::CannotTell,
            }
        }
        let mut here = Vec::new();
        for run in &self.runs {
            let Some((key_repo, key_number, skill, key_head)) = key_parts(&run.key) else {
                return HeadRuns::CannotTell;
            };
            if !names(&key_repo, key_number) && !names(&run.repo, run.number) {
                continue;
            }
            let consistent = names(&key_repo, key_number)
                && names(&run.repo, run.number)
                && run.skill == skill
                && run.head == key_head
                && !matches!(run.state, WatchState::Unknown | WatchState::Skipped);
            if !consistent {
                return HeadRuns::CannotTell;
            }
            here.push(run);
        }
        if let Some(run) = here.iter().find(|run| {
            run.head == head
                && matches!(
                    run.state,
                    WatchState::Queued
                        | WatchState::Starting
                        | WatchState::Running
                        | WatchState::Settling
                )
        }) {
            return HeadRuns::Active(run.state);
        }
        if let Some(reason) = self
            .skips
            .iter()
            .find(|(key, _)| {
                key.rsplit_once('@').is_some_and(|(reference, skipped)| {
                    skipped == head
                        && parse_ref(reference).is_some_and(|(other, n)| names(&other, n))
                })
            })
            .map(|(_, reason)| reason.clone())
        {
            return HeadRuns::SetAside(reason);
        }
        let failed: Vec<&WatchRun> = here
            .iter()
            .copied()
            .filter(|run| run.state == WatchState::Failed)
            .collect();
        if let Some(mine) = failed
            .iter()
            .copied()
            .filter(|run| run.head == head)
            .max_by_key(|run| run.since)
        {
            // The watcher retries `max_by(.since)` over the failed runs of the
            // ref, whatever their head: sure only when every `since` is valid
            // and this run is strictly the latest.
            let sure = failed.iter().all(|run| {
                run.since.is_some() && (std::ptr::eq(*run, mine) || run.since < mine.since)
            });
            return HeadRuns::Failed {
                reference: format!("{}#{}", mine.repo, mine.number),
                retry: sure,
            };
        }
        if here
            .iter()
            .any(|run| run.head == head && run.state == WatchState::Done)
        {
            return HeadRuns::Done;
        }
        HeadRuns::Clear
    }

    /// `Some(date)` (UTC, `YYYY-MM-DD`, when the mark is a time) when the
    /// watcher reached its verification cap on `repo#number`.
    pub fn capped(&self, repo: &str, number: u64) -> Option<Option<String>> {
        self.needs_person.iter().find_map(|(key, value)| {
            let (other, n) = parse_ref(key)?;
            (other.eq_ignore_ascii_case(repo) && n == number).then(|| {
                value.as_f64().map(|seconds| {
                    crate::time::iso_string((seconds * 1000.0) as i64)[..10].to_string()
                })
            })
        })
    }

    /// The watcher's last decision for `repo#number`, if it recorded one.
    pub fn decision(&self, repo: &str, number: u64) -> Option<&str> {
        self.seen
            .iter()
            .find(|seen| seen.repo.eq_ignore_ascii_case(repo) && seen.number == number)
            .map(|seen| seen.decision.as_str())
    }

    /// Owner logins (lower case) the watcher watches: the `owners` file of
    /// `dir`, as `watched_owners` of its tick; empty when the file is missing or empty.
    pub fn owners(dir: &Path) -> Option<Vec<String>> {
        match read_small(&dir.join("owners"), OWNERS_BYTES) {
            Err(error) if error.missing => Some(Vec::new()),
            Err(_) => None,
            Ok(file) if file.cut => None,
            Ok(file) if file.text.is_empty() => Some(Vec::new()),
            Ok(file) => Some(
                file.text
                    .lines()
                    .map(|line| {
                        line.chars()
                            .filter(|c| !c.is_whitespace())
                            .collect::<String>()
                            .to_lowercase()
                    })
                    .filter(|line| !line.is_empty())
                    .collect(),
            ),
        }
    }
}

impl WatchSnapshot {
    pub(crate) fn empty(health: WatchHealth) -> Self {
        Self {
            health,
            last_tick: None,
            rows: Vec::new(),
            skipped_entries: 0,
            runs: Vec::new(),
            skips: BTreeMap::new(),
            skips_in_order: Vec::new(),
            seen: Vec::new(),
            needs_person: Map::new(),
            bad_keys: Vec::new(),
            state_readable: false,
        }
    }
}

/// A row of the queue rule before it is typed; `state` is the jq string.
struct Item {
    reference: String,
    skill: Option<String>,
    head: Option<String>,
    since: Option<f64>,
    closed: Option<f64>,
    ended: Option<f64>,
    log: Option<String>,
    state: String,
    solo: bool,
}

fn seconds(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn millis(seconds: Option<f64>) -> Option<i64> {
    seconds.map(|n| (n * 1000.0).floor() as i64)
}

fn text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

/// `owner/repo#12` with the existing repo and number patterns.
fn parse_ref(reference: &str) -> Option<(String, u64)> {
    let (repo, number) = reference.rsplit_once('#')?;
    (REPO.is_match(repo)
        && !repo.split('/').any(|part| part == "." || part == "..")
        && NUMBER.is_match(number))
    .then(|| number.parse().ok().map(|n| (repo.to_string(), n)))
    .flatten()
}

/// jq order for the keys used here: null below any number.
fn compare(left: Option<f64>, right: Option<f64>) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
    }
}

/// jq `max_by(.since)`: the last of the maximal elements.
fn latest<'a>(items: impl Iterator<Item = &'a Item>) -> Option<&'a Item> {
    items.fold(None, |best: Option<&Item>, item| match best {
        Some(b) if compare(item.since, b.since) == Ordering::Less => Some(b),
        _ => Some(item),
    })
}

fn typed(state: &str) -> (WatchState, Option<String>) {
    match state {
        "queued" => (WatchState::Queued, None),
        "starting" => (WatchState::Starting, None),
        "running" => (WatchState::Running, None),
        "settling" => (WatchState::Settling, None),
        "done" => (WatchState::Done, None),
        "failed" => (WatchState::Failed, None),
        other => match other.strip_prefix("skipped ") {
            Some(reason) => (WatchState::Skipped, Some(reason.to_string())),
            None => (WatchState::Unknown, Some(other.to_string())),
        },
    }
}

fn object_of<'a>(
    root: &'a Map<String, Value>,
    name: &str,
) -> Result<Option<&'a Map<String, Value>>, ()> {
    match root.get(name) {
        None => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(()),
    }
}

/// The queue rule over the three lists, then the `done` cutoff, sorted by ref.
fn queue(items: Vec<Item>, cutoff: f64) -> Vec<WatchRow> {
    let mut sorted = items;
    sorted.sort_by(|a, b| a.reference.cmp(&b.reference));
    let mut rows = Vec::new();
    let mut start = 0;
    while start < sorted.len() {
        let end = sorted[start..]
            .iter()
            .position(|item| item.reference != sorted[start].reference)
            .map_or(sorted.len(), |offset| start + offset);
        let group = &sorted[start..end];
        start = end;
        let picked = if group.iter().any(|item| item.solo) {
            let running = group.iter().filter(|item| item.state == "running");
            latest(running).or_else(|| group.iter().find(|item| item.solo))
        } else {
            latest(group.iter())
        };
        let Some(item) = picked else { continue };
        if item.state == "done" && item.ended.unwrap_or(0.0) < cutoff {
            continue;
        }
        let Some((repo, number)) = parse_ref(&item.reference) else {
            continue;
        };
        let (state, reason) = typed(&item.state);
        rows.push(WatchRow {
            repo,
            number,
            state,
            skill: item.skill.clone(),
            head: item.head.clone(),
            since: millis(item.since),
            closed: millis(item.closed),
            log: item.log.clone(),
            reason,
        });
    }
    rows
}

fn parse(root: &Map<String, Value>, cutoff: f64) -> Result<WatchSnapshot, ()> {
    let Some(runs) = object_of(root, "runs")? else {
        return Err(());
    };
    let cursor = seconds(root.get("cursor")).ok_or(())?;
    let skips = object_of(root, "skips")?;
    let seen = object_of(root, "seen")?;
    let needs_person = object_of(root, "needs_person")?;

    let mut snapshot = WatchSnapshot::empty(WatchHealth::Ok);
    snapshot.last_tick = millis(Some(cursor));
    snapshot.needs_person = needs_person.cloned().unwrap_or_default();
    snapshot.skips_in_order = skips
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
        .collect();
    snapshot.skips = snapshot.skips_in_order.iter().cloned().collect();

    let mut runs_list = Vec::new();
    let mut keys = HashSet::new();
    for (key, value) in runs {
        let fields = (|| {
            let run = value.as_object()?;
            let reference = text(run.get("ref"))?;
            let (repo, number) = parse_ref(&reference)?;
            Some((
                run,
                reference,
                repo,
                number,
                text(run.get("skill"))?,
                text(run.get("head"))?,
                text(run.get("state"))?,
            ))
        })();
        let Some((run, reference, repo, number, skill, head, state)) = fields else {
            snapshot.skipped_entries += 1;
            snapshot.bad_keys.push(key.clone());
            continue;
        };
        let since = seconds(run.get("since"));
        let closed = seconds(run.get("closed"));
        let log = text(run.get("log"));
        let skip = snapshot.skips.get(&format!("{reference}@{head}"));
        let shown = match (state.as_str(), skip) {
            ("starting", _) => "running".to_string(),
            ("queued" | "settling" | "failed", Some(reason)) => format!("skipped {reason}"),
            _ => state.clone(),
        };
        keys.insert(format!("{reference}@{head}"));
        let (kind, reason) = typed(&state);
        snapshot.runs.push(WatchRun {
            key: key.clone(),
            repo,
            number,
            skill: skill.clone(),
            head: head.clone(),
            state: kind,
            reason,
            since: millis(since),
            closed: millis(closed),
            log: log.clone(),
        });
        runs_list.push(Item {
            reference,
            skill: Some(skill),
            head: Some(head),
            since,
            closed,
            ended: closed.or(since),
            log,
            state: shown,
            solo: false,
        });
    }

    let mut solo_list = Vec::new();
    for (key, reason) in &snapshot.skips_in_order {
        if keys.contains(key) {
            continue;
        }
        let reference = key.rsplit_once('@').map_or(key.as_str(), |(r, _)| r);
        let head = key.rsplit_once('@').map_or(key.as_str(), |(_, h)| h);
        if parse_ref(reference).is_none() {
            snapshot.skipped_entries += 1;
            continue;
        }
        solo_list.push(Item {
            reference: reference.to_string(),
            skill: None,
            head: Some(head.to_string()),
            since: None,
            closed: None,
            ended: None,
            log: None,
            state: format!("skipped {reason}"),
            solo: true,
        });
    }

    let mut seen_list = Vec::new();
    for (key, value) in seen.into_iter().flatten() {
        let decision = value.as_object().and_then(|v| text(v.get("decision")));
        let (Some(parsed), Some(decision)) = (parse_ref(key), decision) else {
            snapshot.skipped_entries += 1;
            continue;
        };
        let entry = value.as_object();
        let head = entry.and_then(|v| text(v.get("head")));
        let at = seconds(entry.and_then(|v| v.get("at")));
        snapshot.seen.push(WatchSeen {
            repo: parsed.0,
            number: parsed.1,
            head: head.clone(),
            decision: decision.clone(),
            at: millis(at),
        });
        seen_list.push(Item {
            reference: key.clone(),
            skill: None,
            head,
            since: at,
            closed: None,
            ended: None,
            log: None,
            state: decision,
            solo: false,
        });
    }

    let mut items = solo_list;
    items.extend(runs_list);
    items.extend(seen_list);
    snapshot.rows = queue(items, cutoff);
    Ok(snapshot)
}

fn mode_is_on(dir: &Path) -> bool {
    read_small(&dir.join("mode"), MODE_BYTES)
        .is_ok_and(|mode| matches!(mode.line.as_str(), "auto" | "terminal"))
}

/// Read the review watcher folder `dir` at time `now` (ms since the epoch).
pub fn read(dir: &Path, now: i64) -> WatchSnapshot {
    if !dir.is_dir() {
        return WatchSnapshot::empty(WatchHealth::Unavailable);
    }
    let now_seconds = now as f64 / 1000.0;
    let parsed = read_small(&dir.join("state.json"), STATE_BYTES)
        .ok()
        .filter(|file| !file.cut)
        .and_then(|file| serde_json::from_str::<Value>(&file.text).ok())
        .and_then(|value| match value {
            Value::Object(root) => parse(&root, now_seconds - DONE_SECONDS).ok(),
            _ => None,
        });
    let mut snapshot = match parsed {
        Some(mut parsed) => {
            parsed.state_readable = true;
            parsed
        }
        None => WatchSnapshot::empty(WatchHealth::Unreadable),
    };
    if dir.join("paused").symlink_metadata().is_ok() {
        snapshot.health = WatchHealth::Paused;
    } else if !mode_is_on(dir) {
        snapshot.health = WatchHealth::Off;
    } else if snapshot.health == WatchHealth::Ok
        && snapshot
            .last_tick
            .is_some_and(|tick| now_seconds - tick as f64 / 1000.0 > STALE_SECONDS)
    {
        snapshot.health = WatchHealth::Stale;
    }
    snapshot
}
