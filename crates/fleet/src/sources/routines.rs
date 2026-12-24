//! The run records of scheduled routines (`[sources] routines`): one folder
//! per routine, `routine.json` and `last.json` in it (etabli
//! `docs/routines.md`, record contract v1). Periodic reads are bounded to these records. Selected history lives in its own reader.
//!
//! A run is alive by the kernel's birth second of its process, not by its
//! pid alone; the birth lookup is a parameter so a test gives a pid the
//! birth it chooses.

pub mod history;

use super::review_watch::{exists, read_small, read_small_bytes};
use crate::host::alive::alive;
use crate::peer::native;
use crate::service::manager::Manager;
use crate::service::systemd;
use crate::time::{iso_string, parse_ms};
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io::Cursor;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const ROUTINE_LIMIT: usize = 50;
const MANIFEST_BYTES: usize = 8 * 1024;
const LAST_BYTES: usize = 4 * 1024;
const AGENT_BYTES: usize = 64 * 1024;
const PLIST_DECODE_BYTES: usize = 8 * AGENT_BYTES;
const PLIST_DEPTH: usize = 64;
const SUMMARY_CHARS: usize = 200;
/// Times a changed `running` record is judged again before the sweep gives up.
const RESTARTS: usize = 3;
/// Missed slot times a row carries; the count is the whole number.
const MISSED_TIMES: usize = 8;
/// How far back a missed-slot count looks from now.
const LOOKBACK_DAYS: i32 = 3660;
const NEXT_DAYS: i32 = 8;
/// Slots missed before a routine counts as late.
pub const LATE_AFTER: usize = 2;

static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9-]{1,40}$").expect("valid"));
static LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._-]{1,200}$").expect("valid"));
static RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9A-Za-z:._-]{1,100}$").expect("valid"));
static SIGNAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z0-9]{1,16}$").expect("valid"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RoutineState {
    Running,
    Ok,
    Failed,
    Interrupted,
    Never,
    Off,
    Unwrapped,
    Unreadable,
}

/// One routine. `identity` is the latest run's `<run>:<state>` with the state
/// Fleet derives (`running`, `ok`, `failed`, `interrupted`), whatever the
/// overlay state (`off`, `unwrapped`) says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineRow {
    pub name: String,
    pub label: Option<String>,
    pub timezone: Option<String>,
    pub slots: Vec<Slot>,
    pub description: Option<String>,
    /// `adopt`, `install` or `native`.
    pub source: Option<String>,
    pub state: RoutineState,
    /// Why the row is `unreadable`.
    pub reason: Option<String>,
    pub run: Option<String>,
    pub identity: Option<String>,
    pub started: Option<String>,
    pub ended: Option<String>,
    pub exit: Option<i64>,
    pub signal: Option<String>,
    pub summary: Option<String>,
    pub next: Option<String>,
    /// Slots past and later than the reference, whole count.
    pub missed: usize,
    /// The first of them, in time order.
    pub missed_at: Vec<String>,
    /// `Some` for `adopt` and `install` only: the plist still names the wrapper.
    pub wrapped: Option<bool>,
    /// The manifest's zone is not Fleet's: no slot is computed.
    pub schedule_unknown: bool,
    pub off: bool,
    /// Two slots missed (never with `off` or an unknown schedule).
    pub late: bool,
    /// Needs the owner: failed, interrupted, unreadable, unwrapped or late.
    pub attention: bool,
    /// `false` when the record kept changing: the row is the previous sweep's.
    pub settled: bool,
}

/// Serializes as `{dir, rows, more}` or `{dir, error}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Routines {
    Reading {
        dir: String,
        rows: Vec<RoutineRow>,
        more: usize,
    },
    Failed {
        dir: String,
        error: String,
    },
}

pub struct Reading<'a> {
    pub dir: &'a str,
    /// Fleet's `timezone`, the zone slots are computed in.
    pub timezone: &'a str,
    /// Where `<label>.plist` or `<label>.service` is looked for: the launchd
    /// agents or the systemd user units of the host.
    pub agents: &'a Path,
    /// Kernel birth second of a pid; none when no such process exists.
    pub births: &'a dyn Fn(i64) -> Option<i64>,
}

/// The kernel's birth second of `pid`, as `ps -o lstart=` rounds it down.
pub fn kernel_birth(pid: i64) -> Option<i64> {
    let pid = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    if !alive(i64::from(pid)) {
        return None;
    }
    native::birth_second(pid)
}

pub fn agents_dir() -> PathBuf {
    Manager::host().definitions(&std::env::home_dir().unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Slot {
    pub weekday: Option<i8>,
    pub hour: i8,
    pub minute: i8,
}

struct Manifest {
    description: Option<String>,
    label: String,
    tz: String,
    slots: Vec<Slot>,
    adopted: i64,
    source: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recorded {
    Running,
    Ok,
    Failed,
}

struct Last {
    run: String,
    state: Recorded,
    pid: i64,
    pid_born: String,
    started: i64,
    cmd_pid: Option<i64>,
    cmd_born: Option<String>,
    ended: Option<i64>,
    exit: Option<i64>,
    signal: Option<String>,
    summary: Option<String>,
}

fn field<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.get(key).filter(|value| !value.is_null())
}

fn text<'a>(map: &'a Map<String, Value>, key: &str, pattern: &Regex) -> Result<&'a str, String> {
    field(map, key)
        .and_then(Value::as_str)
        .filter(|text| pattern.is_match(text))
        .ok_or_else(|| format!("{key} is missing or malformed"))
}

fn time_of(map: &Map<String, Value>, key: &str) -> Result<Option<i64>, String> {
    match field(map, key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .and_then(parse_ms)
            .map(Some)
            .ok_or_else(|| format!("{key} is not a time")),
    }
}

fn number_of(map: &Map<String, Value>, key: &str, max: i64) -> Result<Option<i64>, String> {
    match field(map, key) {
        None => Ok(None),
        Some(value) => value
            .as_i64()
            .filter(|number| (0..=max).contains(number))
            .map(Some)
            .ok_or_else(|| format!("{key} is not a number")),
    }
}

fn object_of(source: &str, file: &str, name: &str) -> Result<Map<String, Value>, String> {
    let value: Value = serde_json::from_str(source).map_err(|_| format!("{file} is not JSON"))?;
    let Value::Object(map) = value else {
        return Err(format!("{file} is not an object"));
    };
    if field(&map, "v").and_then(Value::as_i64) != Some(1) {
        return Err(format!("{file} is not record contract v1"));
    }
    if field(&map, "name").and_then(Value::as_str) != Some(name) {
        return Err(format!("{file} names another routine"));
    }
    Ok(map)
}

/// A label holds no `:`, so a report subject built from it reads one way.
fn manifest_of(source: &str, name: &str) -> Result<Manifest, String> {
    let map = object_of(source, "routine.json", name)?;
    let label = text(&map, "label", &LABEL)?.to_string();
    let tz = field(&map, "tz")
        .and_then(Value::as_str)
        .filter(|tz| !tz.is_empty() && tz.len() <= 64)
        .ok_or_else(|| "tz is missing or malformed".to_string())?
        .to_string();
    let source = field(&map, "source")
        .and_then(Value::as_str)
        .filter(|source| matches!(*source, "adopt" | "install" | "native"))
        .ok_or_else(|| "source is missing or malformed".to_string())?
        .to_string();
    let adopted = time_of(&map, "adopted")?.ok_or_else(|| "adopted is missing".to_string())?;
    let entries = field(&map, "slots")
        .and_then(Value::as_array)
        .ok_or_else(|| "slots is missing or malformed".to_string())?;
    let mut slots = Vec::new();
    for entry in entries {
        let entry = entry
            .as_object()
            .ok_or_else(|| "a slot is not an object".to_string())?;
        let weekday = number_of(entry, "weekday", 7)?.map(|day| (day % 7) as i8);
        let hour = number_of(entry, "hour", 23)?.ok_or_else(|| "a slot has no hour".to_string())?;
        let minute =
            number_of(entry, "minute", 59)?.ok_or_else(|| "a slot has no minute".to_string())?;
        slots.push(Slot {
            weekday,
            hour: hour as i8,
            minute: minute as i8,
        });
    }
    let description = field(&map, "description")
        .and_then(Value::as_str)
        .filter(|s| {
            !s.trim().is_empty() && s.chars().count() <= 200 && !s.chars().any(char::is_control)
        })
        .map(String::from);
    Ok(Manifest {
        description,
        label,
        tz,
        slots,
        adopted,
        source,
    })
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// What `LC_ALL=C TZ=UTC ps -o lstart=` prints (`Wed Nov 18 01:21:40 2026`),
/// as epoch seconds; none for anything else.
pub fn parse_born(born: &str) -> Option<i64> {
    let parts: Vec<&str> = born.split_whitespace().collect();
    let [weekday, month, day, clock, year] = parts.as_slice() else {
        return None;
    };
    let month = MONTHS.iter().position(|name| name == month)?;
    let mut clock = clock.split(':');
    let (hour, minute, second) = (clock.next()?, clock.next()?, clock.next()?);
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if clock.next().is_some()
        || year.len() != 4
        || ![day, year, hour, minute, second]
            .iter()
            .all(|text| digits(text))
    {
        return None;
    }
    let date = Date::new(
        year.parse().ok()?,
        i8::try_from(month + 1).ok()?,
        day.parse().ok()?,
    )
    .ok()?;
    let named = WEEKDAYS.get(usize::try_from(date.weekday().to_sunday_zero_offset()).ok()?)?;
    if named != weekday {
        return None;
    }
    let time = Time::new(
        hour.parse().ok()?,
        minute.parse().ok()?,
        second.parse().ok()?,
        0,
    )
    .ok()?;
    date.to_datetime(time)
        .to_zoned(TimeZone::UTC)
        .ok()
        .map(|zoned| zoned.timestamp().as_second())
}

fn last_of(source: &str, name: &str) -> Result<Last, String> {
    let map = object_of(source, "last.json", name)?;
    let state = match field(&map, "state").and_then(Value::as_str) {
        Some("running") => Recorded::Running,
        Some("ok") => Recorded::Ok,
        Some("failed") => Recorded::Failed,
        _ => return Err("state is missing or malformed".into()),
    };
    let pid =
        number_of(&map, "pid", i64::from(i32::MAX))?.ok_or_else(|| "pid is missing".to_string())?;
    let born = |key: &str| -> Result<Option<String>, String> {
        match field(&map, key) {
            None => Ok(None),
            Some(value) => value
                .as_str()
                .filter(|text| text.len() <= 64)
                .map(|text| Some(text.to_string()))
                .ok_or_else(|| format!("{key} is malformed")),
        }
    };
    let ended = time_of(&map, "ended")?;
    if state != Recorded::Running && ended.is_none() {
        return Err("an ended run has no ended time".into());
    }
    let signal = match field(&map, "signal") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .filter(|signal| SIGNAL.is_match(signal))
                .ok_or_else(|| "signal is malformed".to_string())?
                .to_string(),
        ),
    };
    let summary = match field(&map, "summary") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .ok_or_else(|| "summary is malformed".to_string())?
                .chars()
                .take(SUMMARY_CHARS)
                .collect::<String>(),
        ),
    };
    Ok(Last {
        run: text(&map, "run", &RUN)?.to_string(),
        state,
        pid,
        pid_born: born("pid_born")?.unwrap_or_default(),
        started: time_of(&map, "started")?.ok_or_else(|| "started is missing".to_string())?,
        cmd_pid: number_of(&map, "cmd_pid", i64::from(i32::MAX))?,
        cmd_born: born("cmd_born")?,
        ended,
        exit: number_of(&map, "exit", 255)?,
        signal,
        summary,
    })
}

/// Linux counts a birth from a boot time that follows the wall clock, so two
/// readings of one process can be a second or two apart.
const BIRTH_SLACK_S: RangeInclusive<u64> = 0..=if cfg!(target_os = "linux") { 2 } else { 0 };

/// A process is the recorded one when it exists and was born the recorded second.
fn born_as(reading: &Reading, pid: i64, born: &str) -> bool {
    parse_born(born)
        .zip((reading.births)(pid))
        .is_some_and(|(want, birth)| BIRTH_SLACK_S.contains(&birth.abs_diff(want)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunState {
    Running,
    Ok,
    Failed,
    Interrupted,
}

impl RunState {
    fn as_str(self) -> &'static str {
        match self {
            RunState::Running => "running",
            RunState::Ok => "ok",
            RunState::Failed => "failed",
            RunState::Interrupted => "interrupted",
        }
    }
}

enum Judged {
    Settled(Last, RunState),
    Unsettled(Last),
    Unreadable(String),
}

fn last_text(path: &Path) -> Result<String, String> {
    match read_small(path, LAST_BYTES) {
        Ok(small) if small.cut => Err("last.json is over 4 KiB".into()),
        Ok(small) => Ok(small.text),
        Err(error) => Err(format!("cannot read last.json: {}", error.reason)),
    }
}

/// `interrupted` needs the wrapper and the command gone and a record that did
/// not change meanwhile: a run can end between the read and the look at the
/// processes. A changed record is judged from the start, three times at most.
fn judge(reading: &Reading, path: &Path, name: &str, first: String) -> Judged {
    let mut source = first;
    let mut restarts = 0;
    loop {
        let last = match last_of(&source, name) {
            Ok(last) => last,
            Err(reason) => return Judged::Unreadable(reason),
        };
        match last.state {
            Recorded::Ok => return Judged::Settled(last, RunState::Ok),
            Recorded::Failed => return Judged::Settled(last, RunState::Failed),
            Recorded::Running => {}
        }
        let wrapper = born_as(reading, last.pid, &last.pid_born);
        let command = last
            .cmd_pid
            .zip(last.cmd_born.as_deref())
            .is_some_and(|(pid, born)| born_as(reading, pid, born));
        if wrapper || command {
            return Judged::Settled(last, RunState::Running);
        }
        match last_text(path) {
            Ok(again) if again == source => {
                return Judged::Settled(last, RunState::Interrupted);
            }
            Ok(again) if restarts < RESTARTS => {
                restarts += 1;
                source = again;
            }
            Ok(_) | Err(_) => return Judged::Unsettled(last),
        }
    }
}

fn names_wrapper(bytes: &[u8], name: &str) -> bool {
    use plist::stream::{Event, Reader};

    let mut decoded_bytes = 0;
    let mut depth = 0usize;
    let mut over_budget = false;
    let events = Reader::new(Cursor::new(bytes)).take_while(|event| {
        decoded_bytes += 32;
        match event {
            Ok(Event::String(text)) => decoded_bytes += text.len(),
            Ok(Event::Data(data)) => decoded_bytes += data.len(),
            Ok(Event::StartDictionary(_) | Event::StartArray(_)) => depth += 1,
            Ok(Event::EndCollection) => depth = depth.saturating_sub(1),
            _ => {}
        }
        over_budget = decoded_bytes > PLIST_DECODE_BYTES || depth > PLIST_DEPTH;
        !over_budget
    });
    let Ok(plist) = plist::Value::from_events(events) else {
        return false;
    };
    if over_budget {
        return false;
    }
    let Some(arguments) = plist
        .as_dictionary()
        .and_then(|dict| dict.get("ProgramArguments"))
        .and_then(plist::Value::as_array)
        .and_then(|values| {
            values
                .iter()
                .map(plist::Value::as_string)
                .collect::<Option<Vec<_>>>()
        })
    else {
        return false;
    };
    runs_wrapper(&arguments, name)
}

fn runs_wrapper(command: &[&str], name: &str) -> bool {
    matches!(
        command,
        [bash, script, "run", routine, "--", ..]
            if (*bash == "/bin/bash" || cfg!(target_os = "linux") && *bash == "/usr/bin/bash")
                && script.ends_with("/routine.sh")
                && *routine == name
    )
}

fn unit_names_wrapper(bytes: &[u8], name: &str) -> bool {
    systemd::commands(&String::from_utf8_lossy(bytes))
        .iter()
        .any(|command| {
            let command: Vec<&str> = command.iter().map(String::as_str).collect();
            runs_wrapper(&command, name)
        })
}

fn wrapped(reading: &Reading, manifest: &Manifest, name: &str) -> Option<bool> {
    if manifest.source == "native" {
        return None;
    }
    let file = |extension: &str| {
        reading
            .agents
            .join(format!("{}.{extension}", manifest.label))
    };
    let unit = file("service");
    let (file, names): (_, fn(&[u8], &str) -> bool) = if cfg!(target_os = "linux") && unit.exists()
    {
        (unit, unit_names_wrapper)
    } else {
        (file("plist"), names_wrapper)
    };
    Some(
        read_small_bytes(&file, AGENT_BYTES)
            .is_ok_and(|(bytes, _, cut)| !cut && names(&bytes, name)),
    )
}

struct Schedule {
    next: Option<i64>,
    missed: usize,
    missed_at: Vec<i64>,
}

/// A time the zone skips moves to just after the gap; one it repeats counts
/// at its first passage.
fn slot_times(slots: &[Slot], date: Date, zone: &TimeZone) -> BTreeSet<i64> {
    let weekday = date.weekday().to_sunday_zero_offset();
    slots
        .iter()
        .filter(|slot| slot.weekday.is_none_or(|day| day == weekday))
        .filter_map(|slot| {
            date.at(slot.hour, slot.minute, 0, 0)
                .to_zoned(zone.clone())
                .ok()
        })
        .map(|zoned| zoned.timestamp().as_millisecond())
        .collect()
}

/// The slots in Fleet's zone: each local date and time counts once, whether
/// a daily and a weekly entry, or `Weekday` 0 and 7, name it. Missed ones are
/// past and later than the reference.
fn schedule(slots: &[Slot], zone: &TimeZone, reference: i64, now: i64) -> Schedule {
    let day_of = |ms: i64| {
        Timestamp::from_millisecond(ms)
            .ok()
            .map(|timestamp| timestamp.to_zoned(zone.clone()).date())
    };
    let (Some(today), Some(from)) = (day_of(now), day_of(reference.min(now))) else {
        return Schedule {
            next: None,
            missed: 0,
            missed_at: Vec::new(),
        };
    };
    let first = from.max(today.checked_sub(LOOKBACK_DAYS.days()).unwrap_or(today));
    let mut missed = BTreeSet::new();
    let mut day = first;
    while day <= today {
        missed.extend(
            slot_times(slots, day, zone)
                .into_iter()
                .filter(|time| *time > reference && *time <= now),
        );
        let Ok(tomorrow) = day.tomorrow() else { break };
        day = tomorrow;
    }
    let mut next = None;
    let mut day = today;
    for _ in 0..NEXT_DAYS {
        next = slot_times(slots, day, zone)
            .into_iter()
            .find(|time| *time > now);
        let Ok(tomorrow) = day.tomorrow() else { break };
        if next.is_some() {
            break;
        }
        day = tomorrow;
    }
    Schedule {
        next,
        missed: missed.len(),
        missed_at: missed.into_iter().take(MISSED_TIMES).collect(),
    }
}

fn unreadable_row(name: &str, reason: String) -> RoutineRow {
    RoutineRow {
        name: name.to_string(),
        label: None,
        timezone: None,
        slots: Vec::new(),
        description: None,
        source: None,
        state: RoutineState::Unreadable,
        reason: Some(reason),
        run: None,
        identity: None,
        started: None,
        ended: None,
        exit: None,
        signal: None,
        summary: None,
        next: None,
        missed: 0,
        missed_at: Vec::new(),
        wrapped: None,
        schedule_unknown: false,
        off: false,
        late: false,
        attention: true,
        settled: true,
    }
}

/// A routine whose record keeps changing keeps the previous sweep's row,
/// marked unsettled, so the incident rule skips it for this sweep.
fn row_of(
    reading: &Reading,
    root: &Path,
    name: &str,
    manifest_source: &str,
    previous: &[RoutineRow],
    now: i64,
) -> RoutineRow {
    let folder = root.join(name);
    let manifest = match manifest_of(manifest_source, name) {
        Ok(manifest) => manifest,
        Err(reason) => return unreadable_row(name, reason),
    };
    let off = exists(&folder.join("off")) || exists(&root.join("off"));
    let last_path = folder.join("last.json");
    let judged = match read_small(&last_path, LAST_BYTES) {
        Err(error) if error.reason == "ENOENT" => None,
        Err(error) => {
            return unreadable_row(name, format!("cannot read last.json: {}", error.reason));
        }
        Ok(small) if small.cut => {
            return unreadable_row(name, "last.json is over 4 KiB".into());
        }
        Ok(small) => Some(judge(reading, &last_path, name, small.text)),
    };
    let mut settled = true;
    let (last, run_state) = match judged {
        None => (None, None),
        Some(Judged::Unreadable(reason)) => return unreadable_row(name, reason),
        Some(Judged::Unsettled(last)) => {
            if let Some(kept) = previous.iter().find(|row| row.name == name) {
                return RoutineRow {
                    settled: false,
                    ..kept.clone()
                };
            }
            settled = false;
            (Some(last), Some(RunState::Running))
        }
        Some(Judged::Settled(last, state)) => (Some(last), Some(state)),
    };
    let wrapped = wrapped(reading, &manifest, name);
    let reference = last.as_ref().map_or(manifest.adopted, |last| {
        manifest.adopted.max(last.ended.unwrap_or(last.started))
    });
    let zone = (manifest.tz == reading.timezone)
        .then(|| TimeZone::get(reading.timezone).ok())
        .flatten();
    let schedule_unknown = zone.is_none();
    let plan = zone
        .filter(|_| !off)
        .map(|zone| schedule(&manifest.slots, &zone, reference, now));
    let (next, missed, missed_at) = plan.map_or((None, 0, Vec::new()), |plan| {
        (plan.next, plan.missed, plan.missed_at)
    });
    let state = match run_state {
        Some(RunState::Running) => RoutineState::Running,
        _ if wrapped == Some(false) => RoutineState::Unwrapped,
        _ if off => RoutineState::Off,
        None => RoutineState::Never,
        Some(RunState::Ok) => RoutineState::Ok,
        Some(RunState::Failed) => RoutineState::Failed,
        Some(RunState::Interrupted) => RoutineState::Interrupted,
    };
    let late = missed >= LATE_AFTER;
    let attention = late
        || matches!(
            state,
            RoutineState::Failed
                | RoutineState::Interrupted
                | RoutineState::Unreadable
                | RoutineState::Unwrapped
        );
    RoutineRow {
        name: name.to_string(),
        label: Some(manifest.label),
        timezone: Some(manifest.tz),
        slots: manifest.slots,
        description: manifest.description,
        source: Some(manifest.source),
        state,
        reason: None,
        run: last.as_ref().map(|last| last.run.clone()),
        identity: last
            .as_ref()
            .zip(run_state)
            .map(|(last, state)| format!("{}:{}", last.run, state.as_str())),
        started: last.as_ref().map(|last| iso_string(last.started)),
        ended: last.as_ref().and_then(|last| last.ended).map(iso_string),
        exit: last.as_ref().and_then(|last| last.exit),
        signal: last.as_ref().and_then(|last| last.signal.clone()),
        summary: last.as_ref().and_then(|last| last.summary.clone()),
        next: next.map(iso_string),
        missed,
        missed_at: missed_at.into_iter().map(iso_string).collect(),
        wrapped,
        schedule_unknown,
        off,
        late,
        attention,
        settled,
    }
}

pub(crate) fn valid_name(name: &str) -> bool {
    NAME.is_match(name)
}

/// An explicit selection can inspect a registration outside the periodic board's first page.
pub(crate) fn selected(
    reading: &Reading,
    name: &str,
    previous: &[RoutineRow],
    now: i64,
) -> Result<RoutineRow, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    if !valid_name(name) {
        return Err("Invalid routine name.".into());
    }
    let root = Path::new(reading.dir);
    let source = (|| -> std::io::Result<String> {
        let root = fs::File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(root)?;
        let dir = native::open_at(&root, name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        let file = native::open_at(&dir, "routine.json", libc::O_RDONLY | libc::O_NONBLOCK)?;
        if !file.metadata()?.is_file() {
            return Err(std::io::Error::other("Manifest is not a regular file."));
        }
        let mut bytes = Vec::new();
        file.take(MANIFEST_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MANIFEST_BYTES {
            return Err(std::io::Error::other("Manifest exceeds 8 KiB."));
        }
        String::from_utf8(bytes).map_err(std::io::Error::other)
    })()
    .map_err(|err| format!("Cannot read registered routine {name}: {err}"))?;
    Ok(row_of(reading, root, name, &source, previous, now))
}

/// Read the routines folder at time `now` (ms since the epoch). `previous` is
/// the last sweep's rows. Rows come attention first, then by name. A folder
/// without a manifest is no routine: it was released or is being settled.
pub fn read_routines(reading: &Reading, previous: &[RoutineRow], now: i64) -> Routines {
    read_page(reading, previous, now, "")
}

pub(crate) fn read_page(
    reading: &Reading,
    previous: &[RoutineRow],
    now: i64,
    after: &str,
) -> Routines {
    let root = Path::new(reading.dir);
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            let reason =
                crate::errno::code_name(&error).map_or_else(|| error.to_string(), str::to_string);
            return Routines::Failed {
                dir: reading.dir.to_string(),
                error: format!("cannot read {}: {reason}", root.display()),
            };
        }
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| NAME.is_match(name) && name.as_str() > after)
        .collect();
    names.sort();
    let mut rows = Vec::new();
    let mut more = 0;
    for name in &names {
        let manifest = read_small(&root.join(name).join("routine.json"), MANIFEST_BYTES);
        if matches!(&manifest, Err(error) if error.reason == "ENOENT") {
            continue;
        }
        if rows.len() >= ROUTINE_LIMIT {
            more += 1;
            continue;
        }
        rows.push(match manifest {
            Err(error) => {
                unreadable_row(name, format!("cannot read routine.json: {}", error.reason))
            }
            Ok(small) if small.cut => unreadable_row(name, "routine.json is over 8 KiB".into()),
            Ok(small) => row_of(reading, root, name, &small.text, previous, now),
        });
    }
    rows.sort_by_key(|row| !row.attention);
    Routines::Reading {
        dir: reading.dir.to_string(),
        rows,
        more,
    }
}
