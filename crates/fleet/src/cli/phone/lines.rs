//! The lines of the phones in `~/.ssh/authorized_keys`. Every other byte of that file is the owner's.

use super::{Key, is_id};
use crate::errno::{fs_message, is_not_found};
use crate::peer::native::current_uid;
use crate::phones::{private_dir, replace};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Whom a line of Fleet lets in.
pub(super) struct Mark<'a> {
    pub id: &'a str,
    pub key: Key,
    /// The `expiry-time` of the enrolling key.
    pub until: Option<&'a str>,
}

/// The line that lets in `public`, a type and its base64, for one command only.
pub(super) fn line(fleet: &str, mark: &Mark, public: &str) -> String {
    let until = mark
        .until
        .map_or_else(String::new, |until| format!(",expiry-time=\"{until}\""));
    format!(
        "restrict,command=\"'{fleet}' {}\"{until} {public} fleet-phone:{}:{}\n",
        mark.key.command(mark.id),
        mark.id,
        mark.key.name()
    )
}

/// Whether `fleet` reads the same in quotes, for sshd and then for a shell.
pub(super) fn is_plain_path(fleet: &str) -> bool {
    fleet.starts_with('/') && !fleet.contains(|c: char| c.is_control() || "'\"\\".contains(c))
}

/// What a line says when Fleet wrote it: its comment and its command name the same key of the same phone.
fn mark(line: &[u8]) -> Option<Mark<'_>> {
    let line = std::str::from_utf8(line).ok()?;
    let (rest, comment) = line.rsplit_once(' ')?;
    let (id, name) = comment.strip_prefix("fleet-phone:")?.split_once(':')?;
    let key = Key::named(name).filter(|_| is_id(id))?;
    let (command, rest) = rest.strip_prefix("restrict,command=\"'")?.split_once('"')?;
    let fleet = command.strip_suffix(&key.command(id))?.strip_suffix("' ")?;
    let until = rest
        .strip_prefix(",expiry-time=\"")
        .and_then(|rest| rest.split_once('"'))
        .map(|(until, _)| until);
    is_plain_path(fleet).then_some(Mark { id, key, until })
}

/// The file without the lines of Fleet that `gone` names.
pub(super) fn without(file: &[u8], gone: impl Fn(&Mark) -> bool) -> Vec<u8> {
    file.split_inclusive(|byte| *byte == b'\n')
        .filter(|line| !mark(line.strip_suffix(b"\n").unwrap_or(line)).is_some_and(|m| gone(&m)))
        .flatten()
        .copied()
        .collect()
}

/// Whether the file has `public`, whatever its padding, its options or its comment.
pub(super) fn has(file: &[u8], public: &str) -> bool {
    let key = public.rsplit(' ').next().unwrap_or(public);
    let key = key.trim_end_matches('=').as_bytes();
    file.windows(key.len()).any(|part| part == key)
}

pub(super) fn current(ssh: &Path) -> Result<Vec<u8>, String> {
    let found = read(ssh, &ssh.join("authorized_keys"))?;
    Ok(found.map(|(bytes, _)| bytes).unwrap_or_default())
}

/// Gives the file to `change` and writes what comes back. The caller holds the lock of the link.
pub(super) fn edit(
    ssh: &Path,
    change: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    let path = ssh.join("authorized_keys");
    let found = read(ssh, &path)?;
    let (old, mode) = match &found {
        Some((bytes, mode)) => (bytes.as_slice(), *mode),
        None => (&[][..], 0o600),
    };
    let new = change(old)?;
    if new == old {
        return Ok(());
    }
    private_dir(ssh).map_err(|error| fs_message(&error, "mkdir", &ssh.to_string_lossy()))?;
    replace(&path, &new, mode, || {
        if read(ssh, &path)? == found {
            return Ok(());
        }
        Err(format!(
            "{} changed at the same time, so Fleet wrote nothing",
            path.display()
        ))
    })
}

/// The bytes and the mode of the file, or `None` without one. A link and what another user owns are refused.
fn read(ssh: &Path, path: &Path) -> Result<Option<(Vec<u8>, u32)>, String> {
    let failed = |error| fs_message(&error, "open", &path.to_string_lossy());
    let foreign = |what: &Path| {
        format!(
            "{} is a link or belongs to another user, so Fleet leaves it alone",
            what.display()
        )
    };
    match fs::symlink_metadata(ssh) {
        Ok(folder) if folder.is_dir() && folder.uid() == current_uid() => {}
        Ok(_) => return Err(foreign(ssh)),
        Err(error) if is_not_found(&error) => return Ok(None),
        Err(error) => return Err(failed(error)),
    }
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if is_not_found(&error) => return Ok(None),
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => return Err(foreign(path)),
        Err(error) => return Err(failed(error)),
    };
    let meta = file.metadata().map_err(failed)?;
    if !meta.is_file() || meta.uid() != current_uid() || meta.nlink() != 1 {
        return Err(foreign(path));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(failed)?;
    Ok(Some((bytes, meta.mode() & 0o7777)))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ID, host, own, phone_key};
    use super::*;
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt, symlink};

    const FLEET: &str = "/Users/me/Library/Application Support/fleet/bin/fleet";

    fn fleets(key: Key, until: Option<&str>) -> String {
        line(FLEET, &Mark { id: ID, key, until }, &phone_key(1))
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("metadata").mode() & 0o7777
    }

    #[test]
    fn a_line_runs_one_command_for_one_key() {
        assert_eq!(
            fleets(Key::Decision, None),
            format!(
                "restrict,command=\"'{FLEET}' phone bridge --phone {ID} --key decision\" {} fleet-phone:{ID}:decision\n",
                phone_key(1)
            )
        );
        assert_eq!(
            fleets(Key::Enrolling, Some("20260102030405Z")),
            format!(
                "restrict,command=\"'{FLEET}' phone enroll --pairing {ID}\",expiry-time=\"20260102030405Z\" {} fleet-phone:{ID}:enrolling\n",
                phone_key(1)
            )
        );
        for path in ["fleet", "", "/a'b", "/a\"b", "/a\\b", "/a\nb"] {
            assert!(!is_plain_path(path), "{path}");
        }
        assert!(is_plain_path(FLEET));
    }

    #[test]
    fn the_lines_of_the_owner_come_back_byte_for_byte() {
        let everyday = fleets(Key::Everyday, None);
        let looks_alike = [
            everyday.replace("fleet-phone:", "my-phone:"),
            everyday.replace(":everyday", ":decision"),
            everyday.replace(":everyday", ":everyday "),
            everyday.replace(&format!(":{ID}:"), ":0123:"),
            everyday.replace("--key everyday", "--key decision"),
            everyday.replace("restrict,", ""),
            everyday.replace("restrict,", "no-pty,"),
            everyday.replace("' phone", "; sh' phone \\"),
            format!("# {everyday}"),
            format!(
                "command=\"/bin/sh\" {} fleet-phone:{ID}:everyday\n",
                phone_key(1)
            ),
            format!("{} fleet-phone:{ID}:everyday\n", phone_key(1)),
        ]
        .concat();
        for (owners, kept) in [
            (&b""[..], 0o600),
            (b"ssh-ed25519 AAAA me@desk\n", 0o644),
            (b"ssh-ed25519 AAAA without an end of line", 0o640),
            (
                b"# windows\r\n\r\nssh-rsa BBBB me\r\n\n  \tssh-rsa CCCC\n\n",
                0o600,
            ),
            (b"ssh-rsa \xff\xfe\0 not text\nssh-rsa DDDD\n", 0o400),
            (looks_alike.as_bytes(), 0o600),
        ] {
            let (_dir, places) = host();
            let file = own(&places, owners);
            fs::set_permissions(&file, Permissions::from_mode(kept)).expect("mode");
            let added = [
                everyday.clone(),
                fleets(Key::Enrolling, Some("20260102030405Z")),
            ]
            .concat();
            edit(&places.ssh, |old| Ok([added.as_bytes(), old].concat())).expect("add");
            assert_eq!(
                fs::read(&file).expect("file"),
                [added.as_bytes(), owners].concat()
            );
            assert_eq!(mode(&file), kept);
            edit(&places.ssh, |old| {
                Ok(without(old, |mark| mark.key == Key::Enrolling))
            })
            .expect("remove");
            assert_eq!(
                fs::read(&file).expect("file"),
                [everyday.as_bytes(), owners].concat()
            );
            edit(&places.ssh, |old| Ok(without(old, |mark| mark.id == ID))).expect("remove");
            assert_eq!(fs::read(&file).expect("file"), owners);
            assert_eq!(mode(&file), kept);
            assert_eq!(fs::read_dir(&places.ssh).expect("folder").count(), 1);
        }
    }

    #[test]
    fn a_file_that_is_not_the_owners_alone_is_left_alone() {
        let (dir, places) = host();
        let elsewhere = dir.path().join("elsewhere");
        fs::write(&elsewhere, "ssh-rsa AAAA me\n").expect("file");
        private_dir(&places.ssh).expect(".ssh");
        let file = places.ssh.join("authorized_keys");
        let add = || edit(&places.ssh, |old| Ok([b"ours\n", old].concat()));
        let is_refused = || add().is_err_and(|why| why.contains("leaves it alone"));

        symlink(&elsewhere, &file).expect("link");
        assert!(is_refused(), "a link");
        fs::remove_file(&file).expect("unlink");
        fs::hard_link(&elsewhere, &file).expect("second name");
        assert!(is_refused(), "a file with a second name");
        fs::remove_file(&file).expect("unlink");
        fs::create_dir(&file).expect("folder");
        assert!(is_refused(), "a folder");
        fs::remove_dir(&file).expect("remove");
        fs::remove_dir(&places.ssh).expect("remove");
        symlink(dir.path(), &places.ssh).expect("link");
        assert!(is_refused(), "a linked folder");
        assert_eq!(
            fs::read_to_string(&elsewhere).expect("file"),
            "ssh-rsa AAAA me\n"
        );
        assert!(!dir.path().join("authorized_keys").exists());
        if current_uid() != 0 {
            let why = edit(Path::new("/etc"), |_| Err("read".into())).expect_err("root's");
            assert!(why.contains("another user"), "{why}");
        }
    }

    #[test]
    fn a_change_of_the_owner_wins() {
        let (_dir, places) = host();
        let file = places.ssh.join("authorized_keys");
        for before in [None, Some("ssh-rsa AAAA me\n")] {
            if let Some(before) = before {
                own(&places, before.as_bytes());
            }
            let why = edit(&places.ssh, |old| {
                own(&places, b"ssh-rsa BBBB me\n");
                Ok([b"ours\n", old].concat())
            })
            .expect_err("it changed");
            assert!(why.contains("changed at the same time"), "{why}");
            assert_eq!(fs::read(&file).expect("file"), b"ssh-rsa BBBB me\n");
            assert_eq!(fs::read_dir(&places.ssh).expect("folder").count(), 1);
            fs::remove_file(&file).expect("remove");
        }
    }

    #[test]
    fn a_file_is_made_private_and_only_when_it_is_needed() {
        let (_dir, places) = host();
        edit(&places.ssh, |old| Ok(old.to_vec())).expect("nothing to do");
        assert!(!places.ssh.exists());
        assert_eq!(current(&places.ssh), Ok(vec![]));
        edit(&places.ssh, |_| Ok(b"ours\n".to_vec())).expect("first line");
        let file = places.ssh.join("authorized_keys");
        assert_eq!((mode(&places.ssh), mode(&file)), (0o700, 0o600));
        assert_eq!(current(&places.ssh).as_deref(), Ok(&b"ours\n"[..]));
        let before = fs::metadata(&file).expect("metadata").ino();
        edit(&places.ssh, |old| Ok(old.to_vec())).expect("nothing to do");
        assert_eq!(fs::metadata(&file).expect("metadata").ino(), before);
    }

    #[test]
    fn a_key_is_known_whatever_is_around_it() {
        let key = phone_key(1);
        let base64 = key.split(' ').nth(1).expect("base64").trim_end_matches('=');
        for file in [
            key.clone(),
            format!("# old\nno-pty,command=\"a b\" {key} my phone\n"),
            format!("ecdsa-sha2-nistp256\t{base64}\r\n"),
        ] {
            assert!(has(file.as_bytes(), &key), "{file}");
            assert!(!has(file.as_bytes(), &phone_key(2)), "{file}");
        }
        assert!(!has(b"", &key));
    }
}
