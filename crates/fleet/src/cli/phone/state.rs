//! `phones.json`, which says who is paired, and the SSH connections that the phones have open.

use super::{Key, Places, private_dir, replace};
use crate::errno::{fs_message, is_not_found};
use crate::peer::caller::MAX_ANCESTRY_DEPTH;
use crate::peer::native;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum State {
    Paired,
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Phone {
    pub id: String,
    pub name: String,
    pub state: State,
    /// When it was paired.
    pub at: String,
}

fn file(places: &Places) -> PathBuf {
    places.data.join("phones.json")
}

pub(super) fn phones(places: &Places) -> Result<Vec<Phone>, String> {
    let path = file(places);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if is_not_found(&error) => Ok(Vec::new()),
        Err(error) => Err(fs_message(&error, "open", &path.to_string_lossy())),
    }
}

/// The caller holds the lock of the link.
pub(super) fn keep(places: &Places, phones: &[Phone]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(phones).map_err(|error| error.to_string())?;
    replace(&file(places), text.as_bytes(), 0o600, || Ok(()))
}

/// A file that cannot be read pairs nobody.
pub(super) fn is_paired(places: &Places, id: &str) -> bool {
    phones(places).is_ok_and(|phones| {
        phones
            .iter()
            .any(|phone| phone.id == id && phone.state == State::Paired)
    })
}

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
/// bridge took the one place that the connection has. Ask [`is_paired`] after it: a revocation then either finds the
/// connection or is read.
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

#[cfg(test)]
mod tests {
    use super::super::tests::{ID, host};
    use super::*;

    #[test]
    fn a_file_that_cannot_be_read_pairs_nobody() {
        let (_dir, places) = host();
        assert!(!is_paired(&places, ID));
        let line =
            |state: &str| format!(r#"[{{"id":"{ID}","name":"a","state":"{state}","at":""}}]"#);
        for (text, expected) in [
            (line("paired"), true),
            (line("revoked"), false),
            (line("other"), false),
            (line("paired").replace(ID, "ba9876543210"), false),
            (line("paired").replace(']', ""), false),
            (String::new(), false),
        ] {
            fs::write(file(&places), &text).expect("phones");
            assert_eq!(is_paired(&places, ID), expected, "{text}");
        }
        assert!(
            phones(&places).is_err(),
            "and the owner learns that it is broken"
        );
    }
}
