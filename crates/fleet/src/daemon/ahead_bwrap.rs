//! The arguments that make bubblewrap hold a check to its own copy of a
//! repository: what is not mounted here does not exist for it.

use super::ahead_sandbox::Sandbox;
use super::threads::worktree::{mount_field, mount_point};
use std::ffi::CString;
use std::fs;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const SYSTEM: [&str; 9] = [
    "/usr/bin",
    "/usr/lib",
    "/usr/lib64",
    "/usr/share",
    "/bin",
    "/lib",
    "/lib64",
    "/sbin",
    "/usr/sbin",
];
const SYSTEM_SETTINGS: [&str; 3] = ["/etc/ld.so.cache", "/etc/alternatives", "/etc/localtime"];
const MOUNTS: &str = "/proc/self/mountinfo";
/// Folders the sandbox has its own version of, or that lead to the host.
const RESERVED: [&str; 6] = ["/tmp", "/var/tmp", "/proc", "/dev", "/run", "/sys"];

/// `work/.git` must exist by then: it is what covers it.
pub(super) fn arguments(
    sandbox: &Sandbox,
    temp: &Path,
    command: &[String],
) -> Result<Vec<String>, String> {
    let work = resolved(&sandbox.work)?;
    let runtime = resolved(&sandbox.runtime)?;
    let table = fs::read(MOUNTS).map_err(|error| unreadable(Path::new(MOUNTS), &error))?;
    let sensitive = every_name(&sandbox.sensitive, &table)?;
    let mut hidden = every_name(&sandbox.protected_roots, &table)?;
    hidden.extend(sensitive.iter().cloned());
    hidden.sort();
    hidden.dedup();
    let mut reads = sandbox
        .read_paths
        .iter()
        .map(|path| resolved(path))
        .collect::<Result<Vec<_>, _>>()?;
    reads.sort();
    reads.dedup();

    for secret in &sensitive {
        if [&work, &runtime].iter().any(|own| overlap(own, secret)) {
            return Err(format!(
                "execution directory overlaps protected path {}",
                secret.display()
            ));
        }
    }
    let mut reserved: Vec<PathBuf> = RESERVED.iter().map(PathBuf::from).collect();
    reserved.push(temp.to_path_buf());
    reserved.extend(existing(&reserved)?);
    for read in &reads {
        if let Some(path) = reserved.iter().find(|path| overlap(read, path)) {
            return Err(format!(
                "ahead cannot read {}: the sandbox has no host {}",
                read.display(),
                path.display()
            ));
        }
        if let Some(path) = hidden.iter().find(|path| read.starts_with(path)) {
            return Err(format!(
                "ahead cannot read {}: it is in protected path {}",
                read.display(),
                path.display()
            ));
        }
    }

    let mut mounts = Mounts::default();
    let mut visible = Vec::new();
    for path in SYSTEM.map(Path::new) {
        match fs::symlink_metadata(path) {
            Ok(entry) if entry.is_symlink() => {
                let target = fs::read_link(path).map_err(|error| unreadable(path, &error))?;
                mounts.add(["--symlink", text(&target)?, text(path)?]);
            }
            Ok(_) => visible.push(path.to_path_buf()),
            Err(error) if is_absent(&error) => {}
            Err(error) => return Err(unreadable(path, &error)),
        }
    }
    visible.extend(SYSTEM_SETTINGS.map(PathBuf::from));
    let mut system = Vec::new();
    for path in visible {
        if let Some(source) = existing(std::slice::from_ref(&path))?.pop() {
            system.push((path, source));
        }
    }
    for path in &hidden {
        for (mount, source) in &system {
            if let Some(how) = unhideable(path, mount, source) {
                return Err(format!(
                    "ahead cannot run: protected path {} {how} {}",
                    path.display(),
                    mount.display()
                ));
            }
        }
    }
    let mut visible: Vec<PathBuf> = system.into_iter().map(|(mount, _)| mount).collect();
    for path in &visible {
        mounts.over("--ro-bind", path)?;
    }
    mounts.add(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    for path in &reads {
        mounts.over("--ro-bind", path)?;
    }
    visible.extend(reads);

    let mut masked: Option<&PathBuf> = None;
    for path in &hidden {
        if masked.is_some_and(|parent| path.starts_with(parent))
            || !visible.iter().any(|mount| path.starts_with(mount))
        {
            continue;
        }
        let path_text = text(path)?;
        if fs::metadata(path)
            .map_err(|error| unreadable(path, &error))?
            .is_dir()
        {
            mounts.add(["--tmpfs", path_text, "--remount-ro", path_text]);
        } else {
            mounts.add(["--ro-bind", "/dev/null", path_text]);
        }
        masked = Some(path);
    }

    mounts.over("--bind", &work)?;
    mounts.over("--bind", &runtime)?;
    if let Some(archive) = &sandbox.archive {
        mounts.over("--ro-bind", &resolved(archive)?)?;
    }
    mounts.over("--ro-bind", &work.join(".git"))?;
    for path in ["/tmp", "/proc", "/dev", "/"] {
        mounts.add(["--remount-ro", path]);
    }

    let mut args: Vec<String> = [
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--die-with-parent",
    ]
    .map(String::from)
    .into();
    args.extend(mounts.0);
    args.extend(["--chdir".into(), text(&work)?.into(), "--".into()]);
    args.extend(command.iter().cloned());
    Ok(args)
}

#[derive(Default)]
struct Mounts(Vec<String>);

impl Mounts {
    fn add<const N: usize>(&mut self, words: [&str; N]) {
        self.0.extend(words.map(String::from));
    }

    fn over(&mut self, how: &str, path: &Path) -> Result<(), String> {
        let path = text(path)?;
        self.add([how, path, path]);
        Ok(())
    }
}

/// Why no mask can hide the resolved path `hidden` from a check that sees the
/// files of `source` at `mount`. A mask covers a path where the host has it.
fn unhideable(hidden: &Path, mount: &Path, source: &Path) -> Option<&'static str> {
    if mount.starts_with(hidden) || source.starts_with(hidden) {
        Some("holds")
    } else if mount != source && hidden.starts_with(source) {
        Some("shows through")
    } else {
        None
    }
}

fn overlap(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

fn text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "sandbox path is not UTF-8".into())
}

fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn unreadable(path: &Path, error: &io::Error) -> String {
    format!("ahead cannot inspect {}: {error}", path.display())
}

fn resolved(path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|error| unreadable(path, &error))
}

/// The resolved form of those that exist. One that cannot be looked at is an
/// error: it would stay visible.
fn existing(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for path in paths {
        match fs::canonicalize(path) {
            Ok(path) => found.push(path),
            Err(error) if is_absent(&error) => {}
            Err(error) => return Err(unreadable(path, &error)),
        }
    }
    Ok(found)
}

/// The resolved form of those that exist, under every name the mounts give it.
/// A name this user may not follow is left out: a check may not either.
fn every_name(paths: &[PathBuf], table: &[u8]) -> Result<Vec<PathBuf>, String> {
    let mut names = existing(paths)?;
    let mut others = Vec::new();
    for path in &names {
        let mount = mount_id(path).map_err(|error| unreadable(path, &error))?;
        others.extend(
            aliases(path, mount, table)
                .ok_or_else(|| format!("ahead cannot understand {MOUNTS}"))?,
        );
    }
    for path in others {
        match fs::canonicalize(&path) {
            Ok(path) => names.push(path),
            Err(error) if is_absent(&error) || error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(unreadable(&path, &error)),
        }
    }
    Ok(names)
}

/// The mount that shows `path`, by its number in `mountinfo`. The path alone
/// does not tell: the table also lists the mounts another one covers.
fn mount_id(path: &Path) -> io::Result<u64> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut found = MaybeUninit::<libc::statx>::zeroed();
    let result = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
            libc::STATX_MNT_ID,
            found.as_mut_ptr(),
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let found = unsafe { found.assume_init() };
    if found.stx_mask & libc::STATX_MNT_ID == 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(found.stx_mnt_id)
}

/// Where the mounts of a `mountinfo` table show the files at or below the
/// resolved `path`, which the mount numbered `mount` shows. Nothing when the
/// table cannot be read or does not have that mount.
fn aliases(path: &Path, mount: u64, table: &[u8]) -> Option<Vec<PathBuf>> {
    let mounts = table
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut fields = line.split(|byte| *byte == b' ');
            let id: u64 = str::from_utf8(fields.next()?).ok()?.parse().ok()?;
            let device = fields.nth(1)?;
            Some((id, device, mount_field(line, 3)?, mount_point(line)?))
        })
        .collect::<Option<Vec<_>>>()?;
    let (_, device, root, point) = mounts.iter().find(|(id, ..)| *id == mount)?;
    let mut shown = vec![(*device, below(root, path.strip_prefix(point).ok()?))];
    for (_, device, root, point) in &mounts {
        if point.starts_with(path) {
            shown.push((*device, root.clone()));
        }
    }
    let mut names = Vec::new();
    for (device, files) in &shown {
        for (_, _, root, point) in mounts.iter().filter(|mount| mount.1 == *device) {
            if let Ok(rest) = files.strip_prefix(root) {
                names.push(below(point, rest));
            } else if root.starts_with(files) {
                names.push(point.clone());
            }
        }
    }
    Some(names)
}

/// `Path::join` adds a slash for an empty `rest`, which no file can have.
fn below(folder: &Path, rest: &Path) -> PathBuf {
    folder.components().chain(rest.components()).collect()
}

#[cfg(test)]
mod tests {
    use super::{aliases, unhideable};
    use std::path::{Path, PathBuf};

    #[test]
    fn the_mounts_name_every_place_a_file_is_seen_at() {
        let table = b"\
1 0 0:37 /@ / rw - btrfs /dev/a rw
2 1 0:37 /@home /home rw - btrfs /dev/a rw
3 1 0:37 / /mnt/whole\\040disk rw - btrfs /dev/a rw
4 1 0:37 /@home/u/code/app /srv/app rw - btrfs /dev/a rw
5 1 0:50 / /home/u/code/data rw - ext4 /dev/b rw
6 1 0:50 /inner /srv/inner rw - ext4 /dev/b rw
7 1 0:7 net:[4026533403] /run/netns/a rw - nsfs nsfs rw
";
        for (path, mount, mut expected) in [
            (
                "/home/u/.netrc",
                2,
                vec!["/home/u/.netrc", "/mnt/whole disk/@home/u/.netrc"],
            ),
            (
                "/home/u/code",
                2,
                vec![
                    "/home/u/code",
                    "/mnt/whole disk/@home/u/code",
                    "/srv/app",
                    "/home/u/code/data",
                    "/srv/inner",
                ],
            ),
            (
                "/srv/app/key",
                4,
                vec![
                    "/home/u/code/app/key",
                    "/mnt/whole disk/@home/u/code/app/key",
                    "/srv/app/key",
                ],
            ),
        ] {
            let mut found = aliases(Path::new(path), mount, table).expect("table");
            found.sort();
            expected.sort_unstable();
            assert_eq!(
                found,
                expected.iter().map(PathBuf::from).collect::<Vec<_>>()
            );
            assert!(
                found
                    .iter()
                    .all(|name| !name.to_str().unwrap().ends_with('/'))
            );
        }
        for unreadable in ["", "1 0 0:37 /@\n", "1 0 0:37 /@ home rw\n"] {
            assert_eq!(aliases(Path::new("/home"), 1, unreadable.as_bytes()), None);
        }
        assert_eq!(aliases(Path::new("/home"), 8, table), None);
    }

    #[test]
    fn a_mount_that_another_one_covers_does_not_name_the_files_seen_there() {
        let table = b"\
1 0 0:37 / / rw - btrfs /dev/a rw
2 1 0:37 /old /stack/child rw - btrfs /dev/a rw
3 1 0:37 /new /stack rw - btrfs /dev/a rw
";
        assert_eq!(
            aliases(Path::new("/stack/child/key"), 3, table),
            Some(vec!["/new/child/key".into(), "/stack/child/key".into()])
        );
    }

    #[test]
    fn a_protected_path_seen_under_another_name_cannot_be_hidden() {
        for (hidden, mount, source, expected) in [
            (
                "/etc",
                "/etc/alternatives",
                "/etc/alternatives",
                Some("holds"),
            ),
            (
                "/srv",
                "/etc/alternatives",
                "/srv/alternatives",
                Some("holds"),
            ),
            (
                "/srv/alternatives/secret",
                "/etc/alternatives",
                "/srv/alternatives",
                Some("shows through"),
            ),
            ("/usr/share/secret", "/usr/share", "/usr/share", None),
            ("/srv/other", "/etc/alternatives", "/srv/alternatives", None),
        ] {
            assert_eq!(
                unhideable(Path::new(hidden), Path::new(mount), Path::new(source)),
                expected,
                "{hidden} with {mount} from {source}"
            );
        }
    }
}
