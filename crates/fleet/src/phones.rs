//! `phones.json`, which says who is paired and where the alerts of each phone go. `fleet phone`, its bridge and the
//! daemon share it (`docs/spec/phone-link.md`).

use crate::errno::{fs_message, is_not_found};
use serde::{Deserialize, Serialize};
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    Paired,
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Phone {
    pub id: String,
    pub name: String,
    pub state: State,
    /// When it was paired.
    pub at: String,
    /// The Firebase installation that takes its alerts, if it takes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fid: Option<String>,
}

fn file(data: &Path) -> PathBuf {
    data.join("phones.json")
}

pub(crate) fn read(data: &Path) -> Result<Vec<Phone>, String> {
    let path = file(data);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("cannot read {}: {error}", path.display())),
        Err(error) if is_not_found(&error) => Ok(Vec::new()),
        Err(error) => Err(fs_message(&error, "open", &path.to_string_lossy())),
    }
}

/// The caller holds the lock of the link.
pub(crate) fn keep(data: &Path, phones: &[Phone]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(phones).map_err(|error| error.to_string())?;
    replace(&file(data), text.as_bytes(), 0o600, || Ok(()))
}

/// A file that cannot be read pairs nobody.
pub(crate) fn is_paired(data: &Path, id: &str) -> bool {
    read(data).is_ok_and(|phones| {
        phones
            .iter()
            .any(|phone| phone.id == id && phone.state == State::Paired)
    })
}

/// The paired phones that take alerts. A file that cannot be read has none.
pub(crate) fn alerted(data: &Path) -> Vec<Phone> {
    let mut phones = read(data).unwrap_or_default();
    phones.retain(|phone| phone.state == State::Paired && phone.fid.is_some());
    phones
}

/// Sends the alerts of a paired phone to `fid`, or nowhere. An installation takes the alerts of one pairing: with those
/// of a former one, Firebase would put a message in the place of the other. A phone that the owner ends meanwhile
/// changes nothing.
pub(crate) fn send_alerts(data: &Path, id: &str, fid: Option<&str>) -> Result<(), String> {
    let _held = lock(data)?;
    if !is_paired(data, id) {
        return Err(format!("the phone {id} is not paired"));
    }
    change(data, |phone| {
        if phone.id == id {
            phone.fid = fid.map(String::from);
        } else if phone.fid.as_deref() == fid {
            phone.fid = None;
        }
    })
}

/// Takes `fid` away from the phone that has it, if it is still there. The daemon calls it, so it does not wait for the
/// lock: it fails when another process holds it.
pub(crate) fn forget(data: &Path, fid: &str) -> Result<(), String> {
    let _held = locked(data, |held| Ok(held.try_lock()?))?;
    change(data, |phone| {
        if phone.fid.as_deref() == Some(fid) {
            phone.fid = None;
        }
    })
}

/// The caller holds the lock of the link.
fn change(data: &Path, change: impl FnMut(&mut Phone)) -> Result<(), String> {
    let before = read(data)?;
    let mut after = before.clone();
    after.iter_mut().for_each(change);
    if after == before {
        return Ok(());
    }
    keep(data, &after)
}

/// The pairings under way and the open connections. Its lock covers every write of the link.
pub(crate) fn folder(data: &Path) -> PathBuf {
    data.join("phone")
}

pub(crate) fn lock(data: &Path) -> Result<File, String> {
    locked(data, File::lock)
}

fn locked(data: &Path, take: impl FnOnce(&File) -> io::Result<()>) -> Result<File, String> {
    let folder = folder(data);
    private_dir(&folder)
        .and_then(|()| File::open(&folder))
        .and_then(|held| take(&held).map(|()| held))
        .map_err(|error| fs_message(&error, "lock", &folder.to_string_lossy()))
}

pub(crate) fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// Puts `bytes` in the place of `path` in one step, once they are on the disk and `ready` agrees.
pub(crate) fn replace(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    ready: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    let draft = folder.join(format!(".fleet-{}", std::process::id()));
    let failed =
        |call: &'static str| move |error| fs_message(&error, call, &path.to_string_lossy());
    let write = || {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&draft)?;
        file.write_all(bytes)?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()
    };
    let _ = fs::remove_file(&draft);
    let done = write()
        .map_err(failed("write"))
        .and_then(|()| ready())
        .and_then(|()| fs::rename(&draft, path).map_err(failed("rename")))
        .and_then(|()| {
            File::open(folder)
                .and_then(|folder| folder.sync_all())
                .map_err(failed("sync"))
        });
    if done.is_err() {
        let _ = fs::remove_file(&draft);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    const PIXEL: &str = "0123456789ab";
    const TABLET: &str = "ba9876543210";

    #[test]
    fn a_file_that_cannot_be_read_pairs_nobody() {
        let dir = tempfile::tempdir().expect("folder");
        let data = dir.path();
        assert!(!is_paired(data, PIXEL));
        let line = |state: &str| {
            format!(r#"[{{"id":"{PIXEL}","name":"a","state":"{state}","at":"","fid":"a"}}]"#)
        };
        for (text, expected) in [
            (line("paired"), true),
            (line("revoked"), false),
            (line("other"), false),
            (line("paired").replace(PIXEL, TABLET), false),
            (line("paired").replace(']', ""), false),
            (String::new(), false),
        ] {
            fs::write(file(data), &text).expect("phones");
            assert_eq!(is_paired(data, PIXEL), expected, "{text}");
        }
        assert!(
            read(data).is_err(),
            "and the owner learns that it is broken"
        );
        assert!(alerted(data).is_empty());
        assert!(send_alerts(data, PIXEL, None).is_err());
        assert_eq!(fs::read(file(data)).expect("phones"), b"");
    }

    /// `phones.json` with the phones of `states`, whose alerts go to the address beside each.
    fn kept(states: &[(&str, State, Option<&str>)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("folder");
        let phones: Vec<Phone> = states
            .iter()
            .map(|(id, state, fid)| Phone {
                id: (*id).into(),
                name: "a".into(),
                state: *state,
                at: String::new(),
                fid: fid.map(String::from),
            })
            .collect();
        keep(dir.path(), &phones).expect("phones");
        dir
    }

    fn addresses(data: &Path) -> Vec<Option<String>> {
        let phones = read(data).expect("phones");
        phones.into_iter().map(|phone| phone.fid).collect()
    }

    #[test]
    fn an_installation_takes_the_alerts_of_one_pairing() {
        let dir = kept(&[
            (TABLET, State::Paired, Some("old")),
            (PIXEL, State::Paired, None),
        ]);
        let data = dir.path();
        send_alerts(data, PIXEL, Some("old")).expect("sent");
        assert_eq!(addresses(data), [None, Some("old".into())]);
        let written = || fs::metadata(file(data)).expect("phones").ino();
        let before = written();
        send_alerts(data, PIXEL, Some("old")).expect("sent");
        send_alerts(data, TABLET, None).expect("sent");
        assert_eq!(written(), before, "nothing changed, so nothing is written");
        send_alerts(data, PIXEL, Some("new")).expect("sent");
        assert_eq!(addresses(data), [None, Some("new".into())]);
        assert_eq!(alerted(data).len(), 1);
    }

    #[test]
    fn a_revoked_phone_takes_no_alert() {
        let dir = kept(&[
            (PIXEL, State::Revoked, Some("left")),
            (TABLET, State::Paired, Some("a")),
        ]);
        for fid in [Some("a"), Some("b"), None] {
            assert!(send_alerts(dir.path(), PIXEL, fid).is_err(), "{fid:?}");
        }
        let kept = [Some("left".into()), Some("a".into())];
        assert_eq!(addresses(dir.path()), kept);
        let alerted = alerted(dir.path());
        assert_eq!(alerted.len(), 1);
        assert_eq!(alerted[0].id, TABLET);
    }

    #[test]
    fn an_address_is_taken_away_once_and_only_that_one() {
        let dir = kept(&[
            (PIXEL, State::Paired, Some("new")),
            (TABLET, State::Paired, Some("gone")),
        ]);
        let data = dir.path();
        forget(data, "old").expect("no failure");
        assert_eq!(addresses(data), [Some("new".into()), Some("gone".into())]);
        let held = lock(data).expect("lock");
        assert!(forget(data, "gone").is_err(), "it does not wait");
        drop(held);
        forget(data, "gone").expect("taken away");
        assert_eq!(addresses(data), [Some("new".into()), None]);
    }
}
