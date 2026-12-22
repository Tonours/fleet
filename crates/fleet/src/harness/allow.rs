//! An agent's `allow` list, in Claude permission syntax. Claude gets it as
//! `--allowedTools`; on Pi, `fleet hook` checks each tool call against it.

use std::ffi::CString;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The tools Claude runs without a prompt, so a Pi agent keeps them too.
const READ_ONLY: [&str; 4] = ["Read", "Grep", "Glob", "LS"];

/// `Bash(<command>)`, `Bash(<prefix>:*)`, `Edit(//<folder>/**)` or a bare
/// tool name other than `Bash`, which would allow every command on Claude and
/// none on Pi.
pub fn valid_entry(entry: &str) -> bool {
    if edit_rule(entry).is_some() {
        return true;
    }
    match bash_rule(entry) {
        Some(rule) => !rule.trim().is_empty() && rule.trim_end_matches(":*").trim() != "",
        None => {
            let mut chars = entry.chars();
            if entry == "Bash" {
                return false;
            }
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }
    }
}

/// Whether `tool` (a Claude tool name) may run with `command` as its bash
/// command, or `paths` as the files it writes (Claude's `file_path`, Pi's
/// `path`; none denies a scoped write), under `allow`.
///
/// Exact single-file grants (`Edit(//<path>)`) are intentionally NOT approved
/// here: `fleet hook` returns only a permission decision while Pi would open
/// the path separately, leaving a symlink-swap TOCTOU window. Single-file
/// grants are enforced inside [`write_allowed_file`] (via `fleet hook-write`),
/// which holds an `O_DIRECTORY | O_NOFOLLOW` handle to the verified parent
/// directory and opens the target with `openat(..., O_NOFOLLOW)`.
pub fn allowed(allow: &[String], tool: &str, command: &str, paths: &[&str]) -> bool {
    if READ_ONLY.contains(&tool) {
        return true;
    }
    if (tool == "Write" || tool == "Edit")
        && !paths.is_empty()
        && paths.iter().all(|path| {
            allow
                .iter()
                .any(|entry| edit_rule(entry).is_some_and(|folder| inside(folder, path)))
        })
    {
        return true;
    }
    if tool != "Bash" {
        return allow.iter().any(|entry| entry == tool);
    }
    let command = command.trim();
    simple(command)
        && allow
            .iter()
            .filter_map(|entry| bash_rule(entry))
            .any(|rule| match rule.strip_suffix(":*") {
                Some(prefix) => {
                    let prefix = prefix.trim_end();
                    command == prefix || command.starts_with(&format!("{prefix} "))
                }
                None => command == rule,
            })
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd"
))]
const DIR_SEARCH_FLAG: libc::c_int = libc::O_SEARCH;

#[cfg(any(target_os = "linux", target_os = "android"))]
const DIR_SEARCH_FLAG: libc::c_int = libc::O_PATH;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "linux",
    target_os = "android",
)))]
const DIR_SEARCH_FLAG: libc::c_int = libc::O_RDONLY;

enum WriteGrant<'a> {
    ExactFile,
    Unrestricted,
    Folder(&'a Path),
}

enum PreflightParent {
    Ready(OwnedFd),
    CreatableSubdir,
    Blocked,
}

/// Shared grant precedence for [`can_write_path`] and [`write_allowed_file`]:
///
/// 1. Exact-file grants (`Edit(//<file>)`, e.g. the daemon's `.fleet-resume.md`)
///    always win so they retain strict `O_NOFOLLOW` / regular-file / `nlink <= 1`
///    descriptor checks even when bare `Write` or a folder grant is also present.
/// 2. Bare unrestricted `Write` comes next so ordinary paths keep unrestricted
///    `Write` semantics (e.g. overwriting a hard-linked file) even when a folder
///    grant such as `Edit(//workspace/**)` is also configured.
/// 3. Folder-scoped grants (`Edit(//<folder>/**)`) come last and enforce the
///    strict descriptor checks in both preflight and writer.
fn classify_write_grant<'a>(allow: &'a [String], path: &str) -> Option<WriteGrant<'a>> {
    if allow
        .iter()
        .any(|entry| exact_edit_rule(entry).is_some_and(|file| exact_path_matches(file, path)))
    {
        return Some(WriteGrant::ExactFile);
    }
    if allow.iter().any(|entry| entry == "Write") {
        return Some(WriteGrant::Unrestricted);
    }
    allow
        .iter()
        .filter_map(|entry| edit_rule(entry))
        .find(|folder| inside_lexical(folder, path))
        .map(WriteGrant::Folder)
}

fn folder_create_from(folder: &Path) -> usize {
    let folder_depth = folder
        .to_str()
        .and_then(|s| s.strip_prefix('/'))
        .map_or(0, |s| s.split('/').count());
    folder_depth.saturating_sub(1)
}

/// Preflight check for whether `write_allowed_file` can currently write `path`
/// under `allow` (e.g. for gating rotation preparation). Uses the same grant
/// precedence and strict symlink / regular-file / `nlink <= 1` checks as
/// [`write_allowed_file`]; atomic enforcement still happens at write time.
pub fn can_write_path(allow: &[String], path: &str) -> bool {
    match classify_write_grant(allow, path) {
        Some(WriteGrant::ExactFile) => scoped_path_openable(path, None),
        Some(WriteGrant::Unrestricted) => !path.is_empty(),
        Some(WriteGrant::Folder(folder)) => {
            scoped_path_openable(path, Some(folder_create_from(folder)))
        }
        None => false,
    }
}

/// Ends every refusal of an `allow` list: only the owner changes that list.
const OWNER_ADDS_IT: &str = "or say in your answer that the owner must add it to `allow`";

/// Why a write of `paths` is denied, and what to do instead.
pub fn outside_allow(tool: &str, paths: &str) -> String {
    format!(
        "fleet: {tool} on {paths} is outside this agent's allow list; write where it allows, {OWNER_ADDS_IT}"
    )
}

/// Why a call of `tool` is denied, and what to do instead.
pub fn not_allowed(tool: &str) -> String {
    let instead = if tool == "Bash" {
        "run one plain command it lists"
    } else {
        "use a tool it lists"
    };
    format!("fleet: {tool} is not in this agent's allow list; {instead}, {OWNER_ADDS_IT}")
}

/// Whether `error` of [`write_allowed_file`] is a refusal, not a failed write.
pub fn is_write_refusal(error: &str) -> bool {
    error.ends_with(OWNER_ADDS_IT) || error.starts_with("fleet: refusing ")
}

/// Atomically enforce `allow` and write `content` to `path`.
///
/// For exact-file (`Edit(//<file>)`) and folder-scoped (`Edit(//<folder>/**)`
/// without bare `Write`) grants, this walks every parent directory component
/// from `/` using search-only `O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC` handles,
/// opens the leaf file from the verified parent directory handle with
/// `openat(..., O_WRONLY | O_CREAT | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK)`
/// (without `O_TRUNC`), verifies via `fstat(fd)` that the open descriptor is a
/// regular file with `nlink <= 1`, and only then truncates and writes `content`
/// to that exact descriptor.
pub fn write_allowed_file(allow: &[String], path: &str, content: &[u8]) -> Result<(), String> {
    match classify_write_grant(allow, path) {
        Some(WriteGrant::ExactFile) => {
            let (parents, file_name) =
                split_clean_abs(path).ok_or_else(|| outside_allow("Write", path))?;
            let parent_fd = open_verified_parent_dir(&parents, None)?;
            write_no_follow_in_dir(&parent_fd, file_name, content, 0o600)
        }
        Some(WriteGrant::Unrestricted) => {
            let target = Path::new(path);
            if let Some(parent) = target.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|err| {
                    format!("fleet: cannot create parent directory for {path}: {err}")
                })?;
            }
            std::fs::write(target, content)
                .map_err(|err| format!("fleet: cannot write {path}: {err}"))
        }
        Some(WriteGrant::Folder(folder)) => {
            let (parents, file_name) =
                split_clean_abs(path).ok_or_else(|| outside_allow("Write", path))?;
            let parent_fd = open_verified_parent_dir(&parents, Some(folder_create_from(folder)))?;
            write_no_follow_in_dir(&parent_fd, file_name, content, 0o644)
        }
        None => Err(outside_allow("Write", path)),
    }
}

fn bash_rule(entry: &str) -> Option<&str> {
    entry.strip_prefix("Bash(")?.strip_suffix(')')
}

/// The absolute folder of `Edit(//<folder>/**)`. It has no glob, escape or
/// list character and its parts are clean, so Claude's pattern and fleet's
/// match on Pi name the same folder.
fn edit_rule(entry: &str) -> Option<&Path> {
    let folder = entry.strip_prefix("Edit(/")?.strip_suffix("/**)")?;
    let parts = folder.strip_prefix('/')?;
    (!folder.contains(['*', '?', '[', ']', '{', '}', '\\', '(', ')', ',']) && clean(parts))
        .then(|| Path::new(folder))
}

/// The exact absolute file of an internal `Edit(//<path>)` grant (not a
/// folder glob `/**`). Checked by [`can_write_path`] and [`write_allowed_file`]
/// only; [`valid_entry`] rejects single-file `Edit` patterns in user config,
/// and [`allowed`] rejects them so unguarded writes cannot bypass `O_NOFOLLOW`.
fn exact_edit_rule(entry: &str) -> Option<&Path> {
    let file = entry.strip_prefix("Edit(/")?.strip_suffix(')')?;
    if file.ends_with("/**") {
        return None;
    }
    let parts = file.strip_prefix('/')?;
    (!file.contains(['*', '?', '[', ']', '{', '}', '\\', '(', ')', ',']) && clean(parts))
        .then(|| Path::new(file))
}

/// Non-empty `/`-separated parts, none of them `.` or `..`, and no space but
/// the ASCII one: Pi turns the others into it before it writes.
fn clean(parts: &str) -> bool {
    !parts.chars().any(|c| c.is_whitespace() && c != ' ')
        && parts
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Split an absolute clean path into `(parent_segments, file_name)`.
fn split_clean_abs(path: &str) -> Option<(Vec<&str>, &str)> {
    let parts = path.strip_prefix('/')?;
    if !clean(parts) {
        return None;
    }
    let segments: Vec<&str> = parts.split('/').collect();
    let (file_name, parents) = segments.split_last()?;
    Some((parents.to_vec(), *file_name))
}

fn exact_path_matches(target: &Path, path: &str) -> bool {
    split_clean_abs(path).is_some() && Path::new(path) == target
}

/// Whether no existing component from `/` down to `parts` is a symlink.
/// Any metadata error other than `NotFound` fails closed.
fn no_symlink(parts: &str) -> bool {
    let mut at = PathBuf::from("/");
    for part in parts.split('/') {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return false,
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return false,
        }
    }
    true
}

/// Lexical containment check: `path` is an absolute clean path strictly under `folder`.
fn inside_lexical(folder: &Path, path: &str) -> bool {
    let Some(parts) = path.strip_prefix('/') else {
        return false;
    };
    let Ok(rest) = Path::new(path).strip_prefix(folder) else {
        return false;
    };
    clean(parts) && !rest.as_os_str().is_empty()
}

/// Whether `path` is an absolute, clean path strictly under `folder`, with no
/// symlink from the root down to it, the folder and the target included.
fn inside(folder: &Path, path: &str) -> bool {
    let Some(parts) = path.strip_prefix('/') else {
        return false;
    };
    inside_lexical(folder, path) && no_symlink(parts)
}

fn open_root_dir() -> Result<OwnedFd, std::io::Error> {
    let root = CString::new("/").expect("static root");
    // SAFETY: `root` is a valid NUL-terminated path; returned fd is checked before wrapping.
    let raw_root = unsafe {
        libc::open(
            root.as_ptr(),
            DIR_SEARCH_FLAG | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if raw_root < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `raw_root >= 0` is a newly opened, uniquely owned file descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(raw_root) })
}

/// Open every parent directory segment from `/` down using search-only
/// `DIR_SEARCH_FLAG | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`, returning a file
/// descriptor pinned to the final parent directory. When `create_from` is
/// `Some(depth)`, missing directories at segment index `>= depth` are created
/// via `mkdirat` and immediately reopened with `O_DIRECTORY | O_NOFOLLOW`.
fn open_verified_parent_dir(
    parents: &[&str],
    create_from: Option<usize>,
) -> Result<OwnedFd, String> {
    let mut dir_fd =
        open_root_dir().map_err(|err| format!("fleet: cannot open root directory: {err}"))?;
    let flags = DIR_SEARCH_FLAG | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;

    for (idx, seg) in parents.iter().enumerate() {
        let c_seg = CString::new(*seg)
            .map_err(|_| format!("fleet: invalid path component {seg:?} in write target"))?;
        // SAFETY: `dir_fd` is an open directory fd and `c_seg` is a NUL-terminated path segment.
        let mut next_fd = unsafe { libc::openat(dir_fd.as_raw_fd(), c_seg.as_ptr(), flags) };
        if next_fd < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::NotFound
                && create_from.is_some_and(|start| idx >= start)
            {
                // SAFETY: `dir_fd` is open and `c_seg` is a NUL-terminated single path segment.
                let mk = unsafe { libc::mkdirat(dir_fd.as_raw_fd(), c_seg.as_ptr(), 0o755) };
                if mk < 0 {
                    let mk_err = std::io::Error::last_os_error();
                    if mk_err.kind() != std::io::ErrorKind::AlreadyExists {
                        return Err(format!(
                            "fleet: cannot create parent directory segment {seg:?}: {mk_err}"
                        ));
                    }
                }
                // SAFETY: `dir_fd` is open and `c_seg` is NUL-terminated.
                next_fd = unsafe { libc::openat(dir_fd.as_raw_fd(), c_seg.as_ptr(), flags) };
                if next_fd < 0 {
                    return Err(format!(
                        "fleet: cannot open parent directory segment {seg:?} safely: {}",
                        std::io::Error::last_os_error()
                    ));
                }
            } else {
                return Err(format!(
                    "fleet: parent directory segment {seg:?} is missing or unsafe: {err}"
                ));
            }
        }
        // SAFETY: `next_fd >= 0` is a newly opened, uniquely owned file descriptor.
        dir_fd = unsafe { OwnedFd::from_raw_fd(next_fd) };
    }
    Ok(dir_fd)
}

fn dir_creatable(dir_fd: &OwnedFd) -> bool {
    // SAFETY: `dir_fd` is an open directory fd and `"."` is a valid NUL-terminated path.
    unsafe {
        libc::faccessat(
            dir_fd.as_raw_fd(),
            c".".as_ptr(),
            libc::W_OK | libc::X_OK,
            libc::AT_EACCESS,
        ) == 0
    }
}

/// Non-mutating counterpart to [`open_verified_parent_dir`] used by preflight.
fn open_verified_parent_dir_preflight(
    parents: &[&str],
    create_from: Option<usize>,
) -> PreflightParent {
    let Ok(mut dir_fd) = open_root_dir() else {
        return PreflightParent::Blocked;
    };
    let flags = DIR_SEARCH_FLAG | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;

    for (idx, seg) in parents.iter().enumerate() {
        let Ok(c_seg) = CString::new(*seg) else {
            return PreflightParent::Blocked;
        };
        // SAFETY: `dir_fd` is an open directory fd and `c_seg` is a NUL-terminated path segment.
        let next_fd = unsafe { libc::openat(dir_fd.as_raw_fd(), c_seg.as_ptr(), flags) };
        if next_fd < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::NotFound
                && create_from.is_some_and(|start| idx >= start)
            {
                return if dir_creatable(&dir_fd) {
                    PreflightParent::CreatableSubdir
                } else {
                    PreflightParent::Blocked
                };
            }
            return PreflightParent::Blocked;
        }
        // SAFETY: `next_fd >= 0` is a newly opened, uniquely owned file descriptor.
        dir_fd = unsafe { OwnedFd::from_raw_fd(next_fd) };
    }
    PreflightParent::Ready(dir_fd)
}

/// Open `file_name` inside `parent_fd` with `O_NOFOLLOW` (never following a
/// symlink and never truncating before verifying `fstat`), check regular-file
/// and single-link (`nlink <= 1`) invariants on the open descriptor, then
/// truncate and write `content`.
fn write_no_follow_in_dir(
    parent_fd: &OwnedFd,
    file_name: &str,
    content: &[u8],
    mode: libc::c_uint,
) -> Result<(), String> {
    if file_name.is_empty() || file_name == "." || file_name == ".." || file_name.contains('/') {
        return Err(format!("fleet: invalid file name {file_name:?}"));
    }
    let c_name =
        CString::new(file_name).map_err(|_| format!("fleet: invalid file name {file_name:?}"))?;
    let flags =
        libc::O_WRONLY | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    // SAFETY: `parent_fd` is an open directory fd, `c_name` is a NUL-terminated filename,
    // and `mode` is promoted to `libc::c_uint` matching the C variadic ABI on Unix targets.
    let raw_fd = unsafe { libc::openat(parent_fd.as_raw_fd(), c_name.as_ptr(), flags, mode) };
    if raw_fd < 0 {
        return Err(format!(
            "fleet: refusing unsafe write to {file_name:?}: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `raw_fd >= 0` is a newly opened, uniquely owned file descriptor.
    let mut file = unsafe { std::fs::File::from_raw_fd(raw_fd) };
    let meta = file
        .metadata()
        .map_err(|err| format!("fleet: cannot inspect opened file {file_name:?}: {err}"))?;
    if !meta.is_file() {
        return Err(format!(
            "fleet: refusing write to non-regular file {file_name:?}"
        ));
    }
    if meta.nlink() > 1 {
        return Err(format!(
            "fleet: refusing write to hardlinked file {file_name:?}"
        ));
    }
    file.set_len(0)
        .map_err(|err| format!("fleet: cannot truncate {file_name:?}: {err}"))?;
    file.write_all(content)
        .map_err(|err| format!("fleet: cannot write {file_name:?}: {err}"))?;
    file.flush()
        .map_err(|err| format!("fleet: cannot flush {file_name:?}: {err}"))?;
    Ok(())
}

/// Preflight check matching [`write_allowed_file`]'s scoped-write invariants:
/// parent directories open cleanly via search-only `O_DIRECTORY | O_NOFOLLOW`
/// (or stop at a creatable subdir when `create_from` permits it and the parent
/// is writable), and when the parent exists the leaf is either absent (`ENOENT`)
/// inside a writable parent directory or openable with `O_WRONLY | O_NOFOLLOW`
/// (without `O_CREAT` / `O_TRUNC`) as a regular file with `nlink <= 1`.
fn scoped_path_openable(path: &str, create_from: Option<usize>) -> bool {
    let Some((parents, file_name)) = split_clean_abs(path) else {
        return false;
    };
    let parent_fd = match open_verified_parent_dir_preflight(&parents, create_from) {
        PreflightParent::Ready(fd) => fd,
        PreflightParent::CreatableSubdir => return true,
        PreflightParent::Blocked => return false,
    };
    let Ok(c_name) = CString::new(file_name) else {
        return false;
    };
    let flags = libc::O_WRONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    // SAFETY: `parent_fd` is an open directory fd and `c_name` is NUL-terminated.
    // Opened without `O_CREAT` or `O_TRUNC` so preflight never creates or modifies files.
    let raw_fd = unsafe { libc::openat(parent_fd.as_raw_fd(), c_name.as_ptr(), flags) };
    if raw_fd < 0 {
        return std::io::Error::last_os_error().kind() == std::io::ErrorKind::NotFound
            && dir_creatable(&parent_fd);
    }
    // SAFETY: `raw_fd >= 0` is a newly opened, uniquely owned file descriptor.
    let file = unsafe { std::fs::File::from_raw_fd(raw_fd) };
    file.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.nlink() <= 1)
}

/// One command with plain arguments: outside quotes no operator, redirection,
/// grouping or newline, and no expansion outside single quotes.
fn simple(command: &str) -> bool {
    let mut single = false;
    let mut double = false;
    let mut escaped = false;
    for c in command.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if single {
            single = c != '\'';
            continue;
        }
        match c {
            '\\' => escaped = true,
            '$' | '`' => return false,
            '"' => double = !double,
            '\'' if !double => single = true,
            _ if double => {}
            ';' | '&' | '|' | '<' | '>' | '(' | ')' | '{' | '}' | '\n' | '\r' => return false,
            _ => {}
        }
    }
    !single && !double && !escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn exact_file_grant_is_denied_in_hook_allowed_and_enforced_atomically_in_write_allowed_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(dir.path()).expect("canonical");
        let note = root.join(".fleet-resume.md");
        let note_str = note.to_string_lossy().to_string();
        let entry = format!("Edit(/{note_str})");
        // User config validation must still reject single-file Edit entries.
        assert!(!valid_entry(&entry));

        let allow = vec![entry.clone()];
        // `allowed()` (used by `fleet hook`) MUST NOT approve single-file grants so
        // Pi's separate non-O_NOFOLLOW write/edit path can never race a symlink swap.
        assert!(!allowed(&allow, "Write", "", &[&note_str]));
        assert!(!allowed(&allow, "Edit", "", &[&note_str]));

        // Preflight `can_write_path` and atomic `write_allowed_file` succeed on the
        // exact canonical path (creating with mode 0600 and overwriting cleanly).
        assert!(can_write_path(&allow, &note_str));
        write_allowed_file(&allow, &note_str, b"first version").expect("create note");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "first version");
        assert_eq!(
            std::fs::metadata(&note).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(can_write_path(&allow, &note_str));
        write_allowed_file(&allow, &note_str, b"second").expect("overwrite note");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "second");

        // Sibling, child, parent, trailing slash, empty/./.. segments, relative, globs denied.
        let sibling = root.join("other.md").to_string_lossy().to_string();
        let child = format!("{note_str}/sub");
        let trailing = format!("{note_str}/");
        let doubled = format!("/{note_str}");
        let dot = format!("{}/.fleet-resume.md", root.join(".").to_string_lossy());
        let dotdot = format!("{}/.fleet-resume.md", root.join("sub/..").to_string_lossy());
        let parent = root.to_string_lossy().to_string();
        for denied in [
            sibling.as_str(),
            child.as_str(),
            trailing.as_str(),
            doubled.as_str(),
            dot.as_str(),
            dotdot.as_str(),
            parent.as_str(),
            ".fleet-resume.md",
            "",
        ] {
            assert!(
                !can_write_path(&allow, denied),
                "can_write_path should deny {denied:?}"
            );
            assert!(
                write_allowed_file(&allow, denied, b"nope").is_err(),
                "write_allowed_file should deny {denied:?}"
            );
        }

        // Symlink at target file is denied by `openat(O_NOFOLLOW)` without touching victim.
        let real_target = root.join("victim.md");
        std::fs::write(&real_target, "victim-untouched").expect("victim");
        let link_file = root.join("link-resume.md");
        symlink(&real_target, &link_file).expect("symlink file");
        let link_file_str = link_file.to_string_lossy().to_string();
        let link_allow = vec![format!("Edit(/{link_file_str})")];
        assert!(!can_write_path(&link_allow, &link_file_str));
        assert!(write_allowed_file(&link_allow, &link_file_str, b"pwned").is_err());
        assert_eq!(
            std::fs::read_to_string(&real_target).unwrap(),
            "victim-untouched"
        );

        // Symlink swap AFTER `can_write_path` returns true is STILL caught by `write_allowed_file`!
        let race_note = root.join("race-resume.md");
        let race_note_str = race_note.to_string_lossy().to_string();
        let race_allow = vec![format!("Edit(/{race_note_str})")];
        assert!(can_write_path(&race_allow, &race_note_str));
        // Attacker swaps the approved path with a symlink before the write runs.
        symlink(&real_target, &race_note).expect("race symlink");
        assert!(write_allowed_file(&race_allow, &race_note_str, b"pwned").is_err());
        assert_eq!(
            std::fs::read_to_string(&real_target).unwrap(),
            "victim-untouched"
        );

        // Symlink in parent directory is denied by `O_DIRECTORY | O_NOFOLLOW`.
        let real_dir = root.join("real");
        std::fs::create_dir(&real_dir).expect("mkdir");
        let link_dir = root.join("linked");
        symlink(&real_dir, &link_dir).expect("symlink dir");
        let through_link = link_dir
            .join(".fleet-resume.md")
            .to_string_lossy()
            .to_string();
        let dir_link_allow = vec![format!("Edit(/{through_link})")];
        assert!(!can_write_path(&dir_link_allow, &through_link));
        assert!(write_allowed_file(&dir_link_allow, &through_link, b"pwned").is_err());
        assert!(!real_dir.join(".fleet-resume.md").exists());

        // Hardlink at target file is denied by `fstat(fd)` WITHOUT truncating the victim!
        let hard_link = root.join("hard-resume.md");
        std::fs::hard_link(&real_target, &hard_link).expect("hard link");
        let hard_link_str = hard_link.to_string_lossy().to_string();
        let hard_allow = vec![format!("Edit(/{hard_link_str})")];
        assert!(!can_write_path(&hard_allow, &hard_link_str));
        assert!(write_allowed_file(&hard_allow, &hard_link_str, b"pwned").is_err());
        assert_eq!(
            std::fs::read_to_string(&real_target).unwrap(),
            "victim-untouched",
            "hardlinked victim must not be truncated before fstat check"
        );

        // Non-existent parent directory is denied for exact single-file grants.
        let missing_parent = root
            .join("does-not-exist/.fleet-resume.md")
            .to_string_lossy()
            .to_string();
        let missing_allow = vec![format!("Edit(/{missing_parent})")];
        assert!(!can_write_path(&missing_allow, &missing_parent));
        assert!(write_allowed_file(&missing_allow, &missing_parent, b"nope").is_err());

        // Directory at target path is denied.
        let dir_target = root.join("dir-target");
        std::fs::create_dir(&dir_target).expect("mkdir target");
        let dir_target_str = dir_target.to_string_lossy().to_string();
        let dir_target_allow = vec![format!("Edit(/{dir_target_str})")];
        assert!(!can_write_path(&dir_target_allow, &dir_target_str));
        assert!(write_allowed_file(&dir_target_allow, &dir_target_str, b"nope").is_err());

        // Folder-scoped `Edit(//<folder>/**)` creates nested subdirs inside the folder
        // via verified dirfd + `mkdirat` + `O_NOFOLLOW`, and still rejects symlinks.
        let scoped = root.join("scoped");
        std::fs::create_dir(&scoped).expect("mkdir scoped");
        let scoped_allow = vec![format!("Edit(/{}/**)", scoped.to_string_lossy())];
        let nested = scoped.join("a/b/file.txt");
        let nested_str = nested.to_string_lossy().to_string();
        assert!(can_write_path(&scoped_allow, &nested_str));
        write_allowed_file(&scoped_allow, &nested_str, b"scoped-ok").expect("scoped write");
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "scoped-ok");
        let scoped_link = scoped.join("escape.txt");
        symlink(&real_target, &scoped_link).expect("scoped symlink");
        assert!(
            write_allowed_file(&scoped_allow, &scoped_link.to_string_lossy(), b"scoped-pwn")
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(&real_target).unwrap(),
            "victim-untouched"
        );

        // Malformed rule entries with globs/escapes/whitespace never match.
        for bad in [
            format!("Edit(/{}/*.md)", root.to_string_lossy()),
            format!("Edit(/{}/a?b)", root.to_string_lossy()),
            format!("Edit(/{}/a\nb)", root.to_string_lossy()),
            "Edit(/relative/file)".to_string(),
        ] {
            assert!(!can_write_path(std::slice::from_ref(&bad), &note_str));
            assert!(write_allowed_file(&[bad], &note_str, b"nope").is_err());
        }
    }

    #[test]
    fn write_grant_precedence_and_preflight_match_writer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(dir.path()).expect("canonical");
        let workspace = root.join("workspace");
        let chief = root.join("chief");
        std::fs::create_dir(&workspace).expect("mkdir workspace");
        std::fs::create_dir(&chief).expect("mkdir chief");

        let victim = root.join("victim.txt");
        std::fs::write(&victim, "original").expect("victim");

        // 1. Bare `Write` + folder grant: ordinary hardlinked file under `/workspace`
        // preserves unrestricted `Write` semantics in both preflight and writer.
        let ws_hard = workspace.join("hard.txt");
        std::fs::hard_link(&victim, &ws_hard).expect("hardlink ws");
        let ws_hard_str = ws_hard.to_string_lossy().to_string();
        let write_and_folder = vec![
            "Write".to_string(),
            format!("Edit(/{}/**)", workspace.to_string_lossy()),
        ];
        assert!(can_write_path(&write_and_folder, &ws_hard_str));
        write_allowed_file(&write_and_folder, &ws_hard_str, b"overwritten-via-write")
            .expect("unrestricted Write must override folder grant on ordinary path");
        assert_eq!(
            std::fs::read_to_string(&victim).unwrap(),
            "overwritten-via-write"
        );

        // 2. Exact-file resume grant ALWAYS enforces strict `O_NOFOLLOW` + `nlink <= 1`
        // in both preflight and writer, even when bare `Write` or a folder grant is present.
        std::fs::write(&victim, "victim-safe").expect("reset victim");
        let resume = chief.join(".fleet-resume.md");
        std::fs::hard_link(&victim, &resume).expect("hardlink resume");
        let resume_str = resume.to_string_lossy().to_string();
        let exact_entry = format!("Edit(/{resume_str})");
        let chief_folder_entry = format!("Edit(/{}/**)", chief.to_string_lossy());

        for allow in [
            vec!["Write".to_string(), exact_entry.clone()],
            vec![chief_folder_entry.clone(), exact_entry.clone()],
            vec![
                "Write".to_string(),
                chief_folder_entry.clone(),
                exact_entry.clone(),
            ],
            // Folder grant alone (no bare `Write`) must ALSO reject hardlinked resume
            // in BOTH preflight and writer so rotation never prepares an unwritable note.
            vec![chief_folder_entry.clone()],
        ] {
            assert!(
                !can_write_path(&allow, &resume_str),
                "preflight must reject hardlinked resume under {allow:?}"
            );
            assert!(
                write_allowed_file(&allow, &resume_str, b"pwned").is_err(),
                "writer must reject hardlinked resume under {allow:?}"
            );
            assert_eq!(
                std::fs::read_to_string(&victim).unwrap(),
                "victim-safe",
                "victim must remain untouched under {allow:?}"
            );
        }

        // Combined `Write` + folder grant + exact resume grant still allows ordinary
        // hardlinked files under the folder while rejecting the hardlinked resume file.
        let combined = vec![
            "Write".to_string(),
            format!("Edit(/{}/**)", workspace.to_string_lossy()),
            exact_entry,
        ];
        assert!(can_write_path(&combined, &ws_hard_str));
        write_allowed_file(&combined, &ws_hard_str, b"ok-ordinary")
            .expect("ordinary hardlink allowed by bare Write");
        assert_eq!(std::fs::read_to_string(&ws_hard).unwrap(), "ok-ordinary");
        assert!(!can_write_path(&combined, &resume_str));
        assert!(write_allowed_file(&combined, &resume_str, b"nope").is_err());

        // Folder grant without bare `Write` also rejects symlinks in both preflight and writer.
        let chief_link = chief.join("link.md");
        symlink(&victim, &chief_link).expect("symlink in chief");
        let chief_link_str = chief_link.to_string_lossy().to_string();
        let folder_only = vec![chief_folder_entry];
        assert!(!can_write_path(&folder_only, &chief_link_str));
        assert!(write_allowed_file(&folder_only, &chief_link_str, b"nope").is_err());
    }

    #[test]
    fn scoped_writes_traverse_search_only_ancestor_directories() {
        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            }
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(dir.path()).expect("canonical");
        let gate = root.join("search-only");
        let workspace = gate.join("workspace");
        std::fs::create_dir_all(&workspace).expect("mkdir workspace");

        let victim = root.join("victim.md");
        std::fs::write(&victim, "untouched").expect("victim");
        let link = workspace.join("link.md");
        symlink(&victim, &link).expect("symlink");

        // Strip read and write permissions from `gate`, leaving execute/search (`0o111`) only.
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o111))
            .expect("chmod 0111");
        let _restore = RestoreMode(gate.clone());

        // Exact-file grant beneath a search-only ancestor succeeds in preflight and writer.
        let note = workspace.join(".fleet-resume.md");
        let note_str = note.to_string_lossy().to_string();
        let exact_allow = vec![format!("Edit(/{note_str})")];
        assert!(can_write_path(&exact_allow, &note_str));
        write_allowed_file(&exact_allow, &note_str, b"resume-through-0111")
            .expect("exact write through 0111 ancestor");
        assert_eq!(
            std::fs::read_to_string(&note).unwrap(),
            "resume-through-0111"
        );

        // Folder-scoped grant beneath a search-only ancestor succeeds (including subdir creation)
        // and still rejects symlinks beneath that ancestor.
        let folder_allow = vec![format!("Edit(/{}/**)", workspace.to_string_lossy())];
        let nested = workspace.join("sub/out.txt");
        let nested_str = nested.to_string_lossy().to_string();
        assert!(can_write_path(&folder_allow, &nested_str));
        write_allowed_file(&folder_allow, &nested_str, b"scoped-through-0111")
            .expect("scoped write through 0111 ancestor");
        assert_eq!(
            std::fs::read_to_string(&nested).unwrap(),
            "scoped-through-0111"
        );

        let link_str = link.to_string_lossy().to_string();
        assert!(!can_write_path(&folder_allow, &link_str));
        assert!(write_allowed_file(&folder_allow, &link_str, b"pwned").is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
    }

    #[test]
    fn scoped_preflight_checks_write_and_create_permissions() {
        // Root bypasses standard POSIX mode bits, so permission-denial checks only
        // apply to unprivileged users.
        // SAFETY: `geteuid` has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }

        struct RestoreMode(PathBuf, u32);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
            }
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(dir.path()).expect("canonical");

        // 1. Existing read-only (`0o444`) `.fleet-resume.md`: rejected in BOTH preflight and writer
        //    under exact-file and folder-scoped grants without modifying contents.
        let chief = root.join("chief");
        std::fs::create_dir(&chief).expect("mkdir chief");
        let note = chief.join(".fleet-resume.md");
        std::fs::write(&note, "keep-readonly").expect("write note");
        std::fs::set_permissions(&note, std::fs::Permissions::from_mode(0o444))
            .expect("chmod 0444");
        let _restore_note = RestoreMode(note.clone(), 0o600);

        let note_str = note.to_string_lossy().to_string();
        let exact_allow = vec![format!("Edit(/{note_str})")];
        let folder_allow = vec![format!("Edit(/{}/**)", chief.to_string_lossy())];
        for allow in [&exact_allow, &folder_allow] {
            assert!(
                !can_write_path(allow, &note_str),
                "preflight must reject read-only 0444 target under {allow:?}"
            );
            assert!(
                write_allowed_file(allow, &note_str, b"overwrite").is_err(),
                "writer must reject read-only 0444 target under {allow:?}"
            );
        }
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "keep-readonly");

        // 2. Missing `.fleet-resume.md` in a read-only (`0o555`) parent directory:
        //    rejected in BOTH preflight and writer.
        let ro_dir = root.join("ro-chief");
        std::fs::create_dir(&ro_dir).expect("mkdir ro-chief");
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555))
            .expect("chmod 0555");
        let _restore_ro = RestoreMode(ro_dir.clone(), 0o700);

        let missing_note = ro_dir.join(".fleet-resume.md");
        let missing_note_str = missing_note.to_string_lossy().to_string();
        let ro_exact = vec![format!("Edit(/{missing_note_str})")];
        let ro_folder = vec![format!("Edit(/{}/**)", ro_dir.to_string_lossy())];
        for allow in [&ro_exact, &ro_folder] {
            assert!(
                !can_write_path(allow, &missing_note_str),
                "preflight must reject missing target in 0555 parent under {allow:?}"
            );
            assert!(
                write_allowed_file(allow, &missing_note_str, b"nope").is_err(),
                "writer must reject missing target in 0555 parent under {allow:?}"
            );
        }

        // 3. Missing nested subdir beneath a read-only (`0o555`) folder-grant directory:
        //    rejected in BOTH preflight and writer.
        let missing_nested = ro_dir.join("sub/file.txt");
        let missing_nested_str = missing_nested.to_string_lossy().to_string();
        assert!(!can_write_path(&ro_folder, &missing_nested_str));
        assert!(write_allowed_file(&ro_folder, &missing_nested_str, b"nope").is_err());

        // 4. Search-only (`0o111`) ancestor above a writable (`0o700`) leaf dir with
        //    both missing and writable (`0o600`) targets STILL passes preflight and writer.
        let gate = root.join("gate-0111");
        let leaf_dir = gate.join("leaf");
        std::fs::create_dir_all(&leaf_dir).expect("mkdir leaf");
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o111))
            .expect("chmod 0111");
        let _restore_gate = RestoreMode(gate.clone(), 0o700);

        let ok_note = leaf_dir.join(".fleet-resume.md");
        let ok_note_str = ok_note.to_string_lossy().to_string();
        let ok_exact = vec![format!("Edit(/{ok_note_str})")];
        assert!(can_write_path(&ok_exact, &ok_note_str));
        write_allowed_file(&ok_exact, &ok_note_str, b"v1").expect("create through 0111");
        assert!(can_write_path(&ok_exact, &ok_note_str));
        write_allowed_file(&ok_exact, &ok_note_str, b"v2").expect("overwrite through 0111");
        assert_eq!(std::fs::read_to_string(&ok_note).unwrap(), "v2");
    }
}
