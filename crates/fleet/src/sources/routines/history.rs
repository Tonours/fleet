//! Demand-read the selected routine's two retained journals and bounded busy-skip files.
use super::{NAME, RUN, RoutineRow, RoutineState, SUMMARY_CHARS};
use crate::peer::native::open_at;
use crate::schedule::{History, Run, Skip};
use crate::time::{iso_string, parse_ms};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const TAIL: u64 = 64 * 1024;
const MAX_BUSY_FILES: usize = 100;

pub fn latest(row: &RoutineRow) -> Option<Run> {
    let started = row.started.as_ref()?;
    Some(
        Run {
            id: row.run.clone()?,
            at: started.clone(),
            started: Some(started.clone()),
            state: row.identity.as_ref()?.rsplit_once(':')?.1.to_string(),
            ended: row.ended.clone(),
            exit: row.exit,
            summary: row.summary.clone(),
            ..Default::default()
        }
        .with_duration(),
    )
}

#[derive(Default)]
struct Reader {
    runs: HashMap<String, Run>,
    skips: Vec<Skip>,
    partial: bool,
    has_journal: bool,
}

impl Reader {
    fn line(&mut self, name: &str, data: &[u8], busy: bool) -> Option<()> {
        let record: Value = serde_json::from_slice(data).ok()?;
        if record["v"] != 1 || record["name"] != name {
            return None;
        }
        let time = |key: &str| record[key].as_str().and_then(parse_ms).map(iso_string);
        if record["kind"] == "skip" {
            let reason = record["reason"].as_str()?;
            if !(if busy {
                reason == "busy"
            } else {
                matches!(reason, "off" | "cap")
            }) {
                return None;
            }
            self.skips.push(Skip {
                at: time("time")?,
                reason: reason.into(),
            });
        } else {
            if busy || record["kind"] != "run" {
                return None;
            }
            let id = record["run"].as_str().filter(|s| RUN.is_match(s))?;
            let state = record["state"]
                .as_str()
                .filter(|s| matches!(*s, "ok" | "failed"))?;
            let started = time("started")?;
            let ended = time("ended")?;
            self.runs.insert(
                id.into(),
                Run {
                    id: id.into(),
                    state: state.into(),
                    at: started.clone(),
                    started: Some(started),
                    ended: Some(ended),
                    exit: record["exit"].as_i64(),
                    summary: record["summary"].as_str().map(|s| {
                        s.chars()
                            .filter(|c| !c.is_control())
                            .take(SUMMARY_CHARS)
                            .collect()
                    }),
                    ..Default::default()
                }
                .with_duration(),
            );
        }
        Some(())
    }

    fn journal(
        &mut self,
        folder: &File,
        name: &str,
        filename: &str,
    ) -> io::Result<Option<(u64, u64, u64)>> {
        let mut file = match open_at(folder, filename, libc::O_RDONLY | libc::O_NONBLOCK) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other("journal is not a regular file"));
        }
        let len = meta.len();
        // Include one byte before the tail so that a partial first line cannot pass as a record.
        let start = len.saturating_sub(TAIL + 1);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(len - start).read_to_end(&mut bytes)?;
        self.partial |= start > 0 || bytes.len() as u64 != len - start;
        let mut lines = bytes.split(|&b| b == b'\n');
        if start > 0 {
            lines.next();
        }
        // The writer appends newline-terminated records. Ignore an unfinished final append.
        if lines.next_back().is_some_and(|last| !last.is_empty()) {
            self.partial = true;
        }
        for line in lines {
            if self.line(name, line, false).is_none() {
                self.partial = true;
            }
        }
        Ok(Some((meta.dev(), meta.ino(), len)))
    }

    fn busy(&mut self, folder: &File, path: &Path, name: &str) -> io::Result<()> {
        let dir = match open_at(folder, "busy", libc::O_RDONLY | libc::O_DIRECTORY) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        // Names only from the enumeration; content opens are relative to the verified directory.
        let names = fs::read_dir(path.join("busy"))?;
        for (i, entry) in names.enumerate() {
            if i >= MAX_BUSY_FILES + 8 {
                self.partial = true;
                break;
            }
            let filename = entry?.file_name();
            let Some(filename) = filename.to_str().filter(|s| s.ends_with(".json")) else {
                continue;
            };
            let file = open_at(&dir, filename, libc::O_RDONLY | libc::O_NONBLOCK)?;
            let meta = file.metadata()?;
            if !meta.is_file() || meta.len() > 1024 {
                self.partial = true;
                continue;
            }
            let mut data = Vec::new();
            file.take(1025).read_to_end(&mut data)?;
            if self.line(name, &data, true).is_none() {
                self.partial = true;
            }
        }
        Ok(())
    }

    fn read(&mut self, root: &Path, name: &str) -> io::Result<()> {
        if !NAME.is_match(name) {
            return Err(io::Error::other("invalid routine name"));
        }
        let root_fd = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(root)?;
        let folder = open_at(&root_fd, name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        let mut observed = Vec::new();
        for filename in ["runs.1.jsonl", "runs.jsonl"] {
            match self.journal(&folder, name, filename) {
                Ok(meta) => {
                    self.has_journal |= meta.is_some();
                    observed.push((filename, meta));
                }
                Err(_) => self.partial = true,
            }
        }
        for (filename, old) in observed {
            let current = match open_at(&folder, filename, libc::O_RDONLY | libc::O_NONBLOCK) {
                Ok(f) => {
                    let m = f.metadata()?;
                    Some((m.dev(), m.ino(), m.len()))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(_) => {
                    self.partial = true;
                    continue;
                }
            };
            self.partial |= old != current;
        }
        self.busy(&folder, &root.join(name), name)
    }
}

pub fn read(root: &Path, row: &RoutineRow) -> History {
    let mut reader = Reader::default();
    if reader.read(root, &row.name).is_err() {
        reader.partial = true;
    }
    if row.source.as_deref() == Some("native") && row.run.is_some() && !reader.has_journal {
        reader.partial = true;
    }
    if let Some(run) = latest(row) {
        // An ended journal entry may have been committed just after the latest snapshot.
        reader.runs.entry(run.id.clone()).or_insert(run);
    }
    let mut result = History {
        runs: reader.runs.into_values().collect(),
        skips: reader.skips,
        partial: reader.partial || !row.settled || row.state == RoutineState::Unreadable,
    };
    result
        .runs
        .sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
    result.skips.sort_by(|a, b| b.at.cmp(&a.at));
    result.bound();
    result
}
