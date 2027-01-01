//! A strict reading of which repositories Claude Code trusts, for the owner's
//! explicit access checks.
//!
//! Unlike [`super::trust`], which feeds the board, it never falls back to a
//! raw path, caches nothing and keeps « not trusted » apart from « could not
//! be verified ». It blocks on the filesystem: run it on a worker thread.
//! It reports no path and no error text.
use super::trust::TRUST_FIELD;
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The largest Claude config read, as for the board.
pub const MAX_SOURCE: u64 = 16 * 1024 * 1024;
/// `.git` and `commondir` hold one path.
const MAX_POINTER: u64 = 8 * 1024;

/// A configured folder whose main checkout was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub root: String,
    pub trusted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// False when the Claude config could not be read as one: then every
    /// repository is unresolved.
    pub recognized: bool,
    /// One per requested repository, in order. `None` is unresolved.
    pub repos: Vec<Option<Verified>>,
}

/// Anything that prevents a proof. The cause stays here on purpose.
struct Unverified;

impl From<std::io::Error> for Unverified {
    fn from(_: std::io::Error) -> Self {
        Self
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Dir,
    File,
    Other,
}

/// `None` only when nothing has that name. A dangling link is an error.
fn kind(path: &Path) -> Result<Option<Kind>, Unverified> {
    match fs::metadata(path) {
        Ok(info) if info.is_dir() => Ok(Some(Kind::Dir)),
        Ok(info) if info.is_file() => Ok(Some(Kind::File)),
        Ok(_) => Ok(Some(Kind::Other)),
        Err(error) if error.kind() == ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            _ => Err(Unverified),
        },
        Err(_) => Err(Unverified),
    }
}

/// The bytes of a regular file of at most `limit` bytes. The open never waits
/// for the other end of a FIFO, and the type is the opened descriptor's.
fn bytes(path: &Path, limit: u64) -> Result<Vec<u8>, Unverified> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Unverified);
    }
    let mut read = Vec::new();
    file.take(limit + 1).read_to_end(&mut read)?;
    if read.len() as u64 > limit {
        return Err(Unverified);
    }
    Ok(read)
}

/// The path a pointer file holds after `prefix`, taken from `base`.
fn pointed(file: &Path, prefix: &str, base: &Path) -> Result<PathBuf, Unverified> {
    let text = String::from_utf8(bytes(file, MAX_POINTER)?).map_err(|_| Unverified)?;
    // Only the line ending is syntax. A space can be part of the store name.
    let path = text
        .strip_prefix(prefix)
        .ok_or(Unverified)?
        .trim_end_matches(['\r', '\n']);
    if path.is_empty() {
        return Err(Unverified);
    }
    Ok(fs::canonicalize(base.join(path))?)
}

/// Verified paths of a linked worktree registered under a repository's store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedWorktree {
    pub gitdir: PathBuf,
    pub common: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkedWorktreeError {
    Gone,
    Refused,
}

/// Verifies a linked worktree's gitdir is registered under its common store
/// and that the registration points back to `checkout/.git`.
fn verify_linked(git: &Path, checkout: &Path) -> Result<(PathBuf, PathBuf), Unverified> {
    let git = fs::canonicalize(git)?;
    if kind(&git.join("HEAD"))? != Some(Kind::File) {
        return Err(Unverified);
    }
    let store = pointed(&git.join("commondir"), "", &git)?;
    let registrations = store.join("worktrees");
    if git.parent() != Some(registrations.as_path())
        || pointed(&git.join("gitdir"), "", &git)? != checkout.join(".git")
        || !is_store(&store)?
    {
        return Err(Unverified);
    }
    Ok((git, store))
}

/// The common Git store of `repo` (a main checkout, linked worktree or bare store).
fn store_of(repo: &Path) -> Result<PathBuf, Unverified> {
    let git = repo.join(".git");
    match kind(&git)? {
        Some(Kind::Dir) => {
            let store = fs::canonicalize(&git)?;
            is_store(&store)?.then_some(store).ok_or(Unverified)
        }
        Some(Kind::File) => {
            let gitdir = pointed(&git, "gitdir: ", repo)?;
            let common = gitdir.join("commondir");
            let store = match kind(&common)? {
                None => gitdir,
                Some(_) => pointed(&common, "", &gitdir)?,
            };
            is_store(&store)?.then_some(store).ok_or(Unverified)
        }
        Some(Kind::Other) => Err(Unverified),
        None if is_store(repo)? => Ok(repo.to_path_buf()),
        None => Err(Unverified),
    }
}

/// Pure-filesystem verification that `dir` is a linked worktree registered
/// under `repo`'s common store, not the shared checkout itself or a symlink.
pub fn linked_worktree(repo: &Path, dir: &Path) -> Result<LinkedWorktree, LinkedWorktreeError> {
    match fs::symlink_metadata(dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(LinkedWorktreeError::Gone),
        Err(_) => return Err(LinkedWorktreeError::Refused),
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(LinkedWorktreeError::Refused);
        }
        Ok(_) => {}
    }
    let canonical_dir = fs::canonicalize(dir).map_err(|error| {
        if error.kind() == ErrorKind::NotFound {
            LinkedWorktreeError::Gone
        } else {
            LinkedWorktreeError::Refused
        }
    })?;
    let canonical_repo = fs::canonicalize(repo).map_err(|_| LinkedWorktreeError::Refused)?;
    if canonical_dir == canonical_repo {
        return Err(LinkedWorktreeError::Refused);
    }
    let expected_common = store_of(&canonical_repo).map_err(|_| LinkedWorktreeError::Refused)?;
    let dot_git = canonical_dir.join(".git");
    match fs::symlink_metadata(&dot_git) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(LinkedWorktreeError::Gone),
        Err(_) => return Err(LinkedWorktreeError::Refused),
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(LinkedWorktreeError::Refused);
        }
        Ok(_) => {}
    }
    let pointed_git =
        pointed(&dot_git, "gitdir: ", &canonical_dir).map_err(|_| LinkedWorktreeError::Refused)?;
    let (gitdir, common) =
        verify_linked(&pointed_git, &canonical_dir).map_err(|_| LinkedWorktreeError::Refused)?;
    if common != expected_common {
        return Err(LinkedWorktreeError::Refused);
    }
    Ok(LinkedWorktree { gitdir, common })
}

/// The main checkout of the Git directory `git`, or the bare store itself.
fn shared(git: &Path, checkout: &Path) -> Result<String, Unverified> {
    let git = fs::canonicalize(git)?;
    if kind(&git.join("HEAD"))? != Some(Kind::File) {
        return Err(Unverified);
    }
    let common = git.join("commondir");
    let store = match kind(&common)? {
        None => {
            if !is_store(&git)? {
                return Err(Unverified);
            }
            git
        }
        Some(_) => verify_linked(&git, checkout)?.1,
    };
    let root = if store.file_name().is_some_and(|name| name == ".git") {
        store.parent().ok_or(Unverified)?
    } else {
        &store
    };
    root.to_str().map(str::to_owned).ok_or(Unverified)
}

fn is_store(dir: &Path) -> Result<bool, Unverified> {
    Ok(kind(&dir.join("HEAD"))? == Some(Kind::File)
        && kind(&dir.join("objects"))? == Some(Kind::Dir)
        && kind(&dir.join("refs"))? == Some(Kind::Dir))
}

fn root(repo: &str) -> Result<String, Unverified> {
    if !Path::new(repo).is_absolute() {
        return Err(Unverified);
    }
    let start = fs::canonicalize(repo)?;
    if kind(&start)? != Some(Kind::Dir) {
        return Err(Unverified);
    }
    for dir in start.ancestors() {
        let git = dir.join(".git");
        match kind(&git)? {
            Some(Kind::Dir) => return shared(&git, dir),
            Some(Kind::File) => return shared(&pointed(&git, "gitdir: ", dir)?, dir),
            Some(Kind::Other) => return Err(Unverified),
            None if is_store(dir)? => return shared(dir, dir),
            None => {}
        }
    }
    Err(Unverified)
}

/// The `projects` of a Claude config that can answer about trust.
fn source(file: &Path) -> Option<Map<String, Value>> {
    let config: Value = serde_json::from_slice(&bytes(file, MAX_SOURCE).ok()?).ok()?;
    let Value::Object(mut config) = config else {
        return None;
    };
    let Some(Value::Object(projects)) = config.remove("projects") else {
        return None;
    };
    (projects.is_empty() || projects.values().any(|entry| flag(entry).is_some()))
        .then_some(projects)
}

fn flag(entry: &Value) -> Option<bool> {
    entry.get(TRUST_FIELD).and_then(Value::as_bool)
}

/// Reads `file` once, then each repository. Nothing is kept for the next call.
/// `None` when `cancelled` answered true before the end.
pub fn check(file: &Path, repos: &[String], cancelled: &dyn Fn() -> bool) -> Option<Checked> {
    let projects = source(file);
    let mut checked = Vec::with_capacity(repos.len());
    for repo in repos {
        if cancelled() {
            return None;
        }
        checked.push(projects.as_ref().and_then(|projects| {
            let root = root(repo).ok()?;
            let trusted = match projects.get(&root) {
                // Claude Code asks once per main checkout it does not know.
                None => false,
                Some(entry) => flag(entry)?,
            };
            Some(Verified { root, trusted })
        }));
    }
    (!cancelled()).then_some(Checked {
        recognized: projects.is_some(),
        repos: checked,
    })
}
