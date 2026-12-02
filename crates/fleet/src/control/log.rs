//! The `l` view of the cockpit: the tail of the daemon log.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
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

/// The last `rows` lines of the file, read from its end at each call, so a
/// truncated or replaced file shows its new content from the start.
pub fn tail(path: &Path, rows: usize) -> Vec<String> {
    File::open(path)
        .ok()
        .and_then(|mut file| {
            let length = file.metadata().ok()?.len();
            tail_of(&mut file, length, rows)
        })
        .unwrap_or_else(|| vec![format!("no daemon log at {}", path.display())])
}

/// The last `rows` lines of the first `length` bytes of `file`, without
/// control characters. The cut first line of the window is dropped unless it
/// is the only one.
pub fn tail_of(file: &mut File, length: u64, rows: usize) -> Option<Vec<String>> {
    let start = length.saturating_sub(WINDOW_BYTES);
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(start)).ok()?;
    file.take(length - start).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && lines.len() > 1 {
        lines.remove(0);
    }
    let from = lines.len().saturating_sub(rows);
    Some(lines[from..].iter().map(|line| printable(line)).collect())
}

/// `line` without its control characters.
pub fn printable(line: &str) -> String {
    line.chars().filter(|c| !c.is_control()).collect()
}
