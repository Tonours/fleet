//! Private minimal `GIT_DIR` setup and bounded read-only git execution.
//!
//! Shared by `draft_change` and thread worktree status checks so git inspects
//! a worktree without reading repository configuration or executing commands
//! configured by the repository.

use crate::harness::run::AbortSignal;
use crate::peer::native::{kill, open_at_bytes};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File};
use std::future::Future;
use std::io::{self, ErrorKind, Read, Write};
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::{Instant, timeout, timeout_at};

const REAP_GRACE: Duration = Duration::from_millis(250);

pub(super) const MAX_PATH_BYTES: usize = 1024;
pub(super) const ID_FLAGS: &str = "--no-pager --no-optional-locks --no-replace-objects \
    -c advice.graftFileDeprecated=false -c core.hooksPath=/dev/null \
    -c core.fsmonitor=false -c core.pager=cat -c protocol.allow=never";
pub(super) const PRIV_FLAGS: &str =
    "--no-pager --no-optional-locks --no-replace-objects -c core.attributesFile=/dev/null";
pub(super) const STATUS_FLAGS: &str =
    "--no-pager --no-replace-objects -c core.attributesFile=/dev/null";
pub(super) const STATUS_BASE_FLAGS: &str = "--no-pager --no-replace-objects";
pub(super) const PRIV_BASE_FLAGS: &str = "--no-pager --no-optional-locks --no-replace-objects";
pub(super) const COMMON_ENV: &str = "LC_ALL=C GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GIT_ATTR_NOSYSTEM=1 GIT_TEMPLATE_DIR= GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 \
    GIT_ALLOW_PROTOCOL=fleet-none GIT_GRAFT_FILE=/dev/null GIT_TERMINAL_PROMPT=0 \
    GIT_ASKPASS=/usr/bin/false SSH_ASKPASS_REQUIRE=never GIT_PAGER=cat PAGER=cat";

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) type Env = Vec<(OsString, OsString)>;

pub(super) enum GitRaw {
    Exited(Option<i32>, Vec<u8>, Vec<u8>),
    Truncated(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GitExecError {
    Cancelled,
    TimedOut,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FsError {
    Gone,
    IndexTooLarge,
    Unavailable,
}

/// Inputs for building a private minimal `GIT_DIR` inside a scratch directory.
pub(super) struct PrivateGitConfig<'a> {
    pub gitdir: &'a Path,
    pub common: &'a Path,
    pub head: &'a str,
    pub sha256: bool,
    pub global_ignore: Option<&'a Path>,
    pub global_attributes: Option<&'a Path>,
    /// Whether `core.sparseCheckout = true` is set in the private config.
    pub sparse_checkout: bool,
    /// Extra validated lines placed inside `[core]` (for example `autocrlf` or `eol`).
    pub extra_core: &'a str,
    /// Whether to copy `common/info/attributes` into the private `GIT_DIR`.
    pub copy_info_attributes: bool,
}

/// Result of [`setup_private_git`].
pub(super) struct PrivateGit {
    pub git_dir: PathBuf,
    pub exclude_file: PathBuf,
    pub attributes_file: PathBuf,
    pub exclude_partial: bool,
}

pub(super) fn sweep_runtime_dir(runtime_dir: &Path) {
    if !fs::symlink_metadata(runtime_dir).is_ok_and(|m| m.file_type().is_dir()) {
        return;
    }
    for e in fs::read_dir(runtime_dir).into_iter().flatten().flatten() {
        if e.file_name().as_bytes().starts_with(b"req-") && e.file_type().is_ok_and(|t| t.is_dir())
        {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Private 0700 per-request folder under a runtime directory, removed on drop.
pub(super) struct ScratchDir(pub(super) PathBuf);

impl ScratchDir {
    pub(super) fn create(runtime_dir: &Path) -> Result<Self, FsError> {
        let real_dir = |p| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir());
        match fs::symlink_metadata(runtime_dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if let Some(p) = runtime_dir.parent() {
                    let _ = fs::create_dir_all(p);
                }
                if let Err(e) = mkdir700(runtime_dir)
                    && !real_dir(runtime_dir)
                {
                    return Err(e);
                }
            }
            Ok(m) if m.file_type().is_dir() => {}
            _ => return Err(FsError::Unavailable),
        }
        let _ = open_dir_nofollow(runtime_dir)
            .map_err(|_| FsError::Unavailable)?
            .set_permissions(fs::Permissions::from_mode(0o700));
        let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = runtime_dir.join(format!(
            "req-{}-{seq}-{}",
            std::process::id(),
            crate::ids::uuid_v4()
        ));
        mkdir700(&path)?;
        Ok(Self(path))
    }

    pub(super) fn create_ephemeral() -> Result<Self, FsError> {
        let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fleet-privgit-{}-{seq}-{}",
            std::process::id(),
            crate::ids::uuid_v4()
        ));
        mkdir700(&path)?;
        Ok(Self(path))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn mkdir700(path: &Path) -> Result<(), FsError> {
    DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|_| FsError::Unavailable)
}

pub(super) fn write_private(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    mtime: Option<SystemTime>,
) -> Result<(), FsError> {
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(|_| FsError::Unavailable)?;
    f.write_all(bytes).map_err(|_| FsError::Unavailable)?;
    if let Some(t) = mtime {
        let _ = f.set_modified(t);
    }
    Ok(())
}

pub(super) fn open_dir_nofollow(path: &Path) -> Result<File, FsError> {
    let mut o = File::options();
    o.read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    o.open(path).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            FsError::Gone
        } else {
            FsError::Unavailable
        }
    })
}

pub(super) fn read_fd_bounded(
    file: File,
    max: u64,
) -> io::Result<(Vec<u8>, bool, Option<SystemTime>)> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not regular"));
    }
    if meta.len() > max {
        return Err(ErrorKind::FileTooLarge.into());
    }
    let (mtime, exec) = (meta.modified().ok(), meta.permissions().mode() & 0o111 != 0);
    let mut buf = Vec::with_capacity((meta.len() as usize).min(64 * 1024));
    file.take(max + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > max {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok((buf, exec, mtime))
}

pub(super) fn read_at_opt(
    dir: &File,
    name: &[u8],
    max: u64,
) -> Result<Option<(Vec<u8>, Option<SystemTime>)>, FsError> {
    match open_at_bytes(dir, name, libc::O_RDONLY | libc::O_NONBLOCK)
        .and_then(|f| read_fd_bounded(f, max))
    {
        Ok((b, _, mtime)) => Ok(Some((b, mtime))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) if e.kind() == ErrorKind::FileTooLarge => Err(FsError::IndexTooLarge),
        Err(_) => Err(FsError::Unavailable),
    }
}

pub(super) fn safe_rel_segments(rel: &[u8]) -> Option<Vec<&[u8]>> {
    let segs: Vec<&[u8]> = rel.split(|&b| b == b'/').collect();
    let ok = |s: &&[u8]| {
        !s.is_empty()
            && *s != b"."
            && *s != b".."
            && !s.eq_ignore_ascii_case(b".git")
            && !s.contains(&0)
    };
    (!segs.is_empty() && segs.iter().all(ok)).then_some(segs)
}

pub(super) fn copy_shared_index(
    real_fd: &File,
    gd: &Path,
    idx: &[u8],
    sha256: bool,
    rem: u64,
) -> Result<(), FsError> {
    let oid_len = if sha256 { 32 } else { 20 };
    if idx.len() < 12 + oid_len * 2 {
        return Ok(());
    }
    let limit = idx.len() - oid_len;
    let (mut pos, mut tries) = (limit.saturating_sub(8 + oid_len), 0usize);
    loop {
        if &idx[pos..pos + 4] == b"link"
            && let Ok(raw_len) = idx[pos + 4..pos + 8].try_into()
        {
            let ext_len = u32::from_be_bytes(raw_len) as usize;
            let oid = &idx[pos + 8..pos + 8 + oid_len];
            if ext_len >= oid_len && pos + 8 + ext_len <= limit && oid.iter().any(|&b| b != 0) {
                let mut name = String::from("sharedindex.");
                for &b in oid {
                    let _ = write!(name, "{b:02x}");
                }
                if let Some((sb, smtime)) = read_at_opt(real_fd, name.as_bytes(), rem)? {
                    return write_private(&gd.join(&name), &sb, 0o600, smtime);
                }
                tries += 1;
                if tries >= 4 {
                    return Ok(());
                }
            }
        }
        if pos == 0 {
            return Ok(());
        }
        pos -= 1;
    }
}

pub(super) fn setup_private_git(
    scratch: &Path,
    spec: &PrivateGitConfig<'_>,
) -> Result<PrivateGit, FsError> {
    let (gd, gd_info, obj_info) = (
        scratch.join("git"),
        scratch.join("git/info"),
        scratch.join("git/objects/info"),
    );
    for sub in [
        gd.as_path(),
        &gd.join("refs"),
        &gd.join("objects"),
        &obj_info,
        &gd_info,
    ] {
        mkdir700(sub)?;
    }
    let real_objs = spec.common.join("objects");
    let alt_b = real_objs.as_os_str().as_bytes();
    if alt_b.contains(&b'\n') {
        return Err(FsError::Unavailable);
    }
    write_private(
        &obj_info.join("alternates"),
        &[alt_b, b"\n"].concat(),
        0o600,
        None,
    )?;
    write_private(
        &gd.join("HEAD"),
        format!("{}\n", spec.head).as_bytes(),
        0o600,
        None,
    )?;
    let ext = if spec.sha256 {
        "[extensions]\n\tobjectFormat = sha256\n"
    } else {
        ""
    };
    let sparse = if spec.sparse_checkout {
        "\tsparseCheckout = true\n"
    } else {
        ""
    };
    let cfg = format!(
        "[core]\n\trepositoryformatversion = {}\n\tbare = false\n\tquotePath = false\n{sparse}\tfsmonitor = false\n\tuntrackedCache = false\n\thooksPath = /dev/null\n\tpager = cat\n{}{ext}[advice]\n\tsparseIndexExpanded = false\n\tgraftFileDeprecated = false\n[protocol]\n\tallow = never\n",
        usize::from(spec.sha256),
        spec.extra_core,
    );
    write_private(&gd.join("config"), cfg.as_bytes(), 0o600, None)?;
    let real_fd = open_dir_nofollow(spec.gitdir)?;
    let rem = 64 * 1024 * 1024u64;
    if let Some((idx, mtime)) = read_at_opt(&real_fd, b"index", rem)? {
        write_private(&gd.join("index"), &idx, 0o600, mtime)?;
        copy_shared_index(
            &real_fd,
            &gd,
            &idx,
            spec.sha256,
            rem.saturating_sub(idx.len() as u64),
        )?;
    }
    let mut excl = Vec::new();
    let mut attrs = Vec::new();
    let mut exclude_partial = false;
    read_optional_rule_file(spec.global_ignore, &mut excl, &mut exclude_partial);
    read_optional_rule_file(spec.global_attributes, &mut attrs, &mut exclude_partial);
    let common_fd = open_dir_nofollow(spec.common)?;
    match open_at_bytes(&common_fd, b"info", libc::O_RDONLY | libc::O_DIRECTORY) {
        Ok(fd) => {
            match read_at_opt(&fd, b"exclude", 256 * 1024) {
                Ok(Some((b, _))) => write_private(&gd_info.join("exclude"), &b, 0o600, None)?,
                Ok(None) => {}
                Err(_) => exclude_partial = true,
            }
            if spec.copy_info_attributes {
                match read_at_opt(&fd, b"attributes", 256 * 1024) {
                    Ok(Some((b, _))) => {
                        write_private(&gd_info.join("attributes"), &b, 0o600, None)?
                    }
                    Ok(None) => {}
                    Err(_) => exclude_partial = true,
                }
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => exclude_partial = true,
    }
    let exclude_file = scratch.join("exclude");
    write_private(&exclude_file, &excl, 0o600, None)?;
    let attributes_file = scratch.join("attributes");
    write_private(&attributes_file, &attrs, 0o600, None)?;
    Ok(PrivateGit {
        git_dir: gd,
        exclude_file,
        attributes_file,
        exclude_partial,
    })
}

fn read_optional_rule_file(path: Option<&Path>, out: &mut Vec<u8>, partial: &mut bool) {
    if let Some(p) = path.filter(|&p| p != Path::new("/dev/null")) {
        match File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC)
            .open(p)
            .and_then(|f| read_fd_bounded(f, 256 * 1024))
        {
            Ok((b, _, _)) => {
                out.extend_from_slice(&b);
                if !out.is_empty() && !out.ends_with(b"\n") {
                    out.push(b'\n');
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(_) => *partial = true,
        }
    }
}

pub(super) fn is_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

pub(super) fn priv_env(gd: &Path, wt: &Path) -> Env {
    let (idx, objs) = (gd.join("index"), gd.join("objects"));
    git_env(
        COMMON_ENV,
        &[
            ("GIT_DIR", gd.as_os_str()),
            ("GIT_OBJECT_DIRECTORY", objs.as_os_str()),
            ("GIT_INDEX_FILE", idx.as_os_str()),
            ("GIT_WORK_TREE", wt.as_os_str()),
        ],
    )
}

pub(super) fn git_env(pairs: &str, extra: &[(&str, &OsStr)]) -> Env {
    let path = std::env::var_os("PATH")
        .unwrap_or_else(|| "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin".into());
    let mut env = vec![("PATH".into(), path)];
    env.extend(
        pairs
            .split_whitespace()
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.into(), v.into())),
    );
    env.extend(extra.iter().map(|&(k, v)| (k.into(), v.to_owned())));
    env
}

pub(super) fn global_ignore_env(scratch: &Path) -> Env {
    let mut env = git_env(
        "LC_ALL=C GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 GIT_PAGER=cat PAGER=cat",
        &[("GIT_CEILING_DIRECTORIES", scratch.as_os_str())],
    );
    env.extend(
        ["HOME", "XDG_CONFIG_HOME"]
            .into_iter()
            .filter_map(|k| std::env::var_os(k).map(|v| (k.into(), v))),
    );
    env
}

pub(super) fn default_global_ignore() -> Option<PathBuf> {
    default_git_config_file("ignore")
}

pub(super) fn default_global_attributes() -> Option<PathBuf> {
    default_git_config_file("attributes")
}

fn default_git_config_file(name: &str) -> Option<PathBuf> {
    let env_p = |k, sub: String| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(|d| PathBuf::from(d).join(sub))
    };
    env_p("XDG_CONFIG_HOME", format!("git/{name}"))
        .or_else(|| env_p("HOME", format!(".config/git/{name}")))
}

/// Parses `git config --path --get <key>` output and reports whether
/// configuration lookup failed (`partial`).
pub(super) fn parse_config_path_output(
    raw: GitRaw,
    default: Option<PathBuf>,
    base_dir: Option<&Path>,
) -> (Option<PathBuf>, bool) {
    let unset = match raw {
        GitRaw::Exited(Some(0), b, _) => {
            let raw = b.strip_suffix(b"\n").unwrap_or(&b);
            let path = (!raw.is_empty()).then(|| {
                let p = PathBuf::from(OsStr::from_bytes(raw));
                match base_dir {
                    Some(base) if !p.is_absolute() => base.join(p),
                    _ => p,
                }
            });
            return (path, false);
        }
        GitRaw::Exited(code, _, _) => code == Some(1),
        GitRaw::Truncated(_) => false,
    };
    let partial = !unset && (default.is_some() || base_dir.is_some());
    (default, partial)
}

/// Parses `git config --global --path --get core.excludesFile` output and
/// reports whether configuration lookup failed (`partial`).
pub(super) fn parse_global_ignore_output(raw: GitRaw) -> (Option<PathBuf>, bool) {
    parse_config_path_output(raw, default_global_ignore(), None)
}

/// Waits a moment for a killed child. One that the kernel still holds keeps
/// its permit, so stuck reads stay bounded, but no longer keeps the request.
pub(super) async fn reap(
    wait: impl Future<Output = ()> + Send + 'static,
    permit: Option<&Arc<OwnedSemaphorePermit>>,
) {
    let mut wait = Box::pin(wait);
    if timeout(REAP_GRACE, &mut wait).await.is_err() {
        let hold = permit.map(Arc::clone);
        tokio::spawn(async move {
            wait.await;
            drop(hold);
        });
    }
}

pub(super) struct GroupGuard(pub(super) Option<i32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(pgid) = self.0.take() {
            let _ = kill(-pgid, libc::SIGKILL);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_git_raw(
    git: &str,
    cwd: &Path,
    flags: &str,
    args: &[OsString],
    env: &Env,
    stdin_bytes: Option<&[u8]>,
    deadline: Instant,
    signal: Option<&AbortSignal>,
    permit: Option<&Arc<OwnedSemaphorePermit>>,
    max_bytes: usize,
) -> Result<GitRaw, GitExecError> {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_git_stream_err(
        git,
        cwd,
        flags,
        args,
        env,
        stdin_bytes,
        deadline,
        signal,
        permit,
        max_bytes,
        Some(&mut err),
        |chunk| {
            if out.len() + chunk.len() > max_bytes {
                out.extend_from_slice(&chunk[..max_bytes - out.len()]);
                ControlFlow::Break(())
            } else {
                out.extend_from_slice(chunk);
                ControlFlow::Continue(())
            }
        },
    )
    .await?;
    Ok(match code {
        Some(c) => GitRaw::Exited(Some(c), out, err),
        None => GitRaw::Truncated(out),
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_git_stream(
    git: &str,
    cwd: &Path,
    flags: &str,
    args: &[OsString],
    env: &Env,
    stdin_bytes: Option<&[u8]>,
    deadline: Instant,
    signal: Option<&AbortSignal>,
    permit: Option<&Arc<OwnedSemaphorePermit>>,
    max_err: usize,
    on_out: impl FnMut(&[u8]) -> ControlFlow<()>,
) -> Result<Option<i32>, GitExecError> {
    run_git_stream_err(
        git,
        cwd,
        flags,
        args,
        env,
        stdin_bytes,
        deadline,
        signal,
        permit,
        max_err,
        None,
        on_out,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_git_stream_err(
    git: &str,
    cwd: &Path,
    flags: &str,
    args: &[OsString],
    env: &Env,
    stdin_bytes: Option<&[u8]>,
    deadline: Instant,
    signal: Option<&AbortSignal>,
    permit: Option<&Arc<OwnedSemaphorePermit>>,
    max_err: usize,
    err_sink: Option<&mut Vec<u8>>,
    on_out: impl FnMut(&[u8]) -> ControlFlow<()>,
) -> Result<Option<i32>, GitExecError> {
    if Instant::now() >= deadline {
        return Err(GitExecError::TimedOut);
    }
    let mut cmd = Command::new(git);
    cmd.arg("-C")
        .arg(cwd)
        .args(flags.split_whitespace())
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(if stdin_bytes.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = crate::exec::spawn(&mut cmd)
        .await
        .map_err(|_| GitExecError::Unavailable)?;
    let guard = GroupGuard(child.id().and_then(|p| i32::try_from(p).ok()));
    let drain = timeout_at(
        deadline,
        drain_child(&mut child, stdin_bytes, max_err, err_sink, on_out),
    );
    let res = if let Some(sig) = signal {
        tokio::select! {
            biased;
            () = sig.wait_aborted() => Err(GitExecError::Cancelled),
            r = drain => r.unwrap_or(Err(GitExecError::TimedOut)),
        }
    } else {
        drain.await.unwrap_or(Err(GitExecError::TimedOut))
    };
    drop(guard);
    if !matches!(res, Ok(Some(_))) {
        let wait = async move {
            let _ = child.wait().await;
        };
        reap(wait, permit).await;
    }
    res
}

async fn drain_child(
    child: &mut Child,
    stdin_bytes: Option<&[u8]>,
    max_err: usize,
    mut err_sink: Option<&mut Vec<u8>>,
    mut on_out: impl FnMut(&[u8]) -> ControlFlow<()>,
) -> Result<Option<i32>, GitExecError> {
    let (Some(mut out_r), Some(mut err_r)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(GitExecError::Unavailable);
    };
    let mut in_w = child.stdin.take();
    let mut unsent = stdin_bytes.unwrap_or_default();
    if unsent.is_empty() {
        in_w = None;
    }
    let (mut err_n, mut o_open, mut e_open) = (0usize, true, true);
    let (mut ob, mut eb) = (vec![0u8; 16384], vec![0u8; 4096]);
    while o_open || e_open || in_w.is_some() {
        tokio::select! {
            r = async { in_w.as_mut().unwrap().write(unsent).await }, if in_w.is_some() => match r {
                Ok(0) | Err(_) => in_w = None,
                Ok(n) => {
                    unsent = &unsent[n..];
                    if unsent.is_empty() {
                        in_w = None;
                    }
                }
            },
            r = out_r.read(&mut ob), if o_open => match r {
                Ok(0) => o_open = false,
                Err(_) => return Err(GitExecError::Unavailable),
                Ok(n) if on_out(&ob[..n]).is_break() => return Ok(None),
                Ok(_) => {}
            },
            r = err_r.read(&mut eb), if e_open => match r {
                Ok(0) => e_open = false,
                Err(_) => return Err(GitExecError::Unavailable),
                Ok(n) => {
                    err_n += n;
                    if err_n > max_err {
                        return Ok(None);
                    }
                    if let Some(sink) = err_sink.as_deref_mut()
                        && sink.len() < 8192
                    {
                        let take = (8192 - sink.len()).min(n);
                        sink.extend_from_slice(&eb[..take]);
                    }
                }
            },
        }
    }
    child
        .wait()
        .await
        .map(|s| Some(s.code().unwrap_or(1)))
        .map_err(|_| GitExecError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reap_bounds_wait_without_permit() {
        let (_end, ended) = tokio::sync::oneshot::channel::<()>();
        tokio::time::timeout(
            Duration::from_secs(5),
            reap(
                async move {
                    let _ = ended.await;
                },
                None,
            ),
        )
        .await
        .expect("reap without permit must not wait forever");
    }
}
