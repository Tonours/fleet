//! Safe worktree status inspection via a private minimal `GIT_DIR`.
//!
//! Runs `git status` against a private `GIT_DIR` without reading repository
//! configuration or executing repository-configured commands, while preserving
//! clean detection for Git LFS pointers, `core.autocrlf`/`core.eol`, shared
//! indexes, sparse checkouts, submodules, SHA-256 repositories, global ignore
//! files and `info/exclude`.

use super::super::private_git::{
    COMMON_ENV, Env, FsError, GitExecError, GitRaw, ID_FLAGS, MAX_PATH_BYTES, PRIV_BASE_FLAGS,
    PrivateGitConfig, STATUS_BASE_FLAGS, ScratchDir, default_global_attributes,
    default_global_ignore, git_env, is_oid, mkdir700, open_dir_nofollow, os,
    parse_config_path_output, read_fd_bounded, run_git_raw, run_git_stream, safe_rel_segments,
    setup_private_git,
};
use crate::harness::run::READ_COMMAND_BYTES;
use crate::harness::trust_check::{LinkedWorktreeError, linked_worktree};
use crate::peer::native::open_at_bytes;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout_at};

pub(super) const STATUS_CONCURRENCY: usize = 4;
const MAX_SUBMODULE_DEPTH: usize = 8;
const MAX_POINTER_BYTES: u64 = 8 * 1024;
const MAX_LFS_POINTER_BYTES: u64 = 1024;
const MAX_TREE_ENTRY_BYTES: usize = 64 * 1024;

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LfsPointer {
    sha256: [u8; 32],
    hex: [u8; 64],
    size: u64,
}

struct StatusCtx<'a> {
    git: &'a str,
    scratch: &'a Path,
    deadline: Instant,
    timeout_ms: u64,
    permit: &'a Arc<OwnedSemaphorePermit>,
}

impl StatusCtx<'_> {
    fn map_exec(&self, err: GitExecError, what: &str) -> String {
        match err {
            GitExecError::TimedOut => format!("{what} timed out after {} ms", self.timeout_ms),
            GitExecError::Cancelled => format!("{what} cancelled"),
            GitExecError::Unavailable => format!("{what} failed"),
        }
    }
}

#[derive(Debug)]
pub(super) struct WorktreeStatus {
    pub(super) porcelain: String,
    pub(super) has_submodule: bool,
    pub(super) gitdir: PathBuf,
    pub(super) common: PathBuf,
}

/// Reads the porcelain-v1 NUL-delimited status and submodule presence of a
/// linked worktree using a private `GIT_DIR`, without running any command
/// configured by the repository.
#[allow(clippy::too_many_arguments)]
pub(super) async fn worktree_status_info(
    git: &str,
    runtime_dir: Option<&Path>,
    slots: &Arc<Semaphore>,
    repo: &str,
    dir: &str,
    timeout_ms: u64,
    health: Option<crate::health::Recorder>,
) -> Result<WorktreeStatus, String> {
    let span = health.as_ref().map(|h| h.command(git));
    let result = Box::pin(worktree_status_inner(
        git,
        runtime_dir,
        slots,
        repo,
        dir,
        timeout_ms,
    ))
    .await;
    if let Some(span) = span {
        let outcome = match &result {
            Ok(_) => crate::health::Outcome::Ok,
            Err(msg) if msg.contains("timed out") => crate::health::Outcome::Timeout,
            Err(_) => crate::health::Outcome::Failed,
        };
        span.finish(outcome);
    }
    result
}

/// Re-reads status on a worktree directory that was atomically moved aside,
/// using its already-verified `gitdir` and `common` paths and a private `GIT_DIR`.
#[allow(clippy::too_many_arguments)]
pub(super) async fn worktree_status_moved(
    git: &str,
    runtime_dir: Option<&Path>,
    slots: &Arc<Semaphore>,
    gitdir: &Path,
    common: &Path,
    moved_dir: &str,
    timeout_ms: u64,
    health: Option<crate::health::Recorder>,
) -> Result<WorktreeStatus, String> {
    let span = health.as_ref().map(|h| h.command(git));
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let result = match acquire_slot(slots, deadline, timeout_ms).await {
        Ok(permit) => {
            Box::pin(worktree_status_at_store(
                git,
                runtime_dir,
                &permit,
                gitdir.to_path_buf(),
                common.to_path_buf(),
                PathBuf::from(moved_dir),
                deadline,
                timeout_ms,
            ))
            .await
        }
        Err(e) => Err(e),
    };
    if let Some(span) = span {
        let outcome = match &result {
            Ok(_) => crate::health::Outcome::Ok,
            Err(msg) if msg.contains("timed out") => crate::health::Outcome::Timeout,
            Err(_) => crate::health::Outcome::Failed,
        };
        span.finish(outcome);
    }
    result
}

async fn acquire_slot(
    slots: &Arc<Semaphore>,
    deadline: Instant,
    timeout_ms: u64,
) -> Result<Arc<OwnedSemaphorePermit>, String> {
    match timeout_at(deadline, Arc::clone(slots).acquire_owned()).await {
        Ok(Ok(permit)) => Ok(Arc::new(permit)),
        Ok(Err(_)) => Err("worktree inspection unavailable".into()),
        Err(_) => Err(format!(
            "worktree inspection timed out after {timeout_ms} ms"
        )),
    }
}

async fn worktree_status_inner(
    git: &str,
    runtime_dir: Option<&Path>,
    slots: &Arc<Semaphore>,
    repo: &str,
    dir: &str,
    timeout_ms: u64,
) -> Result<WorktreeStatus, String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let permit = acquire_slot(slots, deadline, timeout_ms).await?;
    let repo_path = PathBuf::from(repo);
    let dir_path = PathBuf::from(dir);

    let wt = run_blocking(deadline, timeout_ms, &permit, {
        let dir_path = dir_path.clone();
        move |_| {
            linked_worktree(&repo_path, &dir_path).map_err(|e| match e {
                LinkedWorktreeError::Gone => "worktree directory is missing".to_string(),
                LinkedWorktreeError::Refused => {
                    "worktree is not registered in its repository".to_string()
                }
            })
        }
    })
    .await?;

    worktree_status_at_store(
        git,
        runtime_dir,
        &permit,
        wt.gitdir,
        wt.common,
        dir_path,
        deadline,
        timeout_ms,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn worktree_status_at_store(
    git: &str,
    runtime_dir: Option<&Path>,
    permit: &Arc<OwnedSemaphorePermit>,
    gitdir: PathBuf,
    common: PathBuf,
    dir_path: PathBuf,
    deadline: Instant,
    timeout_ms: u64,
) -> Result<WorktreeStatus, String> {
    let rt = runtime_dir.map(Path::to_path_buf);

    let (scratch, has_modules_dir) = run_blocking(deadline, timeout_ms, permit, {
        let gitdir = gitdir.clone();
        move |_| {
            let scratch = match rt.as_deref() {
                Some(rt) => ScratchDir::create(rt),
                None => ScratchDir::create_ephemeral(),
            }
            .map_err(|_| "cannot create private worktree status directory".to_string())?;
            let has_modules_dir = dir_has_entries(&gitdir.join("modules"))?;
            Ok((scratch, has_modules_dir))
        }
    })
    .await?;

    let (head, repo_cfg) = tokio::join!(
        resolve_head_raw(git, &dir_path, deadline, timeout_ms, permit),
        resolve_effective_repo_config(git, &dir_path, deadline, timeout_ms, permit),
    );
    let initial = Some((head?, repo_cfg?));
    let ctx = StatusCtx {
        git,
        scratch: &scratch.0,
        deadline,
        timeout_ms,
        permit,
    };
    let mut visited = HashSet::new();
    let (records, has_gitlinks) = inspect_store(
        &ctx,
        &dir_path,
        &gitdir,
        &common,
        true,
        None,
        initial,
        0,
        &mut visited,
    )
    .await?;

    let mut out = Vec::new();
    for rec in records {
        out.extend_from_slice(&rec);
        out.push(0);
    }
    Ok(WorktreeStatus {
        porcelain: String::from_utf8_lossy(&out).into_owned(),
        has_submodule: has_modules_dir || has_gitlinks,
        gitdir,
        common,
    })
}

fn dir_has_entries(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot inspect submodule store: {e}")),
        Ok(m) if !m.is_dir() => Ok(true),
        Ok(_) => {
            let mut entries =
                fs::read_dir(path).map_err(|e| format!("cannot inspect submodule store: {e}"))?;
            Ok(entries.next().is_some())
        }
    }
}

struct SafeRepoConfig {
    sparse_checkout: bool,
    extra_core: String,
    excludes_file: Option<PathBuf>,
    attributes_file: Option<PathBuf>,
}

#[allow(clippy::too_many_arguments)]
fn inspect_store<'a>(
    ctx: &'a StatusCtx<'a>,
    dir: &'a Path,
    gitdir: &'a Path,
    common: &'a Path,
    include_ignored: bool,
    expected_head: Option<&'a [u8]>,
    preloaded: Option<(String, SafeRepoConfig)>,
    depth: usize,
    visited: &'a mut HashSet<(u64, u64)>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(Vec<Vec<u8>>, bool), String>> + 'a>>
{
    Box::pin(async move {
        if depth > MAX_SUBMODULE_DEPTH {
            return Err("submodule nesting exceeds limit".into());
        }
        let dir_meta = fs::symlink_metadata(dir)
            .map_err(|e| format!("cannot inspect worktree directory: {e}"))?;
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            return Err("worktree directory is not a local directory".into());
        }
        if !visited.insert((dir_meta.dev(), dir_meta.ino())) {
            return Err("submodule cycle detected".into());
        }

        let (head, repo_cfg) = match preloaded {
            Some(pair) => pair,
            None => {
                let (head, repo_cfg) = tokio::join!(
                    resolve_head_raw(ctx.git, dir, ctx.deadline, ctx.timeout_ms, ctx.permit),
                    resolve_effective_repo_config(
                        ctx.git,
                        dir,
                        ctx.deadline,
                        ctx.timeout_ms,
                        ctx.permit
                    ),
                );
                let head = match head {
                    Ok(h) => h,
                    Err(_) if expected_head.is_some() => {
                        return Ok((vec![b" M HEAD".to_vec()], false));
                    }
                    Err(e) => return Err(e),
                };
                (head, repo_cfg?)
            }
        };
        if let Some(expected) = expected_head
            && head.as_bytes() != expected
        {
            return Ok((vec![b" M HEAD".to_vec()], false));
        }

        let sha256 = head.len() == 64;
        let sub_scratch = ctx.scratch.join(format!(
            "s-{depth}-{}",
            STORE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let priv_git = run_blocking(ctx.deadline, ctx.timeout_ms, ctx.permit, {
            let sub_scratch = sub_scratch.clone();
            let gitdir = gitdir.to_path_buf();
            let common = common.to_path_buf();
            let head = head.clone();
            move |_| {
                mkdir700(&sub_scratch)
                    .map_err(|_| "cannot prepare private git directory".to_string())?;
                setup_private_git(
                    &sub_scratch,
                    &PrivateGitConfig {
                        gitdir: &gitdir,
                        common: &common,
                        head: &head,
                        sha256,
                        global_ignore: repo_cfg.excludes_file.as_deref(),
                        global_attributes: repo_cfg.attributes_file.as_deref(),
                        sparse_checkout: repo_cfg.sparse_checkout,
                        extra_core: &repo_cfg.extra_core,
                        copy_info_attributes: true,
                    },
                )
                .map_err(|e| match e {
                    FsError::Gone => "worktree git directory is missing".to_string(),
                    FsError::IndexTooLarge => "worktree git index exceeds 64 MiB limit".to_string(),
                    FsError::Unavailable => "cannot prepare private git directory".to_string(),
                })
            }
        })
        .await?;
        if priv_git.exclude_partial {
            return Err("cannot read ignore or attribute rules".into());
        }

        let list_env = git_env(COMMON_ENV, &[]);
        let mut git_dir_arg = OsString::from("--git-dir=");
        git_dir_arg.push(&priv_git.git_dir);
        let mut work_tree_arg = OsString::from("--work-tree=");
        work_tree_arg.push(dir);
        let mut ex = OsString::from("core.excludesFile=");
        ex.push(&priv_git.exclude_file);
        let mut attr_cfg = OsString::from("core.attributesFile=");
        attr_cfg.push(&priv_git.attributes_file);
        let ignored_flag = if include_ignored {
            "--ignored=matching"
        } else {
            "--ignored=no"
        };
        let status_args = vec![
            git_dir_arg.clone(),
            work_tree_arg.clone(),
            OsString::from("-c"),
            OsString::from("core.fileMode=true"),
            OsString::from("-c"),
            ex,
            OsString::from("-c"),
            attr_cfg.clone(),
            OsString::from("status"),
            OsString::from("--porcelain"),
            OsString::from("-z"),
            OsString::from("--no-renames"),
            OsString::from("--ignore-submodules=dirty"),
            OsString::from("--untracked-files=all"),
            OsString::from(ignored_flag),
        ];

        let (status_res, gitlinks_res) = tokio::join!(
            run_git_raw(
                ctx.git,
                dir,
                STATUS_BASE_FLAGS,
                &status_args,
                &list_env,
                None,
                ctx.deadline,
                None,
                Some(ctx.permit),
                READ_COMMAND_BYTES,
            ),
            collect_gitlinks(ctx, dir, &git_dir_arg, &work_tree_arg, &list_env),
        );

        let status_bytes = match status_res.map_err(|e| ctx.map_exec(e, "git status"))? {
            GitRaw::Exited(Some(0), bytes, _) => bytes,
            GitRaw::Truncated(_) => return Err("git status output exceeded limit".into()),
            GitRaw::Exited(code, _, err) => {
                let msg = String::from_utf8_lossy(&err).trim().to_owned();
                if msg.is_empty() {
                    return Err(format!("git status failed (exit {})", code.unwrap_or(1)));
                }
                return Err(msg);
            }
        };
        let gitlinks = gitlinks_res?;

        let mut records: Vec<Vec<u8>> = status_bytes
            .split(|&b| b == 0)
            .filter(|rec| !rec.is_empty())
            .map(<[u8]>::to_vec)
            .collect();

        let m_paths: Vec<Vec<u8>> = records
            .iter()
            .filter_map(|rec| rec.strip_prefix(b" M ").filter(|p| !p.is_empty()))
            .map(<[u8]>::to_vec)
            .collect();
        if !m_paths.is_empty() {
            let clean_lfs = Box::pin(verify_clean_lfs(
                ctx,
                dir,
                common,
                &git_dir_arg,
                &work_tree_arg,
                &attr_cfg,
                &list_env,
                &m_paths,
            ))
            .await?;
            if !clean_lfs.is_empty() {
                records.retain(|rec| {
                    rec.strip_prefix(b" M ")
                        .is_none_or(|path| !clean_lfs.contains(path))
                });
            }
        }

        let mut has_active_submodule = false;
        if !gitlinks.is_empty() {
            let already_dirty: HashSet<Vec<u8>> = records
                .iter()
                .filter(|rec| !rec.starts_with(b"!! "))
                .filter_map(|rec| rec.get(3..))
                .map(<[u8]>::to_vec)
                .collect();
            for (expected_oid, sub_rel) in gitlinks {
                if already_dirty.contains(&sub_rel) {
                    has_active_submodule = true;
                    continue;
                }
                match inspect_submodule_entry(dir, &sub_rel)? {
                    SubmoduleEntry::Uninitialized => {}
                    SubmoduleEntry::Dirty => {
                        has_active_submodule = true;
                        let mut rec = Vec::with_capacity(3 + sub_rel.len());
                        rec.extend_from_slice(b" M ");
                        rec.extend_from_slice(&sub_rel);
                        records.push(rec);
                    }
                    SubmoduleEntry::Checkout {
                        path: sub_path,
                        gitdir: sub_gitdir,
                        common: sub_common,
                    } => {
                        has_active_submodule = true;
                        let (sub_records, _) = inspect_store(
                            ctx,
                            &sub_path,
                            &sub_gitdir,
                            &sub_common,
                            false,
                            Some(&expected_oid),
                            None,
                            depth + 1,
                            visited,
                        )
                        .await?;
                        if !sub_records.is_empty() {
                            let mut rec = Vec::with_capacity(3 + sub_rel.len());
                            rec.extend_from_slice(b" M ");
                            rec.extend_from_slice(&sub_rel);
                            records.push(rec);
                        }
                    }
                }
            }
        }

        Ok((records, has_active_submodule))
    })
}

fn map_exec(err: GitExecError, what: &str, timeout_ms: u64) -> String {
    match err {
        GitExecError::TimedOut => format!("{what} timed out after {timeout_ms} ms"),
        GitExecError::Cancelled => format!("{what} cancelled"),
        GitExecError::Unavailable => format!("{what} failed"),
    }
}

async fn resolve_head_raw(
    git: &str,
    dir: &Path,
    deadline: Instant,
    timeout_ms: u64,
    permit: &Arc<OwnedSemaphorePermit>,
) -> Result<String, String> {
    let ceil = dir.parent().unwrap_or(Path::new("/")).as_os_str();
    let env = git_env(
        COMMON_ENV,
        &[
            ("GIT_CEILING_DIRECTORIES", ceil),
            ("GIT_WORK_TREE", dir.as_os_str()),
        ],
    );
    let args = os(&["rev-parse", "--verify", "HEAD^{commit}"]);
    match run_git_raw(
        git,
        dir,
        ID_FLAGS,
        &args,
        &env,
        None,
        deadline,
        None,
        Some(permit),
        4096,
    )
    .await
    .map_err(|e| map_exec(e, "git rev-parse", timeout_ms))?
    {
        GitRaw::Exited(Some(0), out, _) => {
            let head = String::from_utf8_lossy(&out).trim().to_owned();
            if is_oid(&head) {
                Ok(head)
            } else {
                Err("invalid worktree HEAD commit".into())
            }
        }
        _ => Err("cannot resolve worktree HEAD".into()),
    }
}

fn config_read_env(dir: &Path) -> Env {
    let ceil = dir.parent().unwrap_or(Path::new("/")).as_os_str();
    let mut env = git_env(
        "LC_ALL=C GIT_ATTR_NOSYSTEM=1 GIT_TEMPLATE_DIR= \
         GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 GIT_ALLOW_PROTOCOL=fleet-none \
         GIT_GRAFT_FILE=/dev/null GIT_TERMINAL_PROMPT=0 GIT_ASKPASS=/usr/bin/false \
         SSH_ASKPASS_REQUIRE=never GIT_PAGER=cat PAGER=cat",
        &[
            ("GIT_CEILING_DIRECTORIES", ceil),
            ("GIT_WORK_TREE", dir.as_os_str()),
        ],
    );
    env.extend(
        ["HOME", "XDG_CONFIG_HOME"]
            .into_iter()
            .filter_map(|k| std::env::var_os(k).map(|v| (k.into(), v))),
    );
    env
}

#[allow(clippy::too_many_arguments)]
async fn resolve_effective_path_config(
    git: &str,
    dir: &Path,
    env: &Env,
    key: &str,
    default: Option<PathBuf>,
    deadline: Instant,
    timeout_ms: u64,
    permit: &Arc<OwnedSemaphorePermit>,
) -> Result<Option<PathBuf>, String> {
    let args = os(&["config", "--includes", "--path", "--get", key]);
    let raw = run_git_raw(
        git,
        dir,
        ID_FLAGS,
        &args,
        env,
        None,
        deadline,
        None,
        Some(permit),
        MAX_PATH_BYTES * 4,
    )
    .await
    .map_err(|e| map_exec(e, "git config", timeout_ms))?;
    let (path, partial) = parse_config_path_output(raw, default, Some(dir));
    if partial {
        return Err(format!("cannot read git {key} configuration"));
    }
    Ok(path)
}

async fn resolve_effective_repo_config(
    git: &str,
    dir: &Path,
    deadline: Instant,
    timeout_ms: u64,
    permit: &Arc<OwnedSemaphorePermit>,
) -> Result<SafeRepoConfig, String> {
    let env = config_read_env(dir);
    let (core, excludes, attributes) = tokio::join!(
        resolve_safe_core_settings(git, dir, &env, deadline, timeout_ms, permit),
        resolve_effective_path_config(
            git,
            dir,
            &env,
            "core.excludesFile",
            default_global_ignore(),
            deadline,
            timeout_ms,
            permit,
        ),
        resolve_effective_path_config(
            git,
            dir,
            &env,
            "core.attributesFile",
            default_global_attributes(),
            deadline,
            timeout_ms,
            permit,
        ),
    );
    let (sparse_checkout, extra_core) = core?;
    Ok(SafeRepoConfig {
        sparse_checkout,
        extra_core,
        excludes_file: excludes?,
        attributes_file: attributes?,
    })
}

fn parse_git_bool(val: Option<&str>) -> Option<bool> {
    let Some(raw) = val else {
        return Some(true);
    };
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" | "false" | "no" | "off" => Some(false),
        "true" | "yes" | "on" => Some(true),
        _ => {
            let (digits, mult) = match s.as_bytes().last().copied() {
                Some(b'k') => (&s[..s.len() - 1], 1024i64),
                Some(b'm') => (&s[..s.len() - 1], 1024i64 * 1024),
                Some(b'g') => (&s[..s.len() - 1], 1024i64 * 1024 * 1024),
                _ => (s.as_str(), 1i64),
            };
            digits
                .parse::<i64>()
                .ok()
                .and_then(|n| n.checked_mul(mult))
                .map(|n| n != 0)
        }
    }
}

async fn resolve_safe_core_settings(
    git: &str,
    dir: &Path,
    env: &Env,
    deadline: Instant,
    timeout_ms: u64,
    permit: &Arc<OwnedSemaphorePermit>,
) -> Result<(bool, String), String> {
    let args = os(&[
        "config",
        "--includes",
        "--null",
        "--get-regexp",
        "^core\\.(autocrlf|eol|ignorecase|sparsecheckout|sparsecheckoutcone|symlinks|precomposeunicode)$",
    ]);
    let out = match run_git_raw(
        git,
        dir,
        ID_FLAGS,
        &args,
        env,
        None,
        deadline,
        None,
        Some(permit),
        64 * 1024,
    )
    .await
    .map_err(|e| map_exec(e, "git config", timeout_ms))?
    {
        GitRaw::Exited(Some(0), bytes, _) => bytes,
        GitRaw::Exited(Some(1), _, _) => return Ok((false, String::new())),
        GitRaw::Truncated(_) => return Err("git config output exceeded limit".into()),
        GitRaw::Exited(..) => return Err("cannot read repository settings".into()),
    };

    let mut autocrlf: Option<&'static str> = None;
    let mut eol: Option<&'static str> = None;
    let mut ignore_case: Option<bool> = None;
    let mut sparse_checkout = false;
    let mut sparse_checkout_cone: Option<bool> = None;
    let mut symlinks: Option<bool> = None;
    let mut precompose_unicode: Option<bool> = None;
    for rec in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let Ok(text) = std::str::from_utf8(rec) else {
            return Err("invalid repository configuration".into());
        };
        let (key, val) = match text.split_once('\n') {
            Some((k, v)) => (k, Some(v)),
            None => (text, None),
        };
        if key.eq_ignore_ascii_case("core.autocrlf") {
            autocrlf = match val {
                None => Some("true"),
                Some(v) if v.trim().eq_ignore_ascii_case("input") => Some("input"),
                Some(v) => match parse_git_bool(Some(v)) {
                    Some(true) => Some("true"),
                    Some(false) => Some("false"),
                    None => return Err("invalid core.autocrlf setting".into()),
                },
            };
        } else if key.eq_ignore_ascii_case("core.eol") {
            let Some(v) = val else {
                return Err("invalid core.eol setting".into());
            };
            eol = match v.trim().to_ascii_lowercase().as_str() {
                "lf" => Some("lf"),
                "crlf" => Some("crlf"),
                "native" => Some("native"),
                _ => return Err("invalid core.eol setting".into()),
            };
        } else if key.eq_ignore_ascii_case("core.ignorecase") {
            ignore_case = Some(parse_git_bool(val).ok_or("invalid core.ignoreCase setting")?);
        } else if key.eq_ignore_ascii_case("core.sparsecheckout") {
            sparse_checkout = parse_git_bool(val).ok_or("invalid core.sparseCheckout setting")?;
        } else if key.eq_ignore_ascii_case("core.sparsecheckoutcone") {
            sparse_checkout_cone =
                Some(parse_git_bool(val).ok_or("invalid core.sparseCheckoutCone setting")?);
        } else if key.eq_ignore_ascii_case("core.symlinks") {
            symlinks = Some(parse_git_bool(val).ok_or("invalid core.symlinks setting")?);
        } else if key.eq_ignore_ascii_case("core.precomposeunicode") {
            precompose_unicode =
                Some(parse_git_bool(val).ok_or("invalid core.precomposeUnicode setting")?);
        }
    }
    let mut extra = String::new();
    if let Some(v) = autocrlf {
        extra.push_str(&format!("\tautocrlf = {v}\n"));
    }
    if let Some(v) = eol {
        extra.push_str(&format!("\teol = {v}\n"));
    }
    if let Some(v) = ignore_case {
        extra.push_str(&format!("\tignoreCase = {v}\n"));
    }
    if let Some(v) = sparse_checkout_cone {
        extra.push_str(&format!("\tsparseCheckoutCone = {v}\n"));
    }
    if let Some(v) = symlinks {
        extra.push_str(&format!("\tsymlinks = {v}\n"));
    }
    if let Some(v) = precompose_unicode {
        extra.push_str(&format!("\tprecomposeUnicode = {v}\n"));
    }
    Ok((sparse_checkout, extra))
}

async fn collect_gitlinks(
    ctx: &StatusCtx<'_>,
    dir: &Path,
    git_dir_arg: &OsStr,
    work_tree_arg: &OsStr,
    env: &Env,
) -> Result<Vec<(Vec<u8>, Vec<u8>)>, String> {
    let mut args = vec![git_dir_arg.to_os_string(), work_tree_arg.to_os_string()];
    args.extend(os(&["ls-files", "--sparse", "--stage", "-z"]));
    let mut gitlinks = Vec::new();
    let mut rec = Vec::new();
    let mut overflow = false;
    let code = run_git_stream(
        ctx.git,
        dir,
        PRIV_BASE_FLAGS,
        &args,
        env,
        None,
        ctx.deadline,
        None,
        Some(ctx.permit),
        READ_COMMAND_BYTES,
        |chunk| {
            let mut rest = chunk;
            while let Some(nul) = rest.iter().position(|&b| b == 0) {
                if rec.len() + nul > MAX_TREE_ENTRY_BYTES {
                    overflow = true;
                    return ControlFlow::Break(());
                }
                rec.extend_from_slice(&rest[..nul]);
                record_gitlink(&rec, &mut gitlinks);
                rec.clear();
                rest = &rest[nul + 1..];
            }
            if rec.len() + rest.len() > MAX_TREE_ENTRY_BYTES {
                overflow = true;
                return ControlFlow::Break(());
            }
            rec.extend_from_slice(rest);
            ControlFlow::Continue(())
        },
    )
    .await
    .map_err(|e| ctx.map_exec(e, "git ls-files"))?;
    if overflow || code != Some(0) {
        return Err("cannot inspect worktree index".into());
    }
    if !rec.is_empty() {
        record_gitlink(&rec, &mut gitlinks);
    }
    Ok(gitlinks)
}

fn record_gitlink(entry: &[u8], out: &mut Vec<(Vec<u8>, Vec<u8>)>) {
    let Some(rest) = entry.strip_prefix(b"160000 ") else {
        return;
    };
    let Some(tab) = rest.iter().position(|&b| b == b'\t') else {
        return;
    };
    let mut cols = rest[..tab].split(|&b| b == b' ');
    let (Some(oid), Some(stage)) = (cols.next(), cols.next()) else {
        return;
    };
    let path = &rest[tab + 1..];
    if stage == b"0" && !path.is_empty() && std::str::from_utf8(oid).is_ok_and(is_oid) {
        out.push((oid.to_vec(), path.to_vec()));
    }
}

enum SubmoduleEntry {
    Uninitialized,
    Dirty,
    Checkout {
        path: PathBuf,
        gitdir: PathBuf,
        common: PathBuf,
    },
}

fn inspect_submodule_entry(root: &Path, rel: &[u8]) -> Result<SubmoduleEntry, String> {
    let Some(segs) = safe_rel_segments(rel) else {
        return Ok(SubmoduleEntry::Dirty);
    };
    let root_fd = open_dir_nofollow(root).map_err(|_| "cannot open worktree root".to_string())?;
    let root_dev = root_fd
        .metadata()
        .map_err(|_| "cannot stat worktree root".to_string())?
        .dev();
    let mut cur: Option<File> = None;
    let mut path = root.to_path_buf();
    for &seg in &segs {
        path.push(OsStr::from_bytes(seg));
        match open_at_bytes(
            cur.as_ref().unwrap_or(&root_fd),
            seg,
            libc::O_RDONLY | libc::O_DIRECTORY,
        ) {
            Ok(next) => {
                if !next
                    .metadata()
                    .is_ok_and(|m| m.is_dir() && m.dev() == root_dev)
                {
                    return Ok(SubmoduleEntry::Dirty);
                }
                cur = Some(next);
            }
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
                return Ok(SubmoduleEntry::Uninitialized);
            }
            Err(_) => return Ok(SubmoduleEntry::Dirty),
        }
    }
    let entries = fs::read_dir(&path).map_err(|_| "cannot read submodule directory".to_string())?;
    let mut any_entry = false;
    let mut has_dot_git = false;
    for entry in entries {
        let entry = entry.map_err(|_| "cannot read submodule entry".to_string())?;
        any_entry = true;
        if entry.file_name().as_bytes() == b".git" {
            has_dot_git = true;
        }
    }
    if !any_entry {
        return Ok(SubmoduleEntry::Uninitialized);
    }
    if !has_dot_git {
        return Ok(SubmoduleEntry::Dirty);
    }
    match resolve_submodule_store(&path) {
        Some((gitdir, common)) => Ok(SubmoduleEntry::Checkout {
            path,
            gitdir,
            common,
        }),
        None => Err("cannot inspect submodule store".into()),
    }
}

fn resolve_submodule_store(sub_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot_git = sub_dir.join(".git");
    let meta = fs::symlink_metadata(&dot_git).ok()?;
    if meta.file_type().is_symlink() {
        return None;
    }
    let gitdir = if meta.is_dir() {
        fs::canonicalize(&dot_git).ok()?
    } else if meta.is_file() {
        read_pointer(&dot_git, "gitdir: ", sub_dir)?
    } else {
        return None;
    };
    let commondir = gitdir.join("commondir");
    let common = match fs::symlink_metadata(&commondir) {
        Err(e) if e.kind() == ErrorKind::NotFound => gitdir.clone(),
        Ok(m) if !m.file_type().is_symlink() && m.is_file() => {
            read_pointer(&commondir, "", &gitdir)?
        }
        _ => return None,
    };
    if is_git_store(&gitdir, &common) {
        Some((gitdir, common))
    } else {
        None
    }
}

fn read_pointer(file: &Path, prefix: &str, base: &Path) -> Option<PathBuf> {
    let f = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(file)
        .ok()?;
    let (bytes, _, _) = read_fd_bounded(f, MAX_POINTER_BYTES).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let pointed = text.strip_prefix(prefix)?.trim_end_matches(['\r', '\n']);
    if pointed.is_empty() {
        return None;
    }
    fs::canonicalize(base.join(pointed)).ok()
}

fn is_git_store(gitdir: &Path, common: &Path) -> bool {
    fs::metadata(gitdir.join("HEAD")).is_ok_and(|m| m.is_file())
        && fs::metadata(common.join("HEAD")).is_ok_and(|m| m.is_file())
        && fs::metadata(common.join("objects")).is_ok_and(|m| m.is_dir())
        && fs::metadata(common.join("refs")).is_ok_and(|m| m.is_dir())
}

#[allow(clippy::too_many_arguments)]
async fn verify_clean_lfs(
    ctx: &StatusCtx<'_>,
    dir: &Path,
    common: &Path,
    git_dir_arg: &OsStr,
    work_tree_arg: &OsStr,
    attr_cfg: &OsStr,
    list_env: &Env,
    m_paths: &[Vec<u8>],
) -> Result<HashSet<Vec<u8>>, String> {
    let mut attr_in = Vec::new();
    for path in m_paths {
        attr_in.extend_from_slice(path);
        attr_in.push(0);
    }
    let mut attr_args = vec![
        git_dir_arg.to_os_string(),
        work_tree_arg.to_os_string(),
        OsString::from("-c"),
        attr_cfg.to_os_string(),
    ];
    attr_args.extend(os(&["check-attr", "-z", "--stdin", "filter"]));
    let attr_bytes = match run_git_raw(
        ctx.git,
        dir,
        PRIV_BASE_FLAGS,
        &attr_args,
        list_env,
        Some(&attr_in),
        ctx.deadline,
        None,
        Some(ctx.permit),
        READ_COMMAND_BYTES,
    )
    .await
    {
        Ok(GitRaw::Exited(Some(0), bytes, _)) => bytes,
        Err(GitExecError::TimedOut) => {
            return Err(ctx.map_exec(GitExecError::TimedOut, "git check-attr"));
        }
        _ => return Ok(HashSet::new()),
    };
    let mut lfs_paths = Vec::new();
    let mut fields = attr_bytes.split(|&b| b == 0);
    while let (Some(path), Some(attr), Some(val)) = (fields.next(), fields.next(), fields.next()) {
        if !path.is_empty() && attr == b"filter" && val == b"lfs" {
            lfs_paths.push(path.to_vec());
        }
    }
    if lfs_paths.is_empty() {
        return Ok(HashSet::new());
    }

    let mut path_stage: HashMap<Vec<u8>, Option<(bool, Vec<u8>)>> = HashMap::new();
    for chunk in lfs_paths.chunks(256) {
        let mut stage_args = vec![git_dir_arg.to_os_string(), work_tree_arg.to_os_string()];
        stage_args.extend(os(&[
            "--literal-pathspecs",
            "ls-files",
            "--stage",
            "-z",
            "--",
        ]));
        stage_args.extend(chunk.iter().map(|p| OsStr::from_bytes(p).to_os_string()));
        let stage_bytes = match run_git_raw(
            ctx.git,
            dir,
            PRIV_BASE_FLAGS,
            &stage_args,
            list_env,
            None,
            ctx.deadline,
            None,
            Some(ctx.permit),
            READ_COMMAND_BYTES,
        )
        .await
        {
            Ok(GitRaw::Exited(Some(0), bytes, _)) => bytes,
            Err(GitExecError::TimedOut) => {
                return Err(ctx.map_exec(GitExecError::TimedOut, "git ls-files"));
            }
            _ => return Ok(HashSet::new()),
        };
        for entry in stage_bytes.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let Some(tab) = entry.iter().position(|&b| b == b'\t') else {
                continue;
            };
            let path = entry[tab + 1..].to_vec();
            let cols: Vec<&[u8]> = entry[..tab].split(|&b| b == b' ').collect();
            let valid = match cols.as_slice() {
                [mode, oid, b"0"]
                    if matches!(*mode, b"100644" | b"100755")
                        && std::str::from_utf8(oid).is_ok_and(is_oid) =>
                {
                    Some((*mode == b"100755", oid.to_vec()))
                }
                _ => None,
            };
            path_stage
                .entry(path)
                .and_modify(|slot| *slot = None)
                .or_insert(valid);
        }
    }
    let staged: Vec<(Vec<u8>, bool, Vec<u8>)> = path_stage
        .into_iter()
        .filter_map(|(path, entry)| entry.map(|(exec, oid)| (path, exec, oid)))
        .collect();
    if staged.is_empty() {
        return Ok(HashSet::new());
    }

    let mut unique_oids: Vec<Vec<u8>> = Vec::new();
    let mut seen_oids: HashSet<Vec<u8>> = HashSet::new();
    for (_, _, oid) in &staged {
        if seen_oids.insert(oid.clone()) {
            unique_oids.push(oid.clone());
        }
    }
    let mut check_in = Vec::with_capacity(unique_oids.len() * 65);
    for oid in &unique_oids {
        check_in.extend_from_slice(oid);
        check_in.push(b'\n');
    }
    let mut check_args = vec![git_dir_arg.to_os_string(), work_tree_arg.to_os_string()];
    check_args.extend(os(&["cat-file", "--batch-check"]));
    let check_out = match run_git_raw(
        ctx.git,
        dir,
        PRIV_BASE_FLAGS,
        &check_args,
        list_env,
        Some(&check_in),
        ctx.deadline,
        None,
        Some(ctx.permit),
        unique_oids.len().saturating_mul(128).saturating_add(4096),
    )
    .await
    {
        Ok(GitRaw::Exited(Some(0), bytes, _)) => bytes,
        Err(GitExecError::TimedOut) => {
            return Err(ctx.map_exec(GitExecError::TimedOut, "git cat-file"));
        }
        _ => return Ok(HashSet::new()),
    };
    let mut small_oids = Vec::new();
    for line in check_out.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let cols: Vec<&[u8]> = line.split(|&b| b == b' ').collect();
        if let [oid, b"blob", size_b] = cols.as_slice()
            && let Ok(size_s) = std::str::from_utf8(size_b)
            && let Ok(size) = size_s.parse::<u64>()
            && size <= MAX_LFS_POINTER_BYTES
        {
            small_oids.push(oid.to_vec());
        }
    }
    if small_oids.is_empty() {
        return Ok(HashSet::new());
    }

    let mut batch_in = Vec::with_capacity(small_oids.len() * 65);
    for oid in &small_oids {
        batch_in.extend_from_slice(oid);
        batch_in.push(b'\n');
    }
    let batch_limit = small_oids
        .len()
        .saturating_mul(MAX_LFS_POINTER_BYTES as usize + 128)
        .saturating_add(4096);
    let mut batch_args = vec![git_dir_arg.to_os_string(), work_tree_arg.to_os_string()];
    batch_args.extend(os(&["cat-file", "--batch"]));
    let batch_out = match run_git_raw(
        ctx.git,
        dir,
        PRIV_BASE_FLAGS,
        &batch_args,
        list_env,
        Some(&batch_in),
        ctx.deadline,
        None,
        Some(ctx.permit),
        batch_limit,
    )
    .await
    {
        Ok(GitRaw::Exited(Some(0), bytes, _)) => bytes,
        Err(GitExecError::TimedOut) => {
            return Err(ctx.map_exec(GitExecError::TimedOut, "git cat-file"));
        }
        _ => return Ok(HashSet::new()),
    };
    let pointers = parse_cat_file_batch(&batch_out);
    let candidates: Vec<(Vec<u8>, bool, LfsPointer)> = staged
        .into_iter()
        .filter_map(|(path, exec, oid)| pointers.get(&oid).cloned().map(|ptr| (path, exec, ptr)))
        .collect();
    if candidates.is_empty() {
        return Ok(HashSet::new());
    }

    let root = dir.to_path_buf();
    let common_dir = common.to_path_buf();
    let std_deadline = ctx.deadline.into_std();
    let timeout_ms = ctx.timeout_ms;
    run_blocking(ctx.deadline, ctx.timeout_ms, ctx.permit, move |cancel| {
        let Ok(root_fd) = open_dir_nofollow(&root) else {
            return Ok(HashSet::new());
        };
        let Ok(lfs_objects_fd) = open_lfs_objects_dir(&common_dir) else {
            return Ok(HashSet::new());
        };
        let mut clean = HashSet::new();
        for (path, expected_exec, ptr) in candidates {
            if cancel.load(Ordering::Relaxed) || std::time::Instant::now() >= std_deadline {
                return Err(format!(
                    "worktree inspection timed out after {timeout_ms} ms"
                ));
            }
            if open_local_lfs_object(&lfs_objects_fd, &ptr).is_none() {
                continue;
            }
            let verified = match verify_working_tree_lfs(
                &root_fd,
                &path,
                expected_exec,
                &ptr,
                std_deadline,
                &cancel,
            ) {
                LfsVerify::Clean => {
                    verify_local_lfs_object(&lfs_objects_fd, &ptr, std_deadline, &cancel)
                }
                other => other,
            };
            match verified {
                LfsVerify::Clean => {
                    clean.insert(path);
                }
                LfsVerify::Dirty => {}
                LfsVerify::Stopped => {
                    return Err(format!(
                        "worktree inspection timed out after {timeout_ms} ms"
                    ));
                }
            }
        }
        Ok(clean)
    })
    .await
}

fn open_lfs_objects_dir(common: &Path) -> Result<File, ()> {
    let common_fd = open_dir_nofollow(common).map_err(|_| ())?;
    let lfs_fd =
        open_at_bytes(&common_fd, b"lfs", libc::O_RDONLY | libc::O_DIRECTORY).map_err(|_| ())?;
    open_at_bytes(&lfs_fd, b"objects", libc::O_RDONLY | libc::O_DIRECTORY).map_err(|_| ())
}

fn open_local_lfs_object(lfs_objects_fd: &File, ptr: &LfsPointer) -> Option<(File, fs::Metadata)> {
    let Ok(d1) = open_at_bytes(
        lfs_objects_fd,
        &ptr.hex[..2],
        libc::O_RDONLY | libc::O_DIRECTORY,
    ) else {
        return None;
    };
    let Ok(d2) = open_at_bytes(&d1, &ptr.hex[2..4], libc::O_RDONLY | libc::O_DIRECTORY) else {
        return None;
    };
    let Ok(file) = open_at_bytes(&d2, &ptr.hex, libc::O_RDONLY | libc::O_NONBLOCK) else {
        return None;
    };
    let meta = file.metadata().ok()?;
    (meta.is_file() && meta.len() == ptr.size).then_some((file, meta))
}

fn parse_cat_file_batch(mut raw: &[u8]) -> HashMap<Vec<u8>, LfsPointer> {
    let mut out = HashMap::new();
    while !raw.is_empty() {
        let Some(nl) = raw.iter().position(|&b| b == b'\n') else {
            break;
        };
        let header = &raw[..nl];
        raw = &raw[nl + 1..];
        let cols: Vec<&[u8]> = header.split(|&b| b == b' ').collect();
        let [oid, b"blob", size_b] = cols.as_slice() else {
            break;
        };
        let Some(size) = std::str::from_utf8(size_b)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
        else {
            break;
        };
        if raw.len() < size + 1 || raw[size] != b'\n' {
            break;
        }
        let body = &raw[..size];
        raw = &raw[size + 1..];
        if let Some(ptr) = parse_lfs_pointer(body) {
            out.insert(oid.to_vec(), ptr);
        }
    }
    out
}

fn parse_lfs_pointer(bytes: &[u8]) -> Option<LfsPointer> {
    if bytes.len() as u64 > MAX_LFS_POINTER_BYTES || !bytes.ends_with(b"\n") {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    if lines.next()? != "version https://git-lfs.github.com/spec/v1" {
        return None;
    }
    let mut oid: Option<([u8; 32], [u8; 64])> = None;
    let mut size: Option<u64> = None;
    for line in lines {
        if let Some(hex) = line.strip_prefix("oid sha256:") {
            if oid.is_some() || hex.len() != 64 {
                return None;
            }
            let raw_hex: [u8; 64] = hex.as_bytes().try_into().ok()?;
            oid = Some((decode_hex_32(hex)?, raw_hex));
        } else if let Some(digits) = line.strip_prefix("size ") {
            if size.is_some()
                || digits.is_empty()
                || !digits.bytes().all(|b| b.is_ascii_digit())
                || (digits.len() > 1 && digits.starts_with('0'))
            {
                return None;
            }
            size = Some(digits.parse::<u64>().ok()?);
        } else if line.starts_with("ext-") && line.contains(' ') {
            continue;
        } else {
            return None;
        }
    }
    let (sha256, hex) = oid?;
    Some(LfsPointer {
        sha256,
        hex,
        size: size?,
    })
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (slot, pair) in out.iter_mut().zip(pairs) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn open_regular_nofollow(root: &File, rel: &[u8]) -> Option<File> {
    let dev = root.metadata().ok()?.dev();
    let segs = safe_rel_segments(rel)?;
    let mut cur: Option<File> = None;
    for (idx, &seg) in segs.iter().enumerate() {
        let leaf = idx + 1 == segs.len();
        let flags = if leaf {
            libc::O_RDONLY | libc::O_NONBLOCK
        } else {
            libc::O_RDONLY | libc::O_DIRECTORY
        };
        let next = open_at_bytes(cur.as_ref().unwrap_or(root), seg, flags).ok()?;
        let meta = next.metadata().ok()?;
        if meta.dev() != dev
            || if leaf {
                !meta.is_file()
            } else {
                !meta.is_dir()
            }
        {
            return None;
        }
        if leaf {
            return Some(next);
        }
        cur = Some(next);
    }
    None
}

fn stat_key(meta: &fs::Metadata) -> (u64, u64, u64, i64, i64, i64, i64) {
    (
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}

enum LfsVerify {
    Clean,
    Dirty,
    Stopped,
}

fn verify_lfs_bytes(
    file: &mut File,
    ptr: &LfsPointer,
    deadline: std::time::Instant,
    cancel: &AtomicBool,
) -> LfsVerify {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) || std::time::Instant::now() >= deadline {
            return LfsVerify::Stopped;
        }
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total = total.saturating_add(n as u64);
                if total > ptr.size {
                    return LfsVerify::Dirty;
                }
                hasher.update(&buf[..n]);
            }
            Err(_) => return LfsVerify::Dirty,
        }
    }
    if total != ptr.size {
        return LfsVerify::Dirty;
    }
    let digest = hasher.finalize();
    if digest.as_slice() == ptr.sha256 {
        LfsVerify::Clean
    } else {
        LfsVerify::Dirty
    }
}

fn verify_local_lfs_object(
    lfs_objects_fd: &File,
    ptr: &LfsPointer,
    deadline: std::time::Instant,
    cancel: &AtomicBool,
) -> LfsVerify {
    let Some((mut file, before)) = open_local_lfs_object(lfs_objects_fd, ptr) else {
        return LfsVerify::Dirty;
    };
    match verify_lfs_bytes(&mut file, ptr, deadline, cancel) {
        LfsVerify::Clean
            if open_local_lfs_object(lfs_objects_fd, ptr)
                .is_some_and(|(_, after)| stat_key(&after) == stat_key(&before)) =>
        {
            LfsVerify::Clean
        }
        LfsVerify::Clean => LfsVerify::Dirty,
        other => other,
    }
}

fn verify_working_tree_lfs(
    root: &File,
    rel: &[u8],
    expected_exec: bool,
    ptr: &LfsPointer,
    deadline: std::time::Instant,
    cancel: &AtomicBool,
) -> LfsVerify {
    let Some(mut file) = open_regular_nofollow(root, rel) else {
        return LfsVerify::Dirty;
    };
    let Ok(before) = file.metadata() else {
        return LfsVerify::Dirty;
    };
    if (before.permissions().mode() & 0o100 != 0) != expected_exec || before.len() != ptr.size {
        return LfsVerify::Dirty;
    }
    let before_key = stat_key(&before);
    match verify_lfs_bytes(&mut file, ptr, deadline, cancel) {
        LfsVerify::Clean => {}
        other => return other,
    }
    let Ok(after) = file.metadata() else {
        return LfsVerify::Dirty;
    };
    if stat_key(&after) != before_key {
        return LfsVerify::Dirty;
    }
    if open_regular_nofollow(root, rel)
        .and_then(|reopened| reopened.metadata().ok())
        .is_some_and(|meta| stat_key(&meta) == before_key)
    {
        LfsVerify::Clean
    } else {
        LfsVerify::Dirty
    }
}

async fn run_blocking<T: Send + 'static>(
    deadline: Instant,
    timeout_ms: u64,
    permit: &Arc<OwnedSemaphorePermit>,
    f: impl FnOnce(Arc<AtomicBool>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if Instant::now() >= deadline {
        return Err(format!(
            "worktree inspection timed out after {timeout_ms} ms"
        ));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let guard = CancelOnDrop(Arc::clone(&cancel));
    let hold = Arc::clone(permit);
    let task = tokio::task::spawn_blocking(move || {
        let res = f(cancel);
        drop(hold);
        res
    });
    let res = match timeout_at(deadline, task).await {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => Err(format!("worktree inspection failed: {e}")),
        Err(_) => Err(format!(
            "worktree inspection timed out after {timeout_ms} ms"
        )),
    };
    drop(guard);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_lfs_pointers_and_rejects_non_pointers() {
        let valid = b"version https://git-lfs.github.com/spec/v1\noid sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\nsize 0\n";
        let ptr = parse_lfs_pointer(valid).expect("valid empty LFS pointer");
        assert_eq!(ptr.size, 0);
        assert_eq!(ptr.sha256[0], 0xe3);

        let with_ext = b"version https://git-lfs.github.com/spec/v1\next-0-foo sha256:0000000000000000000000000000000000000000000000000000000000000000\noid sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\nsize 5\n";
        assert_eq!(parse_lfs_pointer(with_ext).unwrap().size, 5);

        for bad in [
            &b"not a pointer\n"[..],
            b"version https://git-lfs.github.com/spec/v1\noid sha256:short\nsize 5\n",
            b"version https://git-lfs.github.com/spec/v1\noid sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\nsize 05\n",
            b"version https://git-lfs.github.com/spec/v1\noid sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\nsize 5",
            b"version https://git-lfs.github.com/spec/v1\noid sha256:2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824\nsize 5\n",
            b"version https://git-lfs.github.com/spec/v1\nextra line\noid sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\nsize 5\n",
        ] {
            assert!(parse_lfs_pointer(bad).is_none(), "should reject {bad:?}");
        }
    }

    #[tokio::test]
    async fn lfs_hashing_stops_at_deadline_and_cancellation_and_releases_permit() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let wt = tmp.path().join("wt");
        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .env("GIT_AUTHOR_NAME", "a")
                .env("GIT_AUTHOR_EMAIL", "a@x")
                .env("GIT_COMMITTER_NAME", "a")
                .env("GIT_COMMITTER_EMAIL", "a@x")
                .env("GIT_LFS_SKIP_SMUDGE", "1")
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
        };
        fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "--quiet", "-b", "main"]);
        let size: u64 = 1024 * 1024 * 1024 * 1024;
        let hex = "0".repeat(64);
        fs::write(repo.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
        fs::write(
            repo.join("huge.bin"),
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{hex}\nsize {size}\n"),
        )
        .unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "huge"]);
        git(
            &repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "w",
                wt.to_str().unwrap(),
                "main",
            ],
        );
        let obj = repo.join(".git/lfs/objects/00/00").join(&hex);
        fs::create_dir_all(obj.parent().unwrap()).unwrap();
        File::create(&obj).unwrap().set_len(size).unwrap();
        File::create(wt.join("huge.bin"))
            .unwrap()
            .set_len(size)
            .unwrap();

        let slots = Arc::new(Semaphore::new(1));
        let started = std::time::Instant::now();
        let res = worktree_status_info(
            "git",
            None,
            &slots,
            repo.to_str().unwrap(),
            wt.to_str().unwrap(),
            150,
            None,
        )
        .await;
        assert!(
            res.as_ref().is_err_and(|e| e.contains("timed out")),
            "expected timeout, got {res:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        let permit = tokio::time::timeout(Duration::from_secs(1), slots.acquire()).await;
        assert!(
            permit.is_ok_and(|p| p.is_ok()),
            "permit must be released promptly after LFS deadline"
        );

        // Dropping the future mid-hash must cancel the blocking worker and free the permit.
        {
            let fut = worktree_status_info(
                "git",
                None,
                &slots,
                repo.to_str().unwrap(),
                wt.to_str().unwrap(),
                30_000,
                None,
            );
            let _ = tokio::time::timeout(Duration::from_millis(80), fut).await;
        }
        let permit = tokio::time::timeout(Duration::from_secs(1), slots.acquire()).await;
        assert!(
            permit.is_ok_and(|p| p.is_ok()),
            "permit must be released promptly after cancellation"
        );
    }

    #[tokio::test]
    async fn new_status_never_drops_a_worktree_the_baseline_keeps() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let fake_home = root.join("home");
        fs::create_dir_all(&fake_home).unwrap();
        let empty_ign = fake_home.join("empty-ignore");
        fs::write(&empty_ign, "").unwrap();
        fs::write(
            fake_home.join(".gitconfig"),
            format!("[core]\n\texcludesFile = {}\n", empty_ign.display()),
        )
        .unwrap();

        let run_git = |dir: &Path, args: &[&str]| -> std::process::Output {
            std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .env("HOME", &fake_home)
                .env_remove("XDG_CONFIG_HOME")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "a")
                .env("GIT_AUTHOR_EMAIL", "a@x")
                .env("GIT_COMMITTER_NAME", "a")
                .env("GIT_COMMITTER_EMAIL", "a@x")
                .args(args)
                .output()
                .unwrap()
        };
        let git_ok = |dir: &Path, args: &[&str]| {
            let out = run_git(dir, args);
            assert!(
                out.status.success(),
                "{args:?} failed in {}: {}",
                dir.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let touch_dirty = |p: &Path| {
            assert!(
                std::process::Command::new("touch")
                    .args(["-t", "203001010000", p.to_str().unwrap()])
                    .status()
                    .unwrap()
                    .success()
            );
        };

        let sub_src = root.join("subsrc");
        fs::create_dir_all(&sub_src).unwrap();
        git_ok(&sub_src, &["init", "--quiet", "-b", "main"]);
        fs::write(sub_src.join("s"), "s\n").unwrap();
        fs::write(sub_src.join(".gitignore"), "*.loc\n").unwrap();
        git_ok(&sub_src, &["add", "."]);
        git_ok(&sub_src, &["commit", "--quiet", "-m", "s"]);

        let make_case = |name: &str, sha256: bool| -> (PathBuf, PathBuf) {
            let repo = root.join(format!("{name}.repo"));
            let wt = root.join(name);
            fs::create_dir_all(&repo).unwrap();
            let mut init = vec!["init", "--quiet", "-b", "main"];
            if sha256 {
                init.push("--object-format=sha256");
            }
            git_ok(&repo, &init);
            fs::write(repo.join("one"), "one\n").unwrap();
            fs::write(repo.join("text.txt"), "a\nb\n").unwrap();
            fs::write(repo.join("run.sh"), "#!/bin/sh\n").unwrap();
            fs::set_permissions(repo.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink("one", repo.join("link")).unwrap();
            fs::create_dir_all(repo.join("d")).unwrap();
            fs::create_dir_all(repo.join("e")).unwrap();
            fs::write(repo.join("d/f"), "d\n").unwrap();
            fs::write(repo.join("e/f"), "e\n").unwrap();
            fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
            git_ok(&repo, &["add", "-A"]);
            git_ok(&repo, &["commit", "--quiet", "-m", "init"]);
            (repo, wt)
        };
        let add_wt = |repo: &Path, wt: &Path| {
            git_ok(
                repo,
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    "w",
                    wt.to_str().unwrap(),
                    "main",
                ],
            );
        };
        let lfs_ptr = |data: &[u8]| -> (String, String) {
            let digest = Sha256::digest(data);
            let mut hex = String::with_capacity(64);
            for b in digest {
                use std::fmt::Write;
                let _ = write!(hex, "{b:02x}");
            }
            let ptr = format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{hex}\nsize {}\n",
                data.len()
            );
            (hex, ptr)
        };

        let mut cases: Vec<(&str, PathBuf, PathBuf, bool, bool)> = Vec::new();
        // (name, repo, wt, old_sub_kept, allow_new_cleaner_for_lfs)
        {
            let (r, w) = make_case("clean", false);
            add_wt(&r, &w);
            cases.push(("clean", r, w, false, false));
        }
        {
            let (r, w) = make_case("modified", false);
            add_wt(&r, &w);
            fs::write(w.join("one"), "x\n").unwrap();
            cases.push(("modified", r, w, false, false));
        }
        {
            let (r, w) = make_case("staged", false);
            add_wt(&r, &w);
            fs::write(w.join("one"), "x\n").unwrap();
            git_ok(&w, &["add", "one"]);
            cases.push(("staged", r, w, false, false));
        }
        {
            let (r, w) = make_case("untracked", false);
            add_wt(&r, &w);
            fs::write(w.join("n w"), "x\n").unwrap();
            cases.push(("untracked", r, w, false, false));
        }
        {
            let (r, w) = make_case("ignored", false);
            add_wt(&r, &w);
            fs::write(w.join("a.log"), "x\n").unwrap();
            cases.push(("ignored", r, w, false, false));
        }
        {
            let (r, w) = make_case("deleted", false);
            add_wt(&r, &w);
            fs::remove_file(w.join("one")).unwrap();
            cases.push(("deleted", r, w, false, false));
        }
        {
            let (r, w) = make_case("renamed", false);
            add_wt(&r, &w);
            git_ok(&w, &["mv", "one", "uno"]);
            cases.push(("renamed", r, w, false, false));
        }
        {
            let (r, w) = make_case("exec-filemode-false", false);
            git_ok(&r, &["config", "core.fileMode", "false"]);
            add_wt(&r, &w);
            fs::set_permissions(w.join("one"), fs::Permissions::from_mode(0o755)).unwrap();
            cases.push(("exec-filemode-false", r, w, false, false));
        }
        {
            let (r, w) = make_case("symlink-changed", false);
            add_wt(&r, &w);
            fs::remove_file(w.join("link")).unwrap();
            std::os::unix::fs::symlink("d/f", w.join("link")).unwrap();
            cases.push(("symlink-changed", r, w, false, false));
        }
        {
            let (r, w) = make_case("symlinks-false", false);
            git_ok(&r, &["config", "core.symlinks", "false"]);
            add_wt(&r, &w);
            cases.push(("symlinks-false", r, w, false, false));
        }
        {
            let (r, w) = make_case("symlinks-false-edit", false);
            git_ok(&r, &["config", "core.symlinks", "false"]);
            add_wt(&r, &w);
            fs::write(w.join("link"), "other").unwrap();
            cases.push(("symlinks-false-edit", r, w, false, false));
        }
        {
            let (r, w) = make_case("conflict", false);
            add_wt(&r, &w);
            fs::write(r.join("one"), "A\n").unwrap();
            git_ok(&r, &["commit", "--quiet", "-am", "A"]);
            fs::write(w.join("one"), "B\n").unwrap();
            git_ok(&w, &["commit", "--quiet", "-am", "B"]);
            let _ = run_git(&w, &["merge", "main"]);
            cases.push(("conflict", r, w, false, false));
        }
        {
            let (r, w) = make_case("intent-to-add", false);
            add_wt(&r, &w);
            fs::write(w.join("n"), "x\n").unwrap();
            git_ok(&w, &["add", "-N", "n"]);
            cases.push(("intent-to-add", r, w, false, false));
        }
        for (name, val) in [
            ("sparse-true-present", "true"),
            ("sparse-2-present", "2"),
            ("sparse-bare-present", ""),
            ("sparse-yes-present", "YES"),
        ] {
            let (r, w) = make_case(name, false);
            add_wt(&r, &w);
            git_ok(&w, &["sparse-checkout", "set", "--no-cone", "/one", "/d/"]);
            let wt_cfg = r.join(format!(".git/worktrees/{name}/config.worktree"));
            let body = if val.is_empty() {
                "[core]\n\tsparseCheckout\n\tsparseCheckoutCone = false\n".to_string()
            } else {
                format!("[core]\n\tsparseCheckout = {val}\n")
            };
            fs::write(&wt_cfg, body).unwrap();
            fs::create_dir_all(w.join("e")).unwrap();
            fs::write(w.join("e/f"), "edited\n").unwrap();
            cases.push((name, r, w, false, false));
        }
        {
            let (r, w) = make_case("sparse-clean", false);
            add_wt(&r, &w);
            git_ok(
                &w,
                &["sparse-checkout", "set", "--cone", "--sparse-index", "d"],
            );
            cases.push(("sparse-clean", r, w, false, false));
        }
        {
            let (r, w) = make_case("ignorecase-neg", false);
            fs::write(r.join(".gitignore"), "/target/*\n!/TARGET/keep\n").unwrap();
            git_ok(&r, &["commit", "--quiet", "-am", "i"]);
            git_ok(&r, &["config", "core.ignoreCase", "true"]);
            add_wt(&r, &w);
            fs::create_dir_all(w.join("target")).unwrap();
            fs::write(w.join("target/keep"), "x\n").unwrap();
            cases.push(("ignorecase-neg", r, w, false, false));
        }
        for (name, val) in [
            ("crlf-true", "true"),
            ("crlf-input", "input"),
            ("crlf-1", "1"),
            ("crlf-bare", ""),
        ] {
            let (r, w) = make_case(name, false);
            if val.is_empty() {
                let p = r.join(".git/config");
                let mut s = fs::read_to_string(&p).unwrap();
                s.push_str("\n[core]\n\tautocrlf\n");
                fs::write(&p, s).unwrap();
            } else {
                git_ok(&r, &["config", "core.autocrlf", val]);
            }
            add_wt(&r, &w);
            fs::write(w.join("text.txt"), "a\r\nb\r\n").unwrap();
            touch_dirty(&w.join("text.txt"));
            cases.push((name, r, w, false, false));
        }
        {
            let (r, w) = make_case("crlf-edit", false);
            git_ok(&r, &["config", "core.autocrlf", "true"]);
            add_wt(&r, &w);
            fs::write(w.join("text.txt"), "a\r\nc\r\n").unwrap();
            cases.push(("crlf-edit", r, w, false, false));
        }
        {
            let (r, w) = make_case("eol-crlf", false);
            fs::write(r.join(".gitattributes"), "*.txt text\n").unwrap();
            git_ok(&r, &["add", "."]);
            git_ok(&r, &["commit", "--quiet", "-m", "a"]);
            git_ok(&r, &["config", "core.eol", "crlf"]);
            add_wt(&r, &w);
            touch_dirty(&w.join("text.txt"));
            cases.push(("eol-crlf", r, w, false, false));
        }
        {
            let (r, w) = make_case("excludes-local", false);
            let own = r.join(".git/own");
            fs::write(&own, "secret\n").unwrap();
            git_ok(&r, &["config", "core.excludesFile", own.to_str().unwrap()]);
            add_wt(&r, &w);
            fs::create_dir_all(w.join("target")).unwrap();
            fs::write(w.join("target/keep.rs"), "work\n").unwrap();
            cases.push(("excludes-local", r, w, false, false));
        }
        {
            let (r, w) = make_case("sha256-clean", true);
            add_wt(&r, &w);
            cases.push(("sha256-clean", r, w, false, false));
        }
        {
            let (r, w) = make_case("sha256-edit", true);
            add_wt(&r, &w);
            fs::write(w.join("one"), "x\n").unwrap();
            cases.push(("sha256-edit", r, w, false, false));
        }
        {
            let (r, w) = make_case("split-edit", false);
            git_ok(&r, &["config", "core.splitIndex", "true"]);
            add_wt(&r, &w);
            git_ok(&w, &["update-index", "--split-index"]);
            fs::write(w.join("one"), "q\n").unwrap();
            cases.push(("split-edit", r, w, false, false));
        }
        {
            let (r, w) = make_case("nested-repo", false);
            add_wt(&r, &w);
            fs::create_dir_all(w.join("nest")).unwrap();
            git_ok(&w.join("nest"), &["init", "--quiet", "-b", "main"]);
            fs::write(w.join("nest/x"), "x\n").unwrap();
            cases.push(("nested-repo", r, w, false, false));
        }
        {
            let (r, w) = make_case("lfs-clean-with-obj", false);
            let (hex, ptr) = lfs_ptr(b"data");
            fs::write(r.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
            fs::write(r.join("x.bin"), &ptr).unwrap();
            git_ok(&r, &["add", "."]);
            git_ok(&r, &["commit", "--quiet", "-m", "lfs"]);
            let obj = r
                .join(".git/lfs/objects")
                .join(&hex[..2])
                .join(&hex[2..4])
                .join(&hex);
            fs::create_dir_all(obj.parent().unwrap()).unwrap();
            fs::write(&obj, b"data").unwrap();
            add_wt(&r, &w);
            fs::write(w.join("x.bin"), b"data").unwrap();
            cases.push(("lfs-clean-with-obj", r, w, false, true));
        }
        {
            let (r, w) = make_case("lfs-missing-obj", false);
            let (_, ptr) = lfs_ptr(b"only-copy");
            fs::write(r.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
            fs::write(r.join("x.bin"), &ptr).unwrap();
            git_ok(&r, &["add", "."]);
            git_ok(&r, &["commit", "--quiet", "-m", "lfs"]);
            add_wt(&r, &w);
            fs::write(w.join("x.bin"), b"only-copy").unwrap();
            cases.push(("lfs-missing-obj", r, w, false, false));
        }
        {
            let (r, w) = make_case("lfs-wrong-obj", false);
            let (hex, ptr) = lfs_ptr(b"data");
            fs::write(r.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
            fs::write(r.join("x.bin"), &ptr).unwrap();
            git_ok(&r, &["add", "."]);
            git_ok(&r, &["commit", "--quiet", "-m", "lfs"]);
            let obj = r
                .join(".git/lfs/objects")
                .join(&hex[..2])
                .join(&hex[2..4])
                .join(&hex);
            fs::create_dir_all(obj.parent().unwrap()).unwrap();
            fs::write(&obj, b"datb").unwrap();
            add_wt(&r, &w);
            fs::write(w.join("x.bin"), b"data").unwrap();
            cases.push(("lfs-wrong-obj", r, w, false, false));
        }
        {
            let (r, w) = make_case("lfs-edit", false);
            let (hex, ptr) = lfs_ptr(b"data");
            fs::write(r.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
            fs::write(r.join("x.bin"), &ptr).unwrap();
            git_ok(&r, &["add", "."]);
            git_ok(&r, &["commit", "--quiet", "-m", "lfs"]);
            let obj = r
                .join(".git/lfs/objects")
                .join(&hex[..2])
                .join(&hex[2..4])
                .join(&hex);
            fs::create_dir_all(obj.parent().unwrap()).unwrap();
            fs::write(&obj, b"data").unwrap();
            add_wt(&r, &w);
            fs::write(w.join("x.bin"), b"datb").unwrap();
            cases.push(("lfs-edit", r, w, false, false));
        }
        for sub_case in ["sub-clean", "sub-edit", "sub-untracked", "sub-unborn"] {
            let (r, w) = make_case(sub_case, false);
            git_ok(
                &r,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "add",
                    "--quiet",
                    sub_src.to_str().unwrap(),
                    "sub",
                ],
            );
            git_ok(&r, &["commit", "--quiet", "-m", "sub"]);
            add_wt(&r, &w);
            git_ok(
                &w,
                &[
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "update",
                    "--init",
                    "--quiet",
                ],
            );
            match sub_case {
                "sub-edit" => fs::write(w.join("sub/s"), "x\n").unwrap(),
                "sub-untracked" => fs::write(w.join("sub/n"), "x\n").unwrap(),
                "sub-unborn" => {
                    fs::remove_dir_all(w.join("sub")).unwrap();
                    fs::create_dir_all(w.join("sub")).unwrap();
                    git_ok(&w.join("sub"), &["init", "--quiet", "-b", "main"]);
                    fs::write(w.join("sub/x"), "x\n").unwrap();
                }
                _ => {}
            }
            cases.push((sub_case, r, w, true, false));
        }

        let slots = Arc::new(Semaphore::new(STATUS_CONCURRENCY));
        let classify = |porcelain: &str| -> (bool, Vec<String>) {
            let mut dirty = false;
            let mut ignored = Vec::new();
            for rec in porcelain.split('\0').filter(|r| !r.is_empty()) {
                if let Some(p) = rec.strip_prefix("!! ") {
                    ignored.push(p.to_string());
                } else {
                    dirty = true;
                }
            }
            (dirty, ignored)
        };
        let wrap_git = root.join("home-git");
        fs::write(
            &wrap_git,
            format!(
                "#!/bin/sh\nexport HOME='{}'\nunset XDG_CONFIG_HOME\nexport GIT_CONFIG_NOSYSTEM=1\nexec git \"$@\"\n",
                fake_home.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrap_git, fs::Permissions::from_mode(0o755)).unwrap();

        for (name, repo, wt, old_sub_kept, allow_lfs_clean) in cases {
            let old_out = run_git(
                &wt,
                &[
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "core.fileMode=true",
                    "status",
                    "--porcelain",
                    "-z",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "--untracked-files=all",
                    "--ignored=matching",
                ],
            );
            let old_ok = old_out.status.success();
            let old_str = String::from_utf8_lossy(&old_out.stdout).into_owned();
            let (old_dirty, old_ignored) = classify(&old_str);
            let old_keeps = !old_ok || old_dirty || old_sub_kept;

            let new_res = worktree_status_info(
                wrap_git.to_str().unwrap(),
                None,
                &slots,
                repo.to_str().unwrap(),
                wt.to_str().unwrap(),
                5_000,
                None,
            )
            .await;
            let (new_keeps, new_ignored) = match &new_res {
                Err(_) => (true, Vec::new()),
                Ok(st) => {
                    let (d, ign) = classify(&st.porcelain);
                    (d || st.has_submodule, ign)
                }
            };

            if old_keeps && !allow_lfs_clean {
                assert!(
                    new_keeps,
                    "REGRESSION on {name}: baseline kept (ok={old_ok}, dirty={old_dirty}, sub={old_sub_kept}, out={old_str:?}), new did NOT keep ({new_res:?})"
                );
            }
            if !old_keeps && !allow_lfs_clean && new_res.is_ok() {
                assert!(
                    !new_keeps || name == "filter-clean",
                    "unexpected keep on clean case {name}: new={new_res:?}"
                );
                assert_eq!(
                    new_ignored, old_ignored,
                    "ignored mismatch on clean case {name}: old={old_ignored:?} new={new_ignored:?}"
                );
            }
            if allow_lfs_clean {
                assert!(
                    !new_keeps,
                    "expected clean LFS with local object on {name}, got {new_res:?}"
                );
            }
        }
    }
}
