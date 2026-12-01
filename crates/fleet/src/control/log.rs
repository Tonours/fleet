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
/// truncated or replaced file shows its new content from the start. The cut
/// first line of the window is dropped unless it is the only one.
pub fn tail(path: &Path, rows: usize) -> Vec<String> {
    let missing = || vec![format!("no daemon log at {}", path.display())];
    let Ok(mut file) = File::open(path) else {
        return missing();
    };
    let Ok(length) = file.metadata().map(|meta| meta.len()) else {
        return missing();
    };
    let start = length.saturating_sub(WINDOW_BYTES);
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_err()
        || file.take(WINDOW_BYTES).read_to_end(&mut bytes).is_err()
    {
        return missing();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && lines.len() > 1 {
        lines.remove(0);
    }
    let from = lines.len().saturating_sub(rows);
    lines[from..]
        .iter()
        .map(|line| line.chars().filter(|c| !c.is_control()).collect())
        .collect()
}
