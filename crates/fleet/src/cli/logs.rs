//! `fleet logs`: the daemon journal or the daemon log, printed, then followed
//! until interrupted unless `--no-follow`.

use super::run::{Output, UNAVAILABLE_BACKOFF, is_unavailable};
use crate::board::render::clean;
use crate::client::{ClientError, request};
use crate::control::log::{printable, tail_of};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const JOURNAL_EVERY: Duration = Duration::from_secs(1);
/// Above the daemon's 7 s wait for the caller scan, so `unavailable` can arrive.
const JOURNAL_DEADLINE_MS: u64 = 10_000;
const LOG_EVERY: Duration = Duration::from_millis(500);
/// Daemon log lines printed before following.
const LOG_ROWS: usize = 50;

/// What `fleet logs` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Logs {
    /// The journal, with the `timeline` filters it sends.
    Journal(Map<String, Value>),
    /// The daemon log file.
    Daemon,
}

/// Where the journal follow stands: the epoch and `seq` of the last page.
#[derive(Debug, Default)]
pub struct Cursor {
    epoch: Option<String>,
    next: Option<i64>,
}

/// Prints the journal through `timeline` calls, one a second while
/// following. An unreachable daemon is told once, then retried. An
/// `unavailable` reply (the caller is not identified yet) is retried the same
/// way; without `follow` it is asked once more after a short pause.
pub fn journal(
    socket: &Path,
    filter: &Map<String, Value>,
    follow: bool,
    colour: bool,
    output: &mut dyn Output,
) -> i32 {
    let zone = TimeZone::system();
    let mut cursor = Cursor::default();
    let mut told = false;
    let mut retried = false;
    loop {
        let body = json!({ "method": "timeline", "params": params(filter, &cursor) });
        match request(socket, &body, JOURNAL_DEADLINE_MS) {
            Ok(reply) if reply.get("ok") == Some(&Value::Bool(true)) => {
                let page = reply.get("result").unwrap_or(&Value::Null);
                match apply(page, &mut cursor, &zone, colour) {
                    Ok(lines) => lines
                        .iter()
                        .for_each(|line| output.stdout(&format!("{line}\n"))),
                    Err(problem) => {
                        output.stderr(&format!("fleet: {problem}\n"));
                        return 1;
                    }
                }
                told = false;
            }
            Ok(reply) if is_unavailable(&reply) && (follow || !retried) => {
                if follow {
                    if !told {
                        let error = reply.get("error").and_then(Value::as_str).unwrap_or("");
                        output.stderr(&format!("fleet: {error}, retrying\n"));
                        told = true;
                    }
                } else {
                    retried = true;
                    std::thread::sleep(UNAVAILABLE_BACKOFF);
                    continue;
                }
            }
            Ok(reply) => {
                let error = reply.get("error").and_then(Value::as_str).unwrap_or("");
                output.stderr(&format!("fleet: {error}\n"));
                return 1;
            }
            Err(error) if !follow => {
                let next = if error.is_unreachable() {
                    SEE_DAEMON_LOG
                } else {
                    ""
                };
                output.stderr(&format!("fleet: {}{next}\n", no_answer_text(&error)));
                return 1;
            }
            Err(error) => {
                if !told {
                    output.stderr(&format!("fleet: {}, retrying\n", no_answer_text(&error)));
                    told = true;
                }
            }
        }
        if !follow {
            return 0;
        }
        std::thread::sleep(JOURNAL_EVERY);
    }
}

fn no_answer_text(error: &ClientError) -> String {
    match error {
        ClientError::Timeout(reason) => format!("daemon is busy: {reason}"),
        _ => format!("daemon unreachable: {error}"),
    }
}

/// Ends an unreachable daemon's error: its log is a file, read without it.
pub const SEE_DAEMON_LOG: &str = "; the owner can check `fleet logs daemon --no-follow`";

/// The `timeline` params: the filters, then the cursor once a page came.
pub fn params(filter: &Map<String, Value>, cursor: &Cursor) -> Value {
    let mut params = filter.clone();
    if let Some(epoch) = &cursor.epoch {
        params.insert("epoch".to_string(), json!(epoch));
        params.insert("after".to_string(), json!(cursor.next.unwrap_or(0)));
    }
    Value::Object(params)
}

/// The lines one `timeline` page prints, oldest first; the cursor moves only
/// when the whole page is well formed.
pub fn apply(
    page: &Value,
    cursor: &mut Cursor,
    zone: &TimeZone,
    colour: bool,
) -> Result<Vec<String>, String> {
    let bad = || "malformed timeline".to_string();
    let epoch = page["epoch"].as_str().ok_or_else(bad)?;
    let mut lines = Vec::new();
    if page["reset"] == true && cursor.epoch.is_some() {
        lines.push("--- journal reset ---".to_string());
    }
    match page["skipped"].as_i64().unwrap_or(0) {
        0 => {}
        1 => lines.push("... 1 earlier event not shown".to_string()),
        skipped => lines.push(format!("... {skipped} earlier events not shown")),
    }
    for event in page["events"].as_array().ok_or_else(bad)? {
        lines.push(format(event, zone, colour).ok_or_else(bad)?);
    }
    cursor.epoch = Some(epoch.to_string());
    cursor.next = page["next"].as_i64();
    Ok(lines)
}

/// `HH:MM:SS kind name text`, the local time dimmed when `colour`; the name
/// is the thread's slug, else its id, and is left out for a daemon event.
pub fn format(event: &Value, zone: &TimeZone, colour: bool) -> Option<String> {
    let at = event["at"].as_str()?;
    let time = at.parse::<Timestamp>().map_or_else(
        |_| clean(at),
        |at| at.to_zoned(zone.clone()).strftime("%H:%M:%S").to_string(),
    );
    let mut parts = vec![
        if colour {
            format!("\x1b[2m{time}\x1b[0m")
        } else {
            time
        },
        clean(event["kind"].as_str()?),
    ];
    if let Some(name) = event["slug"].as_str().or(event["thread"].as_str()) {
        parts.push(clean(name));
    }
    parts.push(clean(event["text"].as_str()?));
    Some(parts.join(" "))
}

/// Prints the last lines of the daemon log, then its new lines every 500 ms
/// while following. A truncated or replaced file is read again from its
/// start; a missing or unreadable one is told once.
pub fn daemon_log(path: &Path, follow: bool, output: &mut dyn Output) -> i32 {
    let mut log = LogFile::new(path.to_path_buf());
    let mut told = None;
    loop {
        match log.poll() {
            Ok(lines) => {
                lines
                    .iter()
                    .for_each(|line| output.stdout(&format!("{line}\n")));
                told = None;
            }
            Err(error) => {
                let why = if error.kind() == ErrorKind::NotFound {
                    format!("no daemon log at {}", path.display())
                } else {
                    format!("cannot read the daemon log at {}: {error}", path.display())
                };
                if !follow {
                    output.stderr(&format!("fleet: {why}\n"));
                    return 1;
                }
                if told.as_ref() != Some(&why) {
                    output.stderr(&format!("fleet: {why}, waiting\n"));
                    told = Some(why);
                }
            }
        }
        if !follow {
            return 0;
        }
        std::thread::sleep(LOG_EVERY);
    }
}

/// The daemon log as read so far: which file, and up to where.
pub struct LogFile {
    path: PathBuf,
    /// The device and inode read, none before the first read.
    identity: Option<(u64, u64)>,
    offset: u64,
    /// The bytes after the last newline, held until their line ends.
    partial: Vec<u8>,
}

impl LogFile {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            identity: None,
            offset: 0,
            partial: Vec::new(),
        }
    }

    /// The lines to print now: the last [`LOG_ROWS`] on the first read, the
    /// complete new lines after it, every line of a new or truncated file.
    /// The error when the file cannot be read; the file that comes back is then
    /// read from its start, even on a reused inode.
    pub fn poll(&mut self) -> io::Result<Vec<String>> {
        let opened = File::open(&self.path).and_then(|file| {
            let meta = file.metadata()?;
            if meta.is_dir() {
                return Err(io::Error::from_raw_os_error(libc::EISDIR));
            }
            Ok((meta, file))
        });
        let (meta, mut file) = opened.inspect_err(|_| {
            self.offset = 0;
            self.partial.clear();
        })?;
        let identity = (meta.dev(), meta.ino());
        let length = meta.len();
        let Some(known) = self.identity else {
            let lines = tail_of(&mut file, length, LOG_ROWS)?;
            self.identity = Some(identity);
            self.offset = length;
            return Ok(lines);
        };
        if known != identity || length < self.offset {
            self.identity = Some(identity);
            self.offset = 0;
            self.partial.clear();
        }
        if length == self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = std::mem::take(&mut self.partial);
        let read = file.take(length - self.offset).read_to_end(&mut bytes)?;
        self.offset += read as u64;
        let complete = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        self.partial = bytes.split_off(complete);
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .map(printable)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn utc() -> TimeZone {
        TimeZone::UTC
    }

    fn event(seq: i64, thread: Option<&str>, slug: Option<&str>, text: &str) -> Value {
        json!({
            "seq": seq, "at": "2026-12-02T09:05:07.123Z", "kind": "ask",
            "thread": thread, "slug": slug, "project": null, "subject": null, "text": text,
        })
    }

    #[test]
    fn a_slow_daemon_is_busy_and_not_unreachable() {
        assert_eq!(
            no_answer_text(&ClientError::Timeout("no answer within 10000 ms".into())),
            "daemon is busy: no answer within 10000 ms"
        );
        assert_eq!(
            no_answer_text(&ClientError::Unreachable("no socket".into())),
            "daemon unreachable: no socket"
        );
    }

    #[test]
    fn format_names_the_slug_else_the_thread_and_strips_control_characters() {
        let line = |thread, slug| format(&event(1, thread, slug, "a\x1b[31mb\nc"), &utc(), false);
        assert_eq!(
            line(Some("t1"), Some("ui-logs")).as_deref(),
            Some("09:05:07 ask ui-logs a [31mb c")
        );
        assert_eq!(
            line(Some("t1"), None).as_deref(),
            Some("09:05:07 ask t1 a [31mb c")
        );
        assert_eq!(line(None, None).as_deref(), Some("09:05:07 ask a [31mb c"));
        assert_eq!(
            format(&event(1, None, None, "x"), &utc(), true).as_deref(),
            Some("\x1b[2m09:05:07\x1b[0m ask x")
        );
        assert_eq!(
            format(&json!({"at": "x", "kind": "ask"}), &utc(), false),
            None
        );
    }

    #[test]
    fn apply_moves_the_cursor_and_marks_skips_and_resets() {
        let mut cursor = Cursor::default();
        let filter = Map::from_iter([("thread".to_string(), json!("t1"))]);
        assert_eq!(params(&filter, &cursor), json!({"thread": "t1"}));
        let first = json!({
            "epoch": "e1", "events": [event(4, Some("t1"), None, "hi")],
            "next": 4, "skipped": 3, "reset": false,
        });
        assert_eq!(
            apply(&first, &mut cursor, &utc(), false).unwrap(),
            ["... 3 earlier events not shown", "09:05:07 ask t1 hi"]
        );
        assert_eq!(
            params(&filter, &cursor),
            json!({"thread": "t1", "epoch": "e1", "after": 4})
        );
        let empty = json!({"epoch": "e1", "events": [], "next": 4, "skipped": 0, "reset": false});
        assert!(
            apply(&empty, &mut cursor, &utc(), false)
                .unwrap()
                .is_empty()
        );
        let reset = json!({
            "epoch": "e2", "events": [event(1, None, None, "up")],
            "next": 1, "skipped": 1, "reset": true,
        });
        assert_eq!(
            apply(&reset, &mut cursor, &utc(), false).unwrap(),
            [
                "--- journal reset ---",
                "... 1 earlier event not shown",
                "09:05:07 ask up"
            ]
        );
        let broken = json!({"epoch": "e3", "events": [{"kind": "ask"}]});
        assert_eq!(
            apply(&broken, &mut cursor, &utc(), false),
            Err("malformed timeline".to_string())
        );
        assert_eq!(
            params(&Map::new(), &cursor),
            json!({"epoch": "e2", "after": 1})
        );
    }

    #[test]
    fn the_log_follow_reads_new_lines_and_rereads_a_truncated_or_replaced_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.log");
        let append = |text: &str| {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap();
            file.write_all(text.as_bytes()).unwrap();
        };
        let mut log = LogFile::new(path.clone());
        assert_eq!(log.poll().unwrap_err().kind(), ErrorKind::NotFound);
        let backlog: String = (1..=60).map(|n| format!("old {n}\n")).collect();
        append(&backlog);
        let first = log.poll().unwrap();
        assert_eq!(first.len(), LOG_ROWS);
        assert_eq!(first[0], "old 11");
        assert_eq!(log.poll().unwrap(), Vec::<String>::new());
        append("new 1\npart");
        assert_eq!(log.poll().unwrap(), vec!["new 1".to_string()]);
        append("ial\x07\n");
        assert_eq!(log.poll().unwrap(), vec!["partial".to_string()]);
        std::fs::write(&path, "short\n").unwrap();
        assert_eq!(log.poll().unwrap(), vec!["short".to_string()]);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(log.poll().unwrap_err().kind(), ErrorKind::NotFound);
        append("again\n");
        assert_eq!(log.poll().unwrap(), vec!["again".to_string()]);
    }
}
