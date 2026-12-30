//! The SSH connections that the phones have open.

use super::{Key, Places};
use crate::peer::caller::MAX_ANCESTRY_DEPTH;
use crate::peer::native;
use crate::phones::private_dir;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// One SSH connection: the process of sshd that serves it, which all its commands descend from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Connection {
    pid: i32,
    born: i64,
}

impl Connection {
    /// The one that started this process, if any.
    pub fn current() -> Option<Self> {
        let mut pid = i32::try_from(std::process::id()).ok()?;
        for _ in 0..MAX_ANCESTRY_DEPTH {
            pid = native::process_info(pid)?.ppid;
            if pid <= 1 {
                return None;
            }
            if let Some(found) = Self::at(pid) {
                return Some(found);
            }
        }
        None
    }

    fn at(pid: i32) -> Option<Self> {
        let name = native::process_name(pid)?;
        if !matches!(name.as_str(), "sshd-session" | "sshd") {
            return None;
        }
        Some(Self {
            pid,
            born: native::birth_mark(pid)?,
        })
    }

    /// Whether it still runs, and not another process under its number.
    fn is_open(self) -> bool {
        Self::at(self.pid) == Some(self)
    }

    pub fn end(self) {
        if self.is_open() {
            let _ = native::kill(self.pid, libc::SIGTERM);
        }
    }
}

/// Records a connection of a phone, for [`cut`]. With the decision key it is `false` the second time: the first
/// bridge took the one place that the connection has. Ask `phones::is_paired` after it: a revocation then either finds
/// the connection or is read.
pub(super) fn enter(
    places: &Places,
    id: &str,
    key: Key,
    connection: Connection,
) -> io::Result<bool> {
    let folder = places.folder().join(id);
    private_dir(&folder)?;
    for (path, known) in entered(&folder) {
        if !known.is_open() {
            let _ = fs::remove_file(path);
        }
    }
    let Connection { pid, born } = connection;
    let place = folder.join(format!("{}-{pid}-{born}", key.name()));
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(place)
    {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(key != Key::Decision),
        Err(error) => Err(error),
    }
}

fn entered(folder: &Path) -> Vec<(PathBuf, Connection)> {
    let read = |path: PathBuf| {
        let name = path.file_name()?.to_str()?;
        let (rest, born) = name.rsplit_once('-')?;
        let (_, pid) = rest.rsplit_once('-')?;
        let connection = Connection {
            pid: pid.parse().ok()?,
            born: born.parse().ok()?,
        };
        Some((path, connection))
    };
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| read(entry.ok()?.path()))
        .collect()
}

/// Ends the connections of a phone. It is already revoked, so none can be added.
pub(super) fn cut(places: &Places, id: &str) {
    let folder = places.folder().join(id);
    for (path, connection) in entered(&folder) {
        connection.end();
        let _ = fs::remove_file(path);
    }
    let _ = fs::remove_dir(&folder);
}
