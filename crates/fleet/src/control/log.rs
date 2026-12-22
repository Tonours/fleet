//! The `l` view of the cockpit: the tail of the daemon log.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The most bytes one repaint reads from the end of the log.
const WINDOW_BYTES: u64 = 256 * 1024;

/// `$HOME/Library/Logs/fleet/daemon.log`, the path the service writes.
pub fn default_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    crate::service::daemon_log(&home)
}

#[derive(PartialEq)]
struct Stamp {
    dev: u64,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    length: u64,
    rows: usize,
}

thread_local! {
    static LAST: RefCell<Option<(Stamp, Vec<String>)>> = const { RefCell::new(None) };
}

/// Only reuse a successful tail while the open file and requested height match.
pub fn tail(path: &Path, rows: usize) -> Vec<String> {
    File::open(path)
        .ok()
        .and_then(|mut file| {
            let info = file.metadata().ok()?;
            let key = Stamp {
                dev: info.dev(),
                inode: info.ino(),
                modified: (info.mtime(), info.mtime_nsec()),
                changed: (info.ctime(), info.ctime_nsec()),
                length: info.len(),
                rows,
            };
            LAST.with(|last| {
                if let Some((stamp, lines)) = &*last.borrow()
                    && stamp == &key
                {
                    return Some(lines.clone());
                }
                let lines = tail_of(&mut file, info.len(), rows).ok()?;
                last.replace(Some((key, lines.clone())));
                Some(lines)
            })
        })
        .unwrap_or_else(|| vec![format!("no daemon log at {}", path.display())])
}

/// The last `rows` lines of the first `length` bytes of `file`, without
/// control characters. The cut first line of the window is dropped unless it
/// is the only one.
pub fn tail_of(file: &mut File, length: u64, rows: usize) -> io::Result<Vec<String>> {
    read_tail(file, length, rows, true)
}

fn read_tail(file: &mut File, length: u64, rows: usize, retry: bool) -> io::Result<Vec<String>> {
    if rows == 0 {
        return Ok(Vec::new());
    }
    let floor = length.saturating_sub(WINDOW_BYTES);
    let mut start = length;
    let mut breaks = 0;
    let mut bytes = Vec::new();
    while start > floor && breaks <= rows {
        let count = (start - floor).min(4096);
        start -= count;
        file.seek(SeekFrom::Start(start))?;
        let offset = bytes.len();
        bytes.resize(offset + count as usize, 0);
        let chunk = &mut bytes[offset..];
        if let Err(error) = file.read_exact(chunk) {
            if retry && error.kind() == io::ErrorKind::UnexpectedEof {
                let current = file.metadata()?.len();
                return read_tail(file, current.min(length), rows, false);
            }
            return Err(error);
        }
        breaks += chunk.iter().filter(|&&b| b == b'\n').count();
        chunk.reverse();
    }
    bytes.reverse();
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && lines.len() > 1 {
        lines.remove(0);
    }
    let from = lines.len().saturating_sub(rows);
    Ok(lines[from..].iter().map(|line| printable(line)).collect())
}

/// `line` without its control characters.
pub fn printable(line: &str) -> String {
    line.chars().filter(|c| !c.is_control()).collect()
}
