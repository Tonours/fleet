use super::*;
use crate::config::schema::{WorktreePolicy, env_name};
use std::ffi::CString;
use std::io::{Error, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;

const ENV_BYTES: u64 = 1024 * 1024;
const REMOTE_TIMEOUT_MS: u64 = 10_000;
const BUILTIN_CACHES: &[&str] = &[
    "**/node_modules",
    "packages/*/dist",
    "target",
    ".nx",
    ".husky/_",
];
const TRASH_SUFFIX: &str = ".fleet-cache-trash";

/// `**/<name>` is a folder of that name at any depth, never a file.
fn path_matches(pattern: &str, path: &str, folder: bool) -> bool {
    if let Some(name) = pattern.strip_prefix("**/") {
        return folder && path.rsplit('/').next() == Some(name);
    }
    let parts = path.split('/').collect::<Vec<_>>();
    let expected = pattern.split('/').collect::<Vec<_>>();
    parts.len() == expected.len()
        && expected.iter().zip(parts).all(|(pattern, part)| {
            pattern
                .split_once('*')
                .map_or(*pattern == part, |(left, right)| {
                    part.strip_prefix(left)
                        .is_some_and(|rest| rest.ends_with(right))
                })
        })
}

fn metadata_in(root: &Path, path: &str) -> std::io::Result<fs::Metadata> {
    let mut cursor = root.to_path_buf();
    let root_info = fs::symlink_metadata(root)?;
    if !root_info.is_dir() {
        return Err(Error::other("worktree is not a local directory"));
    }
    let dev = root_info.dev();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() || matches!(part, "." | "..") || part.eq_ignore_ascii_case(".git") {
            break;
        }
        cursor.push(part);
        let metadata = fs::symlink_metadata(&cursor)?;
        let kind = metadata.file_type();
        if metadata.dev() != dev || kind.is_symlink() {
            break;
        }
        if parts.peek().is_none() && (kind.is_dir() || kind.is_file()) {
            return Ok(metadata);
        }
        if !kind.is_dir() {
            break;
        }
    }
    Err(Error::other("path is not a local file or directory"))
}

fn safe_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        metadata.is_dir()
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.permissions().mode() & 0o077 == 0
    })
}

pub(super) fn valid_note(dir: &str) -> bool {
    let Ok(file) = open_nofollow(&note_path(dir)) else {
        return false;
    };
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return false;
    }
    let mut bytes = Vec::new();
    file.take(ENV_BYTES).read_to_end(&mut bytes).is_ok()
        && !js_trim(&String::from_utf8_lossy(&bytes)).is_empty()
}

fn open_dir(path: &str) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn same_directory(path: &str, dir: &fs::File) -> bool {
    matches!((fs::symlink_metadata(path), dir.metadata()), (Ok(current), Ok(pinned))
        if current.is_dir() && current.ino() == pinned.ino() && current.dev() == pinned.dev())
}

fn env_bytes(root: &fs::File, name: &str) -> std::io::Result<Vec<u8>> {
    let file = open_at(root, name, libc::O_RDONLY | libc::O_NONBLOCK)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > ENV_BYTES {
        return Err(Error::other("expected a bounded regular file"));
    }
    let mut bytes = Vec::new();
    file.take(ENV_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > ENV_BYTES {
        return Err(Error::other("expected a bounded regular file"));
    }
    Ok(bytes)
}

fn publish_env(stage: &fs::File, dir: &fs::File, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = format!(".fleet-env-{}", ulid(now_ms()));
    let temp = CString::new(temporary.as_str())?;
    let dest = CString::new(name)?;
    let stage_fd = stage.as_raw_fd();
    let dir_fd = dir.as_raw_fd();
    let fd = unsafe {
        libc::openat(
            stage_fd,
            temp.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    let mut file = unsafe { fs::File::from_raw_fd(fd) };
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            if unsafe { libc::linkat(stage_fd, temp.as_ptr(), dir_fd, dest.as_ptr(), 0) } == 0 {
                Ok(())
            } else {
                let error = Error::last_os_error();
                if error.kind() == ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        });
    let removed = unlink_at(stage, &temporary);
    result.and(removed)
}

/// Whether deleting this folder would delete what is mounted in it. A folder
/// that cannot be resolved counts, one that is gone does not.
pub(in crate::daemon) async fn holds_mount(path: impl Into<PathBuf>) -> bool {
    let path = path.into();
    tokio::task::spawn_blocking(move || match fs::canonicalize(path) {
        Ok(found) => contains_mount(&found),
        Err(error) => error.kind() != ErrorKind::NotFound,
    })
    .await
    .unwrap_or(true)
}

#[cfg(target_os = "macos")]
pub(super) fn contains_mount(root: &Path) -> bool {
    use std::ffi::OsStr;
    use std::mem::{MaybeUninit, size_of};
    use std::os::unix::ffi::OsStrExt;

    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if !(1..=4096).contains(&count) {
        return true;
    }
    let mut mounts = vec![MaybeUninit::<libc::statfs>::uninit(); count as usize + 16];
    let bytes = (mounts.len() * size_of::<libc::statfs>()) as libc::c_int;
    let read = unsafe { libc::getfsstat(mounts.as_mut_ptr().cast(), bytes, libc::MNT_NOWAIT) };
    if read <= 0 || read as usize >= mounts.len() {
        return true;
    }
    mounts.into_iter().take(read as usize).any(|entry| {
        let entry = unsafe { entry.assume_init() };
        let name = entry.f_mntonname.map(|byte| byte as u8);
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len());
        let name = OsStr::from_bytes(&name[..end]);
        Path::new(name).starts_with(root)
    })
}

#[cfg(target_os = "linux")]
pub(super) fn contains_mount(root: &Path) -> bool {
    fs::read("/proc/self/mountinfo").map_or(true, |table| mounted_below(&table, root))
}

/// Whether a mount point of a `mountinfo` table is `root` or below it. A table
/// that is empty or has a line it cannot read counts as holding one.
#[cfg(target_os = "linux")]
fn mounted_below(table: &[u8], root: &Path) -> bool {
    let mut lines = table
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .peekable();
    lines.peek().is_none()
        || lines.any(|line| mount_point(line).is_none_or(|point| point.starts_with(root)))
}

/// Field 5 of a `mountinfo` line.
#[cfg(target_os = "linux")]
pub(in crate::daemon) fn mount_point(line: &[u8]) -> Option<PathBuf> {
    mount_field(line, 4).filter(|point| point.is_absolute())
}

/// The path at `index`, from 0, of a `mountinfo` line. The kernel writes
/// space, tab, newline and backslash as three octal digits.
#[cfg(target_os = "linux")]
pub(in crate::daemon) fn mount_field(line: &[u8], index: usize) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let field = line.split(|byte| *byte == b' ').nth(index)?;
    let mut point = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&byte, after)) = rest.split_first() {
        if byte != b'\\' {
            point.push(byte);
            rest = after;
            continue;
        }
        let (digits, after) = after.split_at_checked(3)?;
        let code = digits.iter().try_fold(0, |code, digit| {
            matches!(digit, b'0'..=b'7').then(|| code * 8 + u32::from(digit - b'0'))
        })?;
        point.push(u8::try_from(code).ok()?);
        rest = after;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(point)))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn contains_mount(_root: &Path) -> bool {
    true
}

fn env_stage_path(dir: &str) -> PathBuf {
    PathBuf::from(format!("{dir}.fleet-env-staging"))
}

fn private_cache_dir(path: &Path) -> bool {
    let created = fs::DirBuilder::new().mode(0o700).create(path);
    !created.is_err_and(|error| error.kind() != ErrorKind::AlreadyExists) && safe_dir(path)
}

fn trash_path(dir: &str) -> PathBuf {
    PathBuf::from(format!("{dir}{TRASH_SUFFIX}"))
}

#[derive(Debug)]
pub(super) struct Cache {
    path: String,
    device: u64,
    inode: u64,
}

impl Cache {
    fn new(root: &Path, path: &str) -> Option<Self> {
        if path.contains('\u{fffd}')
            || path
                .split('/')
                .any(|name| env_name(&name.to_ascii_lowercase()))
        {
            return None;
        }
        let metadata = metadata_in(root, path).ok()?;
        Some(Self {
            path: path.to_string(),
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }

    fn still_at(&self, root: &Path) -> bool {
        metadata_in(root, &self.path)
            .is_ok_and(|metadata| metadata.dev() == self.device && metadata.ino() == self.inode)
    }
}

#[derive(Default)]
pub(super) struct IgnoredDisposal {
    caches: Vec<Cache>,
    env_files: Vec<String>,
}

impl IgnoredDisposal {
    pub(super) fn unchanged(&self, repo: &str, dir: &str) -> bool {
        self.caches
            .iter()
            .all(|cache| cache.still_at(Path::new(dir)))
            && self
                .env_files
                .iter()
                .all(|name| env_matches(repo, dir, name))
    }
}

fn env_matches(repo: &str, dir: &str, name: &str) -> bool {
    matches!(
        (
            open_dir(repo).and_then(|root| env_bytes(&root, name)),
            open_dir(dir).and_then(|root| env_bytes(&root, name))
        ),
        (Ok(template), Ok(copy)) if template == copy
    )
}

pub(super) fn ignored_paths(status: &str) -> impl Iterator<Item = &str> {
    status.split('\0').filter_map(|row| row.strip_prefix("!! "))
}

pub(super) fn dirty_status(status: &str) -> impl Iterator<Item = &str> {
    status
        .split('\0')
        .filter(|row| !row.is_empty() && !row.starts_with("!! "))
}

fn is_object_id(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

static CACHE_TRASH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn trash_lock() -> tokio::sync::MutexGuard<'static, ()> {
    CACHE_TRASH.blocking_lock()
}

fn sweep_cache_trash(path: &Path) -> std::io::Result<()> {
    if !safe_dir(path) {
        return Ok(());
    }
    for marker in fs::read_dir(path)? {
        let marker = marker?;
        let name = marker.file_name();
        let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".owned")) else {
            continue;
        };
        if id.len() != 26 || !id.bytes().all(|b| ID_CHARS.contains(&b)) {
            continue;
        }
        let mark = marker.path();
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&mark)?;
        if !file.metadata()?.is_file() {
            continue;
        }
        let mut proof = String::new();
        file.take(128).read_to_string(&mut proof)?;
        let target = path.join(id);
        match fs::symlink_metadata(&target) {
            Ok(metadata) if proof == format!("{} {}", metadata.dev(), metadata.ino()) => {
                if metadata.is_dir() {
                    let canonical = fs::canonicalize(&target)?;
                    if contains_mount(&canonical) {
                        continue;
                    }
                    fs::remove_dir_all(&target)?;
                } else if metadata.is_file() {
                    fs::remove_file(&target)?;
                } else {
                    continue;
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let _detaching = trash_lock();
                if fs::symlink_metadata(&target).is_ok() {
                    continue;
                }
                let _ = fs::remove_file(mark);
                continue;
            }
            _ => continue,
        }
        let _ = fs::remove_file(mark);
    }
    let _ = fs::remove_dir(path);
    Ok(())
}

fn cache_receipt(trash: &Path, cache: &Cache) -> std::io::Result<PathBuf> {
    let id = ulid(now_ms()).to_ascii_lowercase();
    let mark = trash.join(format!("{id}.owned"));
    let mut proof = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(mark)?;
    write!(proof, "{} {}", cache.device, cache.inode)?;
    proof.sync_all()?;
    fs::File::open(trash)?.sync_all()?;
    fs::File::open(
        trash
            .parent()
            .ok_or_else(|| Error::other("cache trash has no parent"))?,
    )?
    .sync_all()?;
    Ok(trash.join(id))
}

impl Threads {
    pub(super) fn worktree_policy(&self, thread: &ThreadRecord) -> WorktreePolicy {
        self.projects
            .get(&thread.project)
            .map_or_else(WorktreePolicy::default, |project| project.worktree.clone())
    }

    pub(super) async fn seed_env(&self, thread: &ThreadRecord, policy: &WorktreePolicy) {
        if policy.env_files.is_empty() || thread.kind == ThreadKind::Discussion {
            return;
        }
        let Some(repo) = thread.repo.as_deref() else {
            return;
        };
        let result = async {
            let repo_root = open_dir(repo).map_err(|_| "cannot open environment repository")?;
            let worktree = open_dir(&thread.dir).map_err(|_| "cannot open environment worktree")?;
            self.worktree_identity(repo, &thread.dir, GIT_TIMEOUT_MS)
                .await?;
            let source = self.env_sources(repo, policy).await?;
            if source.is_empty() {
                return Ok::<(), String>(());
            }
            let target = self.ignored(&thread.dir, &policy.env_files).await?;
            if !same_directory(repo, &repo_root) || !same_directory(&thread.dir, &worktree) {
                return Err("environment directory moved".into());
            }
            let stage_path = env_stage_path(&thread.dir);
            if !private_cache_dir(&stage_path) {
                return Err("cannot create a private environment staging directory".into());
            }
            let stage = open_dir(&stage_path.to_string_lossy())
                .map_err(|_| "cannot open environment staging directory")?;
            let files = policy.env_files.clone();
            let repo = repo.to_owned();
            let dir = thread.dir.clone();
            tokio::task::spawn_blocking(move || {
                if !same_directory(&repo, &repo_root) || !same_directory(&dir, &worktree) {
                    let _ = fs::remove_dir(stage_path);
                    return Err("environment directory moved".into());
                }
                let mut failed = false;
                for name in files
                    .iter()
                    .filter(|name| source.contains(*name) && target.contains(*name))
                {
                    match env_bytes(&repo_root, name) {
                        Ok(bytes) => {
                            failed |= publish_env(&stage, &worktree, name, &bytes).is_err()
                        }
                        Err(error) if error.kind() == ErrorKind::NotFound => {}
                        Err(_) => failed = true,
                    }
                }
                let _ = fs::remove_dir(stage_path);
                if failed {
                    Err("cannot safely prepare all environment files".into())
                } else {
                    Ok(())
                }
            })
            .await
            .map_err(|e| e.to_string())?
        }
        .await;
        if result.is_err() {
            self.log(&format!(
                "thread {}: could not safely prepare its environment files",
                thread.id
            ));
        }
    }

    async fn env_sources(
        &self,
        repo: &str,
        policy: &WorktreePolicy,
    ) -> Result<HashSet<String>, String> {
        if policy.env_files.is_empty()
            || self
                .git_at(
                    repo,
                    &["rev-parse", "--is-bare-repository"],
                    false,
                    GIT_TIMEOUT_MS,
                )
                .await?
                .trim()
                == "true"
        {
            return Ok(HashSet::new());
        }
        if !fs::symlink_metadata(repo).is_ok_and(|metadata| metadata.is_dir()) {
            return Err("environment repository is not a local directory".into());
        }
        self.ignored(repo, &policy.env_files).await
    }

    pub(super) async fn safe_caches<'a>(
        &self,
        dir: &str,
        status: &str,
        patterns: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<Cache>, String> {
        let root = Path::new(dir);
        let patterns = patterns.into_iter().collect::<Vec<_>>();
        let mut found = Vec::new();
        for path in ignored_paths(status) {
            // Git ends the name of a folder with a slash, and lists each file of one that is
            // ignored from within, such as `.husky/_`.
            let cache = path
                .match_indices('/')
                .map(|(end, _)| (&path[..end], true))
                .chain([(path, false)])
                .find(|(prefix, folder)| {
                    patterns
                        .iter()
                        .any(|pattern| path_matches(pattern, prefix, *folder))
                })
                .map(|(prefix, _)| prefix);
            let unsaved = |cache: &&str| {
                dirty_status(status).any(|row| {
                    row.get(3..).is_some_and(|dirty| {
                        dirty
                            .strip_prefix(*cache)
                            .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
                    })
                })
            };
            // An env file inside a cache keeps it, as it keeps the worktree.
            let holds_env = |cache: &&str| {
                ignored_paths(status).any(|other| {
                    other.strip_prefix(*cache).is_some_and(|tail| {
                        tail.starts_with('/')
                            && tail
                                .split('/')
                                .any(|name| env_name(&name.to_ascii_lowercase()))
                    })
                })
            };
            if let Some(cache) =
                cache.filter(|cache| !found.contains(cache) && !unsaved(cache) && !holds_env(cache))
            {
                found.push(cache);
            }
        }
        let mut caches = Vec::new();
        for cache in found.into_iter().filter_map(|path| Cache::new(root, path)) {
            if fs::symlink_metadata(root.join(&cache.path).join(".git")).is_ok() {
                continue;
            }
            let tracked = self
                .git_at(
                    dir,
                    &["--literal-pathspecs", "ls-files", "-z", "--", &cache.path],
                    true,
                    GIT_TIMEOUT_MS,
                )
                .await?;
            if tracked.is_empty() {
                caches.push(cache);
            }
        }
        Ok(caches)
    }

    pub(super) async fn saved_ignored(
        &self,
        repo: &str,
        dir: &str,
        status: &str,
        policy: &WorktreePolicy,
    ) -> Result<Result<IgnoredDisposal, String>, String> {
        let entries = ignored_paths(status).collect::<Vec<_>>();
        let mut env_files = Vec::new();
        if entries.is_empty() {
            return Ok(Ok(IgnoredDisposal {
                caches: Vec::new(),
                env_files,
            }));
        }
        let caches = self
            .safe_caches(
                dir,
                status,
                BUILTIN_CACHES
                    .iter()
                    .copied()
                    .chain(policy.sleep_caches.iter().map(String::as_str)),
            )
            .await?;
        let source = self.env_sources(repo, policy).await?;
        for entry in entries {
            let path = entry.trim_end_matches('/');
            if path == "PLAN.md" || path == "docs/plan" || path.starts_with("docs/plan/") {
                continue;
            }
            if caches.iter().any(|cache| {
                (path == cache.path
                    || path
                        .strip_prefix(&cache.path)
                        .is_some_and(|tail| tail.starts_with('/')))
                    && cache.still_at(Path::new(dir))
            }) {
                continue;
            }
            if source.contains(path) && env_matches(repo, dir, path) {
                env_files.push(path.to_string());
                continue;
            }
            let purpose = if path
                .split('/')
                .any(|name| env_name(&name.to_ascii_lowercase()))
            {
                "local environment file"
            } else {
                "ignored local files"
            };
            let name = short(&path.replace(char::is_control, " "));
            return Ok(Err(format!("{purpose}: {name}")));
        }
        Ok(Ok(IgnoredDisposal { caches, env_files }))
    }

    pub(super) async fn published(
        &self,
        repo: &str,
        thread: &ThreadRecord,
        head: &str,
    ) -> Result<bool, String> {
        let origin_err =
            || "cannot verify origin (check connectivity and authentication)".to_string();
        let raw_url = self
            .git_at(
                repo,
                &["config", "--includes", "--get-all", "remote.origin.url"],
                false,
                GIT_TIMEOUT_MS,
            )
            .await
            .map_err(|_| origin_err())?;
        let trimmed_url = match raw_url.lines().next() {
            Some(first)
                if !first.starts_with('-') && raw_url.lines().all(|url| !url.is_empty()) =>
            {
                first
            }
            _ => return Err(origin_err()),
        };
        let is_relative_local = !trimmed_url.contains("://")
            && !Path::new(trimmed_url).is_absolute()
            && trimmed_url
                .split('/')
                .next()
                .is_none_or(|first| !first.contains(':'));
        let remote_url = if is_relative_local {
            Path::new(repo)
                .join(trimmed_url)
                .to_string_lossy()
                .into_owned()
        } else {
            trimmed_url.to_owned()
        };

        let scratch = match self.status_dir.as_deref() {
            Some(rt) => super::super::private_git::ScratchDir::create(rt),
            None => super::super::private_git::ScratchDir::create_ephemeral(),
        }
        .map_err(|_| origin_err())?;
        let scratch_str = scratch.0.to_string_lossy().into_owned();

        let branch = thread
            .branch
            .as_ref()
            .map(|branch| format!("refs/heads/{branch}"));
        let pr = thread
            .pr
            .as_ref()
            .filter(|pr| pr.number > 0)
            .map(|pr| format!("refs/pull/{}/head", pr.number));
        let base = thread
            .base
            .as_ref()
            .map(|base| format!("refs/heads/{}", base.trim_start_matches("origin/")));
        let selectors = branch
            .iter()
            .chain(base.iter())
            .chain(pr.iter())
            .map(String::as_str);
        // Run outside `repo` so repository-local sshCommand, uploadpack,
        // credential.helper, hooks, fsmonitor and protocol overrides cannot execute.
        let argv = [
            "-C",
            &scratch_str,
            "--no-pager",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.pager=cat",
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
            "-c",
            "protocol.http.allow=always",
            "-c",
            "protocol.ssh.allow=always",
            "-c",
            "protocol.git.allow=always",
            "-c",
            "protocol.file.allow=always",
            "ls-remote",
            "--upload-pack=git-upload-pack",
            "--",
            &remote_url,
            "HEAD",
        ]
        .into_iter()
        .chain(selectors)
        .map(str::to_string)
        .collect::<Vec<_>>();
        let mut env: Vec<(String, String)> = std::env::vars()
            .filter(|(key, _)| !key.starts_with("GIT_") || key == "GIT_SSH_COMMAND")
            .collect();
        env.extend([
            ("LC_ALL".into(), "C".into()),
            ("GIT_CEILING_DIRECTORIES".into(), scratch_str.clone()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GIT_ASKPASS".into(), "/usr/bin/false".into()),
            ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
            ("GIT_PAGER".into(), "cat".into()),
            ("PAGER".into(), "cat".into()),
        ]);
        let has_env_ssh = env
            .iter()
            .any(|(k, v)| k == "GIT_SSH_COMMAND" && !v.trim().is_empty());
        if !has_env_ssh {
            let ssh_args = [
                "-C",
                &scratch_str,
                "--no-pager",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.pager=cat",
                "config",
                "--includes",
                "--get",
                "core.sshCommand",
            ]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
            let ssh_opts = ExecOptions {
                health: self.storage.health_recorder(),
                timeout_ms: GIT_TIMEOUT_MS,
                max_buffer: READ_COMMAND_BYTES,
                env: Some(env.clone()),
                ..ExecOptions::default()
            };
            let has_owner_ssh = exec_file(&self.git, &ssh_args, &ssh_opts)
                .await
                .is_ok_and(|out| !out.stdout.trim().is_empty());
            if !has_owner_ssh {
                env.push(("GIT_SSH_COMMAND".into(), "ssh -o BatchMode=yes".into()));
            }
        }
        let options = ExecOptions {
            health: self.storage.health_recorder(),
            timeout_ms: REMOTE_TIMEOUT_MS,
            max_buffer: READ_COMMAND_BYTES,
            env: Some(env),
            ..ExecOptions::default()
        };
        let result = exec_file(&self.git, &argv, &options)
            .await
            .map_err(|error| {
                match error {
                    ExecError::Killed => "origin verification timed out",
                    ExecError::MaxBuffer => "origin returned too many refs",
                    _ => "cannot verify origin (check connectivity and authentication)",
                }
                .to_string()
            })?;
        drop(scratch);
        let oids = result
            .stdout
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter_map(|(oid, reference)| {
                (is_object_id(oid)
                    && (reference.starts_with("refs/heads/")
                        || pr.as_deref() == Some(reference)
                        || reference == "HEAD"))
                    .then_some(oid)
            })
            .collect::<HashSet<_>>();
        if oids.contains(head) {
            return Ok(true);
        }
        let mut local_env = prune::git_env(&thread.dir, true);
        local_env.extend([
            ("GIT_GRAFT_FILE".into(), "/dev/null".into()),
            ("GIT_NO_LAZY_FETCH".into(), "1".into()),
            ("GIT_ALLOW_PROTOCOL".into(), "fleet-none".into()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GIT_ASKPASS".into(), "/usr/bin/false".into()),
            ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
            ("GIT_PAGER".into(), "cat".into()),
            ("PAGER".into(), "cat".into()),
        ]);
        let local = ExecOptions {
            health: self.storage.health_recorder(),
            timeout_ms: GIT_TIMEOUT_MS,
            max_buffer: READ_COMMAND_BYTES,
            env: Some(local_env),
            ..ExecOptions::default()
        };
        for oid in oids {
            let args = [
                "-C",
                &thread.dir,
                "--no-pager",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.pager=cat",
                "-c",
                "protocol.allow=never",
                "--no-replace-objects",
                "merge-base",
                "--is-ancestor",
                head,
                oid,
            ]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
            if exec_file(&self.git, &args, &local).await.is_ok() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn delete_cache_trash(&self, path: PathBuf) {
        let log = Rc::clone(&self.log);
        tokio::task::spawn_local(async move {
            let result = tokio::task::spawn_blocking(move || sweep_cache_trash(&path)).await;
            if !matches!(result, Ok(Ok(()))) {
                log("cannot delete detached Fleet cache trash");
            }
        });
    }

    pub(super) fn recover_cache_trash(&self) -> CallResult<()> {
        for thread in self.storage.cache_cleanup_threads()? {
            let path = trash_path(&thread.dir);
            if safe_dir(&path) {
                self.delete_cache_trash(path);
            }
        }
        Ok(())
    }

    pub(super) async fn purge_sleep_cache(&self, thread: &ThreadRecord) -> CallResult<()> {
        let policy = self.worktree_policy(thread);
        let Some(repo) = thread
            .repo
            .as_deref()
            .filter(|_| !policy.sleep_caches.is_empty())
        else {
            return Ok(());
        };
        let Some(jobs) = self.jobs.borrow().clone() else {
            return Ok(());
        };
        let status = match self
            .worktree_status(repo, &thread.dir, GIT_TIMEOUT_MS)
            .await
        {
            Ok(status) => status,
            Err(_) => return Ok(()),
        };
        let caches = match self
            .safe_caches(
                &thread.dir,
                &status,
                policy.sleep_caches.iter().map(String::as_str),
            )
            .await
        {
            Ok(caches) if !caches.is_empty() => caches,
            _ => return Ok(()),
        };
        let root = Path::new(&thread.dir);
        let Ok(canonical) = fs::canonicalize(root) else {
            return Ok(());
        };
        if !fs::canonicalize(repo).is_ok_and(|shared| shared != canonical)
            || contains_mount(&canonical)
        {
            return Ok(());
        }
        let busy = || -> CallResult<bool> {
            Ok(self.halted()
                || self.storage.paused()?
                || !self.storage.thread(&thread.id)?.is_some_and(|current| {
                    current.state == ThreadState::Sleeping
                        && current.dir == thread.dir
                        && current.handover_from.is_none()
                })
                || self
                    .storage
                    .thread_sessions(&thread.id)?
                    .iter()
                    .any(|session| {
                        session.ended_at.is_none() || self.panes.has_survivors(&session.id)
                    })
                || !self.storage.pending_wakes(&thread.id)?.is_empty()
                || self.storage.waiting_handover(&thread.id)?.is_some()
                || jobs.busy_in(&thread.id, &canonical))
        };
        if busy()? {
            return Ok(());
        }
        let path = trash_path(&thread.dir);
        if !private_cache_dir(&path) {
            self.log(&format!(
                "thread {}: could not create its cache trash",
                thread.id
            ));
            return Ok(());
        }
        let Ok(trash_dir) = open_dir(&path.to_string_lossy()) else {
            return Ok(());
        };
        let Ok(mut marker) = jobs.mark_cache_purged(&thread.id).await else {
            self.log(&format!(
                "thread {}: could not record that setup is required",
                thread.id
            ));
            return Ok(());
        };
        // A sweep must not discard a receipt between fsync and rename.
        // Transfer the guard back to the daemon to recheck live state with
        // no suspension between that check and the directory moves.
        let trash = path.clone();
        let prepared = tokio::task::spawn_blocking(move || {
            let guard = trash_lock();
            let targets = caches
                .into_iter()
                .map(|cache| {
                    let target = cache_receipt(&trash, &cache)?;
                    Ok::<_, Error>((cache, target))
                })
                .collect::<Vec<_>>();
            (guard, targets)
        })
        .await
        .map_err(|e| CallError::other(e.to_string()))?;
        let (guard, targets) = prepared;
        if !busy()?
            && same_directory(&path.to_string_lossy(), &trash_dir)
            && safe_dir(&path)
            && jobs.needs_cache_setup(&thread.id)
            && fs::canonicalize(root).is_ok_and(|p| p == canonical)
            && !contains_mount(&canonical)
        {
            for target in targets {
                if target
                    .and_then(|(cache, dest)| {
                        if cache.still_at(root) {
                            fs::rename(root.join(cache.path), dest)?;
                            marker.keep();
                        }
                        Ok(())
                    })
                    .is_err()
                {
                    self.log(&format!("thread {}: could not detach a cache", thread.id));
                }
            }
        }
        drop(guard);
        self.delete_cache_trash(path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_keeps_the_receipt_of_a_cache_still_being_detached() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("worktree");
        fs::create_dir_all(root.join("target")).unwrap();
        let trash = temp.path().join("worktree.fleet-cache-trash");
        fs::DirBuilder::new().mode(0o700).create(&trash).unwrap();
        let cache = Cache::new(&root, "target").unwrap();
        let id = "0".repeat(26);
        let mark = trash.join(format!("{id}.owned"));
        let detaching = trash_lock();
        fs::write(&mark, format!("{} {}", cache.device, cache.inode)).unwrap();
        let sweeper = {
            let trash = trash.clone();
            std::thread::spawn(move || sweep_cache_trash(&trash))
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        fs::rename(root.join("target"), trash.join(&id)).unwrap();
        drop(detaching);
        sweeper.join().unwrap().unwrap();
        assert_eq!(trash.join(&id).exists(), mark.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_mount_table_names_the_mounts_at_and_below_a_folder_only() {
        let line = |point: &str| format!("36 35 98:0 / {point} rw,noatime - ext4 /dev/sda1 rw\n");
        let below = |points: &[&str]| {
            let table: String = points.iter().copied().map(line).collect();
            mounted_below(table.as_bytes(), Path::new("/w/my tree"))
        };
        assert!(!below(&["/", "/w", "/w/my\\040tree2", "/w/my"]));
        assert!(below(&["/", "/w/my\\040tree"]));
        assert!(below(&["/", "/w/my\\040tree/a\\134b"]));
        for unreadable in [
            "",
            "36 35 98:0 /\n",
            "36 35 98:0 / /w\\04 rw\n",
            "36 35 98:0 / /w\\999 rw\n",
            "36 35 98:0 / /w\\+12 rw\n",
            "36 35 98:0 / w rw\n",
        ] {
            assert!(
                mounted_below(unreadable.as_bytes(), Path::new("/w/my tree")),
                "{unreadable:?}"
            );
        }
        assert_eq!(
            mount_point(b"36 35 98:0 / /a\\011b\\012c\\134d rw"),
            Some(PathBuf::from("/a\tb\nc\\d"))
        );
    }

    /// Runs itself again in a mount namespace of its own, where it may mount.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_mount_is_seen_from_its_folder_and_the_ones_above() {
        const INSIDE: &str = "FLEET_TEST_MOUNT_NAMESPACE";
        if std::env::var_os(INSIDE).is_none() {
            let name = std::thread::current().name().unwrap().to_string();
            let output = std::process::Command::new("unshare")
                .args(["--user", "--map-root-user", "--mount"])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(INSIDE, "1")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && text.contains("1 passed"),
                "{text}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let mounted = root.join("work tree/deep");
        let beside = root.join("work tree2");
        fs::create_dir_all(&mounted).unwrap();
        fs::create_dir(&beside).unwrap();
        assert!(!contains_mount(&root));
        let mount = |args: &[&std::ffi::OsStr]| {
            assert!(
                std::process::Command::new(args[0])
                    .args(&args[1..])
                    .status()
                    .unwrap()
                    .success()
            );
        };
        mount(&[
            "mount".as_ref(),
            "-t".as_ref(),
            "tmpfs".as_ref(),
            "none".as_ref(),
            mounted.as_ref(),
        ]);
        assert!(contains_mount(&mounted));
        assert!(contains_mount(&root.join("work tree")));
        assert!(!contains_mount(&beside));

        mount(&["umount".as_ref(), mounted.as_ref()]);
        assert!(!contains_mount(&root));
    }

    #[test]
    fn a_cache_path_git_decoded_lossily_selects_no_directory() {
        let temp = tempfile::tempdir().unwrap();
        let lossy = "packages/bad\u{fffd}/node_modules";
        fs::create_dir_all(temp.path().join(lossy)).unwrap();
        fs::create_dir_all(temp.path().join("packages/app/node_modules")).unwrap();
        assert!(Cache::new(temp.path(), lossy).is_none());
        assert!(Cache::new(temp.path(), "packages/app/node_modules").is_some());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_blocking_receipt_holds_the_trash_lock_until_the_daemon_renames() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let trash = root.join("trash");
        fs::create_dir(&trash).unwrap();
        fs::create_dir(root.join("target")).unwrap();
        let cache = Cache::new(root, "target").unwrap();
        let (guard, dest) = tokio::task::spawn_blocking(move || {
            let guard = trash_lock();
            (guard, cache_receipt(&trash, &cache).unwrap())
        })
        .await
        .unwrap();
        assert!(CACHE_TRASH.try_lock().is_err());
        assert!(dest.with_extension("owned").exists());
        assert!(!dest.exists());
        fs::rename(root.join("target"), &dest).unwrap();
        drop(guard);
        assert!(dest.is_dir());
    }

    #[test]
    fn recovered_cache_trash_only_deletes_the_original_detached_entry() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("worktree");
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("target")).unwrap();
        fs::write(root.join("target/fixture"), "generated").unwrap();
        fs::create_dir(root.join("node_modules")).unwrap();
        let trash = temp.path().join("worktree.fleet-cache-trash");
        fs::DirBuilder::new().mode(0o700).create(&trash).unwrap();
        let cache = Cache::new(&root, "target").unwrap();
        fs::rename(
            root.join(&cache.path),
            cache_receipt(&trash, &cache).unwrap(),
        )
        .unwrap();
        let swapped = Cache::new(&root, "node_modules").unwrap();
        fs::rename(
            root.join(&swapped.path),
            cache_receipt(&trash, &swapped).unwrap(),
        )
        .unwrap();
        let original = fs::read_dir(&trash)
            .unwrap()
            .flatten()
            .find(|entry| entry.path().is_dir() && !entry.path().join("fixture").exists())
            .unwrap()
            .path();
        fs::rename(&original, temp.path().join("old")).unwrap();
        fs::create_dir(&original).unwrap();
        fs::write(original.join("saved"), "keep").unwrap();
        sweep_cache_trash(&trash).unwrap();
        let contents = fs::read_dir(&trash).unwrap().flatten().count();
        assert_eq!(contents, 2);
        assert_eq!(fs::read_to_string(original.join("saved")).unwrap(), "keep");
    }
}
