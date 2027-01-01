//! On-demand, read-only diff of a Fleet thread's worktree before its push.
//!
//! Reads committed, staged, unstaged and untracked changes since the merge-base
//! with the thread's base branch, locally or across a remote machine via
//! `machine-call`. Never writes to the worktree, index, database, logs or
//! events, and never executes configuration from the untrusted repository.

use super::ahead_sandbox::CREDENTIAL_NAMES;
use super::dispatch::Dispatcher;
use super::machine;
use super::machine_link::LinkError;
use super::socket::{CallError, CallResult};
use crate::config::schema::env_name;
use crate::exec::spawn;
use crate::harness::run::AbortSignal;
use crate::peer::native::open_at;
use crate::storage::db::{DispatchState, Storage, ThreadKind, ThreadState};
use crate::time::{iso_string, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};

pub const METHOD: &str = "desktop-agent-change";

const PAGE_SIZE: usize = 20;
const MAX_PAGES: usize = 150;
const MAX_TOTAL_FILES: usize = PAGE_SIZE * MAX_PAGES;
const MAX_PATH_BYTES: usize = 1024;
const MAX_STATUS_BYTES: usize = 64;
const MAX_PATCH_CHARS: usize = 4000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_FILE_DIFF_LINES: u64 = 10_000;
const MAX_POINTER_BYTES: u64 = 8 * 1024;
const MAX_CONFIG_BYTES: usize = 256 * 1024;
const MAX_META_BYTES: usize = 1024 * 1024;
const MAX_BATCH_DIFF_BYTES: usize = 2 * 1024 * 1024;
const MAX_SINGLE_DIFF_BYTES: usize = 512 * 1024;
const MAX_NEUTRALIZED_DRIVERS: usize = 256;
const MAX_CHILDREN: usize = 32;
const LOCAL_BUDGET: Duration = Duration::from_secs(5);
const REMOTE_BUDGET: Duration = Duration::from_secs(10);
const CONCURRENCY: usize = 4;
const BINARY_PROBE_BYTES: usize = 8192;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: String,
    thread: String,
    page: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileEntry {
    path: String,
    previous_path: Option<String>,
    status: String,
    additions: Option<u64>,
    deletions: Option<u64>,
    partial: bool,
    patch: Option<String>,
    binary: bool,
    too_large: bool,
    secret: bool,
}

/// Shared reader for `desktop-agent-change` requests.
pub struct DraftChange {
    storage: Rc<Storage>,
    dispatcher: Rc<Dispatcher>,
    git: String,
    slots: Arc<Semaphore>,
}

impl DraftChange {
    pub fn new(storage: Rc<Storage>, dispatcher: Rc<Dispatcher>, git: String) -> Self {
        Self {
            storage,
            dispatcher,
            git,
            slots: Arc::new(Semaphore::new(CONCURRENCY)),
        }
    }

    pub async fn call(
        self: Rc<Self>,
        params: Option<Value>,
        signal: Rc<AbortSignal>,
    ) -> CallResult<Value> {
        let req: Request =
            serde_json::from_value(params.unwrap_or_default()).map_err(|_| invalid())?;
        let page = req.page.unwrap_or(1);
        if req.epoch != self.storage.journal_epoch()?
            || req.thread.is_empty()
            || req.thread.len() > 128
            || req.thread.chars().any(|c| c.is_control() || is_bidi(c))
            || !(1..=MAX_PAGES).contains(&page)
        {
            return Err(invalid());
        }

        if let Some(thread) = self.storage.thread(&req.thread)? {
            if thread.kind == ThreadKind::Discussion
                || (thread.state == ThreadState::Resolved && thread.kept.is_none())
            {
                return Ok(state("refused"));
            }
            let Some(repo) = thread.repo.as_deref() else {
                return Ok(state("refused"));
            };
            match fs::symlink_metadata(&thread.dir) {
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(state("gone")),
                Err(_) => return Ok(state("unavailable")),
                Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                    return Ok(state("refused"));
                }
                Ok(_) => {}
            }
            let Some(base_ref) = thread.base.as_deref() else {
                return Ok(state("unavailable"));
            };
            if !valid_ref_name(base_ref) {
                return Ok(state("refused"));
            }
            match verify_worktree_registration(repo, &thread.dir) {
                Registration::Valid => {}
                Registration::Gone => return Ok(state("gone")),
                Registration::Refused => return Ok(state("refused")),
            }
            let deadline = Instant::now() + LOCAL_BUDGET;
            let permit = tokio::select! {
                biased;
                () = signal.wait_aborted() => {
                    return Err(CallError::other("agent change read cancelled"));
                }
                permit = timeout_at(deadline, Arc::clone(&self.slots).acquire_owned()) => {
                    match permit {
                        Ok(Ok(permit)) => permit,
                        _ => return Ok(state("unavailable")),
                    }
                }
            };
            let _permit = permit;
            let result = self
                .read_local(&thread.dir, base_ref, page, deadline, &signal)
                .await;
            return match result {
                Ok(value) => Ok(value),
                Err(ReadError::Cancelled) => Err(CallError::other("agent change read cancelled")),
                Err(ReadError::Gone) => Ok(state("gone")),
                Err(ReadError::Refused) => Ok(state("refused")),
                Err(ReadError::Unavailable) => {
                    if matches!(fs::symlink_metadata(&thread.dir), Err(e) if e.kind() == ErrorKind::NotFound)
                    {
                        Ok(state("gone"))
                    } else {
                        Ok(state("unavailable"))
                    }
                }
            };
        }

        let remote = self
            .storage
            .dispatches_by_ref(&req.thread)?
            .into_iter()
            .find(|dispatch| dispatch.thread.as_deref() == Some(req.thread.as_str()));
        let Some(dispatch) = remote else {
            return Ok(state("refused"));
        };
        if dispatch.state != DispatchState::Started || dispatch.kind == ThreadKind::Discussion {
            return Ok(state("refused"));
        }

        let forwarded = json!({
            "fleet": dispatch.fleet,
            "dispatch": dispatch.id,
            "method": METHOD,
            "params": {
                "epoch": dispatch.fleet,
                "thread": req.thread,
                "page": page,
            },
        });
        let answer = tokio::select! {
            biased;
            () = signal.wait_aborted() => {
                return Err(CallError::other("agent change read cancelled"));
            }
            reply = self.dispatcher.ask(&dispatch.ssh, machine::CALL, forwarded, REMOTE_BUDGET) => reply,
        };
        match answer {
            Ok(value) => {
                if valid_remote_reply(&value) {
                    Ok(value)
                } else {
                    Ok(state("unavailable"))
                }
            }
            Err(LinkError::Answered { code, .. }) if code == "refused" || code == "forbidden" => {
                Ok(state("refused"))
            }
            Err(LinkError::Answered { code, message }) if code == "invalid" => {
                Err(CallError::range(message))
            }
            Err(_) => Ok(state("unavailable")),
        }
    }

    async fn read_local(
        &self,
        dir: &str,
        base_ref: &str,
        page: usize,
        deadline: Instant,
        signal: &AbortSignal,
    ) -> Result<Value, ReadError> {
        let mut budget = ChildBudget::new(deadline);
        let base_env = git_base_env(dir);

        let config_out = run_git(
            &self.git,
            dir,
            &["config", "--list", "--null"],
            &base_env,
            MAX_CONFIG_BYTES,
            &mut budget,
            signal,
        )
        .await?;
        let overrides = extract_config_overrides(&config_out)?;
        let env = with_config_overrides(&base_env, &overrides);

        let head_spec = "HEAD^{commit}";
        let base_spec = format!("{base_ref}^{{commit}}");
        let rev_out = run_git(
            &self.git,
            dir,
            &["rev-parse", head_spec, &base_spec],
            &env,
            4096,
            &mut budget,
            signal,
        )
        .await?;
        let rev_text = String::from_utf8_lossy(&rev_out);
        let mut oids = rev_text.lines().map(str::trim).filter(|s| !s.is_empty());
        let (Some(head_sha), Some(base_tip)) = (oids.next(), oids.next()) else {
            return Err(ReadError::Unavailable);
        };
        if oids.next().is_some() || !is_oid(head_sha) || !is_oid(base_tip) {
            return Err(ReadError::Unavailable);
        }
        let head_sha = head_sha.to_owned();
        let base_tip = base_tip.to_owned();

        let base_sha = match run_git_status(
            &self.git,
            dir,
            &["merge-base", "--", &base_tip, &head_sha],
            &env,
            4096,
            &mut budget,
            signal,
        )
        .await?
        {
            GitStatus::Ok(bytes) => {
                let candidate = String::from_utf8_lossy(&bytes).trim().to_owned();
                if is_oid(&candidate) {
                    candidate
                } else {
                    return Err(ReadError::Unavailable);
                }
            }
            GitStatus::Exit(Some(1)) => base_tip,
            GitStatus::Exit(_) => return Err(ReadError::Unavailable),
        };

        let status_out = run_git(
            &self.git,
            dir,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignored=no",
                "--ignore-submodules=all",
                "--no-renames",
            ],
            &env,
            MAX_META_BYTES,
            &mut budget,
            signal,
        )
        .await?;
        let (uncommitted, untracked_paths) = parse_status_z(&status_out);

        let name_status_out = run_git(
            &self.git,
            dir,
            &[
                "diff-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--ignore-submodules=all",
                "--submodule=short",
                "-M",
                "--name-status",
                "-z",
                &base_sha,
                "--",
            ],
            &env,
            MAX_META_BYTES,
            &mut budget,
            signal,
        )
        .await?;
        let numstat_out = run_git(
            &self.git,
            dir,
            &[
                "diff-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--ignore-submodules=all",
                "--submodule=short",
                "-M",
                "--numstat",
                "-z",
                &base_sha,
                "--",
            ],
            &env,
            MAX_META_BYTES,
            &mut budget,
            signal,
        )
        .await?;

        let mut all = parse_tracked(&name_status_out, &numstat_out);
        let tracked_paths: HashSet<Vec<u8>> =
            all.iter().map(|item| item.raw_path.clone()).collect();
        for raw_path in untracked_paths {
            if !tracked_paths.contains(&raw_path) {
                all.push(RawFile {
                    raw_path,
                    raw_previous: None,
                    status: "untracked",
                    additions: None,
                    deletions: None,
                    binary: false,
                    tracked: false,
                });
            }
        }
        all.sort_by(|a, b| a.raw_path.cmp(&b.raw_path));

        let list_partial = all.len() > MAX_TOTAL_FILES;
        if list_partial {
            all.truncate(MAX_TOTAL_FILES);
        }
        let total = all.len();
        let start = (page - 1) * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(total);
        let more = end < total;

        let slice = if start < total { &all[start..end] } else { &[] };

        let root_fd = open_worktree_dir(dir)?;
        let entries = self
            .build_page_entries(dir, &root_fd, &base_sha, slice, &env, &mut budget, signal)
            .await?;

        Ok(json!({
            "version": 1,
            "state": "ok",
            "at": iso_string(now_ms()),
            "base": base_sha,
            "head": head_sha,
            "uncommitted": uncommitted,
            "page": page,
            "total": total,
            "more": more,
            "partial": list_partial,
            "files": entries,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn build_page_entries(
        &self,
        dir: &str,
        root_fd: &File,
        base_sha: &str,
        slice: &[RawFile],
        env: &[(String, String)],
        budget: &mut ChildBudget,
        signal: &AbortSignal,
    ) -> Result<Vec<FileEntry>, ReadError> {
        let mut classified: Vec<PreFile<'_>> = Vec::with_capacity(slice.len());
        let mut batch_indices = Vec::new();
        let mut single_indices = Vec::new();

        for (index, item) in slice.iter().enumerate() {
            let raw_path_str = String::from_utf8_lossy(&item.raw_path);
            let raw_prev_str = item.raw_previous.as_deref().map(String::from_utf8_lossy);
            let (clean_p, path_cut) = clean_and_cut_path(&raw_path_str);
            let (clean_prev, prev_cut) = match &raw_prev_str {
                Some(prev) => {
                    let (cleaned, cut) = clean_and_cut_path(prev);
                    (Some(cleaned), cut)
                }
                None => (None, false),
            };
            let secret = is_secret_path(&raw_path_str)
                || is_secret_path(&clean_p)
                || raw_prev_str.as_deref().is_some_and(is_secret_path)
                || clean_prev.as_deref().is_some_and(is_secret_path);

            let mut too_large = false;
            if !secret && item.tracked && !item.binary {
                let line_sum = item
                    .additions
                    .unwrap_or(0)
                    .saturating_add(item.deletions.unwrap_or(0));
                if line_sum > MAX_FILE_DIFF_LINES {
                    too_large = true;
                } else if item.status != "removed"
                    && let Some(size) = safe_regular_file_size(root_fd, &item.raw_path)
                    && size > MAX_FILE_BYTES
                {
                    too_large = true;
                }
                if !too_large {
                    if is_batchable_path(&item.raw_path)
                        && item.raw_previous.as_deref().is_none_or(is_batchable_path)
                    {
                        batch_indices.push(index);
                    } else {
                        single_indices.push(index);
                    }
                }
            }

            classified.push(PreFile {
                raw: item,
                clean_path: clean_p,
                clean_prev,
                path_cut: path_cut || prev_cut,
                secret,
                too_large,
            });
        }

        let mut tracked_patches: BTreeMap<usize, TrackedPatch> = BTreeMap::new();
        if !batch_indices.is_empty() {
            let mut pathspecs: Vec<String> = Vec::new();
            for &idx in &batch_indices {
                let item = classified[idx].raw;
                if let Some(prev) = &item.raw_previous {
                    pathspecs.push(String::from_utf8_lossy(prev).into_owned());
                }
                pathspecs.push(String::from_utf8_lossy(&item.raw_path).into_owned());
            }
            match self
                .run_diff_for_paths(
                    dir,
                    base_sha,
                    &pathspecs,
                    MAX_BATCH_DIFF_BYTES,
                    env,
                    budget,
                    signal,
                )
                .await
            {
                Ok(diff_bytes) => {
                    let sections = split_diff_sections(&diff_bytes);
                    for &idx in &batch_indices {
                        let item = classified[idx].raw;
                        let old_p = item
                            .raw_previous
                            .as_deref()
                            .unwrap_or(item.raw_path.as_slice());
                        let expected_header = format!(
                            "diff --git a/{} b/{}",
                            String::from_utf8_lossy(old_p),
                            String::from_utf8_lossy(&item.raw_path)
                        );
                        if let Some(section) = sections.get(expected_header.as_str()) {
                            tracked_patches.insert(idx, extract_tracked_patch(section));
                        }
                    }
                }
                Err(DiffFailure::TooLarge) => {
                    single_indices.extend(batch_indices);
                }
                Err(DiffFailure::Read(error)) => return Err(error),
            }
        }

        for idx in single_indices {
            let item = classified[idx].raw;
            let mut pathspecs = Vec::new();
            if let Some(prev) = &item.raw_previous {
                pathspecs.push(String::from_utf8_lossy(prev).into_owned());
            }
            pathspecs.push(String::from_utf8_lossy(&item.raw_path).into_owned());
            match self
                .run_diff_for_paths(
                    dir,
                    base_sha,
                    &pathspecs,
                    MAX_SINGLE_DIFF_BYTES,
                    env,
                    budget,
                    signal,
                )
                .await
            {
                Ok(diff_bytes) => {
                    let section = String::from_utf8_lossy(&diff_bytes);
                    tracked_patches.insert(idx, extract_tracked_patch(&section));
                }
                Err(DiffFailure::TooLarge) => {
                    classified[idx].too_large = true;
                }
                Err(DiffFailure::Read(error)) => return Err(error),
            }
        }

        let mut entries = Vec::with_capacity(classified.len());
        for (idx, info) in classified.into_iter().enumerate() {
            let status = cut_bytes(info.raw.status, MAX_STATUS_BYTES).0.to_owned();
            if info.secret {
                entries.push(FileEntry {
                    path: info.clean_path,
                    previous_path: info.clean_prev,
                    status,
                    additions: None,
                    deletions: None,
                    partial: true,
                    patch: None,
                    binary: false,
                    too_large: false,
                    secret: true,
                });
                continue;
            }
            if info.raw.tracked {
                if info.raw.binary {
                    entries.push(FileEntry {
                        path: info.clean_path,
                        previous_path: info.clean_prev,
                        status,
                        additions: None,
                        deletions: None,
                        partial: true,
                        patch: None,
                        binary: true,
                        too_large: false,
                        secret: false,
                    });
                    continue;
                }
                if info.too_large {
                    entries.push(FileEntry {
                        path: info.clean_path,
                        previous_path: info.clean_prev,
                        status,
                        additions: info.raw.additions,
                        deletions: info.raw.deletions,
                        partial: true,
                        patch: None,
                        binary: false,
                        too_large: true,
                        secret: false,
                    });
                    continue;
                }
                let entry = match tracked_patches.remove(&idx) {
                    Some(TrackedPatch::Binary) => FileEntry {
                        path: info.clean_path,
                        previous_path: info.clean_prev,
                        status,
                        additions: None,
                        deletions: None,
                        partial: true,
                        patch: None,
                        binary: true,
                        too_large: false,
                        secret: false,
                    },
                    Some(TrackedPatch::Hunks(raw_patch)) => {
                        let (cleaned, cut) = clean_and_cut_patch(&raw_patch);
                        FileEntry {
                            path: info.clean_path,
                            previous_path: info.clean_prev,
                            status,
                            additions: info.raw.additions,
                            deletions: info.raw.deletions,
                            partial: info.path_cut || cut,
                            patch: Some(cleaned),
                            binary: false,
                            too_large: false,
                            secret: false,
                        }
                    }
                    Some(TrackedPatch::Empty) => {
                        let empty_file = matches!(info.raw.status, "added" | "removed")
                            && info.raw.additions == Some(0)
                            && info.raw.deletions == Some(0);
                        let pure_rename = matches!(info.raw.status, "renamed" | "copied")
                            && info.raw.additions == Some(0)
                            && info.raw.deletions == Some(0);
                        FileEntry {
                            path: info.clean_path,
                            previous_path: info.clean_prev,
                            status,
                            additions: info.raw.additions,
                            deletions: info.raw.deletions,
                            partial: info.path_cut || (!empty_file && !pure_rename),
                            patch: empty_file.then(String::new),
                            binary: false,
                            too_large: false,
                            secret: false,
                        }
                    }
                    None => FileEntry {
                        path: info.clean_path,
                        previous_path: info.clean_prev,
                        status,
                        additions: info.raw.additions,
                        deletions: info.raw.deletions,
                        partial: true,
                        patch: None,
                        binary: false,
                        too_large: false,
                        secret: false,
                    },
                };
                entries.push(entry);
                continue;
            }

            let entry = match read_untracked_file(root_fd, &info.raw.raw_path) {
                UntrackedContent::Text(bytes) => {
                    if bytes.is_empty() {
                        FileEntry {
                            path: info.clean_path,
                            previous_path: None,
                            status,
                            additions: Some(0),
                            deletions: Some(0),
                            partial: info.path_cut,
                            patch: Some(String::new()),
                            binary: false,
                            too_large: false,
                            secret: false,
                        }
                    } else {
                        let text = String::from_utf8_lossy(&bytes);
                        let (lines_count, raw_patch) = format_untracked_patch(&text);
                        let (cleaned, cut) = clean_and_cut_patch(&raw_patch);
                        FileEntry {
                            path: info.clean_path,
                            previous_path: None,
                            status,
                            additions: Some(lines_count),
                            deletions: Some(0),
                            partial: info.path_cut || cut,
                            patch: Some(cleaned),
                            binary: false,
                            too_large: false,
                            secret: false,
                        }
                    }
                }
                UntrackedContent::Binary => FileEntry {
                    path: info.clean_path,
                    previous_path: None,
                    status,
                    additions: None,
                    deletions: None,
                    partial: true,
                    patch: None,
                    binary: true,
                    too_large: false,
                    secret: false,
                },
                UntrackedContent::TooLarge => FileEntry {
                    path: info.clean_path,
                    previous_path: None,
                    status,
                    additions: None,
                    deletions: None,
                    partial: true,
                    patch: None,
                    binary: false,
                    too_large: true,
                    secret: false,
                },
                UntrackedContent::Symlink
                | UntrackedContent::NonRegular
                | UntrackedContent::Missing => FileEntry {
                    path: info.clean_path,
                    previous_path: None,
                    status,
                    additions: None,
                    deletions: None,
                    partial: true,
                    patch: None,
                    binary: false,
                    too_large: false,
                    secret: false,
                },
            };
            entries.push(entry);
        }

        Ok(entries)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_diff_for_paths(
        &self,
        dir: &str,
        base_sha: &str,
        pathspecs: &[String],
        max_bytes: usize,
        env: &[(String, String)],
        budget: &mut ChildBudget,
        signal: &AbortSignal,
    ) -> Result<Vec<u8>, DiffFailure> {
        let mut args: Vec<&str> = vec![
            "--literal-pathspecs",
            "diff-index",
            "-p",
            "-U3",
            "-M",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=all",
            "--submodule=short",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            base_sha,
            "--",
        ];
        args.extend(pathspecs.iter().map(String::as_str));
        match run_git_raw(&self.git, dir, &args, env, max_bytes, budget, signal).await {
            Ok(GitRaw::Exited(Some(0), bytes)) => Ok(bytes),
            Ok(GitRaw::MaxBuffer) => Err(DiffFailure::TooLarge),
            Ok(GitRaw::Exited(..)) => Err(DiffFailure::Read(ReadError::Unavailable)),
            Err(error) => Err(DiffFailure::Read(error)),
        }
    }
}

struct PreFile<'a> {
    raw: &'a RawFile,
    clean_path: String,
    clean_prev: Option<String>,
    path_cut: bool,
    secret: bool,
    too_large: bool,
}

struct RawFile {
    raw_path: Vec<u8>,
    raw_previous: Option<Vec<u8>>,
    status: &'static str,
    additions: Option<u64>,
    deletions: Option<u64>,
    binary: bool,
    tracked: bool,
}

enum TrackedPatch {
    Hunks(String),
    Binary,
    Empty,
}

enum UntrackedContent {
    Text(Vec<u8>),
    Binary,
    TooLarge,
    Symlink,
    NonRegular,
    Missing,
}

#[derive(Debug)]
enum ReadError {
    Cancelled,
    Gone,
    Refused,
    Unavailable,
}

enum DiffFailure {
    TooLarge,
    Read(ReadError),
}

enum Registration {
    Valid,
    Gone,
    Refused,
}

fn invalid() -> CallError {
    CallError::range("invalid agent change request")
}

fn state(name: &str) -> Value {
    json!({ "version": 1, "state": name })
}

fn valid_remote_reply(value: &Value) -> bool {
    value["version"] == 1
        && matches!(
            value["state"].as_str(),
            Some("ok" | "refused" | "gone" | "unavailable")
        )
}

fn valid_ref_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || is_bidi(c))
}

fn is_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn cut_bytes(s: &str, max: usize) -> (&str, bool) {
    if s.len() <= max {
        return (s, false);
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    (&s[..end], true)
}

fn clean_and_cut_path(raw: &str) -> (String, bool) {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi(c))
        .collect();
    let (cut, truncated) = cut_bytes(&cleaned, MAX_PATH_BYTES);
    (cut.to_owned(), truncated)
}

fn clean_and_cut_patch(raw: &str) -> (String, bool) {
    let mut out = String::with_capacity(raw.len().min(MAX_PATCH_CHARS * 2));
    let mut count = 0usize;
    let mut truncated = false;
    for c in raw.chars() {
        if c == '\r' || is_bidi(c) || (c.is_control() && !matches!(c, '\n' | '\t')) {
            continue;
        }
        if count >= MAX_PATCH_CHARS {
            truncated = true;
            break;
        }
        out.push(c);
        count += 1;
    }
    (out, truncated)
}

/// Whether `path` looks like a secret file (`.env`, private keys, credentials).
/// Reuses `config::schema::env_name` and `ahead_sandbox::CREDENTIAL_NAMES`.
pub(crate) fn is_secret_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let lower = normalized.to_ascii_lowercase();
    let segments: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return false;
    }
    for &seg in &segments {
        if env_name(seg) || seg == ".envrc" || seg.ends_with(".env") {
            return true;
        }
        if matches!(
            seg,
            ".ssh"
                | ".aws"
                | ".azure"
                | ".gnupg"
                | ".netrc"
                | "_netrc"
                | ".git-credentials"
                | ".npmrc"
                | ".pypirc"
                | ".docker"
                | ".kube"
                | ".claude.json"
                | ".htpasswd"
                | ".pgpass"
                | ".my.cnf"
                | ".dockercfg"
        ) {
            return true;
        }
    }
    for &cred in CREDENTIAL_NAMES {
        let cred_lower = cred.to_ascii_lowercase();
        if cred_lower.contains('/')
            && (lower == cred_lower
                || lower.ends_with(&format!("/{cred_lower}"))
                || lower.starts_with(&format!("{cred_lower}/"))
                || lower.contains(&format!("/{cred_lower}/")))
        {
            return true;
        }
    }
    let Some(&base) = segments.last() else {
        return false;
    };
    const SECRET_EXTENSIONS: &[&str] = &[
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".p8",
        ".pkcs8",
        ".pkcs12",
        ".jks",
        ".keystore",
        ".kdbx",
        ".ppk",
        ".ovpn",
        ".age",
        ".gpg",
    ];
    if SECRET_EXTENSIONS.iter().any(|ext| base.ends_with(ext)) {
        return true;
    }
    const SSH_KEYS: &[&str] = &[
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "id_ecdsa_sk",
        "id_ed25519_sk",
    ];
    if !base.ends_with(".pub")
        && SSH_KEYS.iter().any(|prefix| {
            base == *prefix
                || base
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(['_', '-', '.']))
        })
    {
        return true;
    }
    if matches!(
        base,
        "credentials"
            | "credentials.json"
            | "credentials.toml"
            | "credentials.yml"
            | "credentials.yaml"
            | "secrets.json"
            | "secrets.toml"
            | "secrets.yml"
            | "secrets.yaml"
            | "secret.json"
            | "secret.toml"
            | "secret.yml"
            | "secret.yaml"
            | "tokens.json"
            | "auth.json"
            | ".token"
    ) {
        return true;
    }
    if base.starts_with("service-account") && base.ends_with(".json") {
        return true;
    }
    false
}

fn read_pointer_file(path: &Path) -> Result<String, std::io::Error> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_POINTER_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_POINTER_BYTES {
        return Err(std::io::Error::other("pointer too large"));
    }
    String::from_utf8(bytes).map_err(|_| std::io::Error::other("non-utf8 pointer"))
}

fn repo_common_git_dir(repo: &Path) -> Option<PathBuf> {
    let canonical_repo = fs::canonicalize(repo).ok()?;
    let dot_git = canonical_repo.join(".git");
    match fs::symlink_metadata(&dot_git) {
        Ok(meta) if meta.is_dir() => fs::canonicalize(&dot_git).ok(),
        Ok(meta) if meta.is_file() => {
            let text = read_pointer_file(&dot_git).ok()?;
            let pointed = text
                .strip_prefix("gitdir: ")?
                .trim_end_matches(['\r', '\n']);
            if pointed.is_empty() {
                return None;
            }
            let gitdir = fs::canonicalize(canonical_repo.join(pointed)).ok()?;
            let commondir = gitdir.join("commondir");
            if fs::symlink_metadata(&commondir).is_ok() {
                let common = read_pointer_file(&commondir).ok()?;
                let common = common.trim_end_matches(['\r', '\n']);
                fs::canonicalize(gitdir.join(common)).ok()
            } else {
                Some(gitdir)
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if canonical_repo.join("HEAD").is_file()
                && canonical_repo.join("objects").is_dir()
                && canonical_repo.join("refs").is_dir()
            {
                Some(canonical_repo)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Pure-filesystem verification that `dir` is a real linked worktree registered
/// under `repo`'s common git directory, and not the shared repo itself or a
/// symlink. Runs zero git processes.
fn verify_worktree_registration(repo: &str, dir: &str) -> Registration {
    let Ok(canonical_dir) = fs::canonicalize(dir) else {
        return Registration::Gone;
    };
    let Ok(canonical_repo) = fs::canonicalize(repo) else {
        return Registration::Refused;
    };
    if canonical_dir == canonical_repo {
        return Registration::Refused;
    }
    let Some(expected_common) = repo_common_git_dir(&canonical_repo) else {
        return Registration::Refused;
    };
    let dot_git = canonical_dir.join(".git");
    let text = match read_pointer_file(&dot_git) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Registration::Gone,
        Err(_) => return Registration::Refused,
    };
    let Some(pointed) = text
        .strip_prefix("gitdir: ")
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty())
    else {
        return Registration::Refused;
    };
    let Ok(gitdir) = fs::canonicalize(canonical_dir.join(pointed)) else {
        return Registration::Refused;
    };
    let Ok(common_text) = read_pointer_file(&gitdir.join("commondir")) else {
        return Registration::Refused;
    };
    let common_rel = common_text.trim_end_matches(['\r', '\n']);
    if common_rel.is_empty() {
        return Registration::Refused;
    }
    let Ok(common) = fs::canonicalize(gitdir.join(common_rel)) else {
        return Registration::Refused;
    };
    if common != expected_common || gitdir.parent() != Some(common.join("worktrees").as_path()) {
        return Registration::Refused;
    }
    let Ok(back_text) = read_pointer_file(&gitdir.join("gitdir")) else {
        return Registration::Refused;
    };
    let back_rel = back_text.trim_end_matches(['\r', '\n']);
    if back_rel.is_empty() {
        return Registration::Refused;
    }
    let Ok(back_path) = fs::canonicalize(gitdir.join(back_rel)) else {
        return Registration::Refused;
    };
    if back_path != dot_git {
        return Registration::Refused;
    }
    Registration::Valid
}

fn open_worktree_dir(dir: &str) -> Result<File, ReadError> {
    File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(dir)
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => ReadError::Gone,
            _ => ReadError::Refused,
        })
}

/// Walks every path segment from `root` with `O_NOFOLLOW`, rejecting symlinks,
/// `..`, `.git`, and cross-device jumps.
fn open_worktree_file_nofollow(root: &File, rel: &[u8]) -> Result<File, OpenNoFollowError> {
    let root_dev = root.metadata().map_err(|_| OpenNoFollowError::Other)?.dev();
    let segments: Vec<&[u8]> = rel.split(|&b| b == b'/').collect();
    if segments.is_empty() {
        return Err(OpenNoFollowError::Other);
    }
    for &seg in &segments {
        if seg.is_empty()
            || seg == b"."
            || seg == b".."
            || seg.eq_ignore_ascii_case(b".git")
            || seg.contains(&0)
        {
            return Err(OpenNoFollowError::Other);
        }
    }
    let mut current_owned: Option<File> = None;
    for &dir_seg in &segments[..segments.len() - 1] {
        let parent_fd = current_owned.as_ref().unwrap_or(root).as_raw_fd();
        let cname = CString::new(dir_seg).map_err(|_| OpenNoFollowError::Other)?;
        // SAFETY: `parent_fd` is an open directory descriptor and `cname` is NUL-terminated.
        let fd = unsafe {
            libc::openat(
                parent_fd,
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(classify_errno(std::io::Error::last_os_error()));
        }
        // SAFETY: `fd` was just returned by `openat`.
        let next = unsafe { File::from_raw_fd(fd) };
        let meta = next.metadata().map_err(|_| OpenNoFollowError::Other)?;
        if meta.dev() != root_dev || !meta.is_dir() {
            return Err(OpenNoFollowError::Other);
        }
        current_owned = Some(next);
    }
    let leaf = segments[segments.len() - 1];
    let parent = current_owned.as_ref().unwrap_or(root);
    let leaf_str = std::str::from_utf8(leaf).ok();
    let file = if let Some(name) = leaf_str {
        open_at(
            parent,
            name,
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    } else {
        let cname = CString::new(leaf).map_err(|_| OpenNoFollowError::Other)?;
        // SAFETY: `parent` is an open directory descriptor and `cname` is NUL-terminated.
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            // SAFETY: `fd` was just returned by `openat`.
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    }
    .map_err(classify_errno)?;
    let meta = file.metadata().map_err(|_| OpenNoFollowError::Other)?;
    if meta.dev() != root_dev || !meta.is_file() {
        return Err(OpenNoFollowError::NonRegular);
    }
    Ok(file)
}

enum OpenNoFollowError {
    Symlink,
    Missing,
    NonRegular,
    Other,
}

fn classify_errno(error: std::io::Error) -> OpenNoFollowError {
    match error.raw_os_error() {
        Some(libc::ELOOP) => OpenNoFollowError::Symlink,
        Some(libc::ENOENT) => OpenNoFollowError::Missing,
        Some(libc::ENOTDIR) => OpenNoFollowError::Symlink,
        _ => OpenNoFollowError::Other,
    }
}

fn safe_regular_file_size(root: &File, rel: &[u8]) -> Option<u64> {
    let file = open_worktree_file_nofollow(root, rel).ok()?;
    let meta = file.metadata().ok()?;
    meta.is_file().then_some(meta.len())
}

fn read_untracked_file(root: &File, rel: &[u8]) -> UntrackedContent {
    let file = match open_worktree_file_nofollow(root, rel) {
        Ok(file) => file,
        Err(OpenNoFollowError::Symlink) => return UntrackedContent::Symlink,
        Err(OpenNoFollowError::Missing) => return UntrackedContent::Missing,
        Err(OpenNoFollowError::NonRegular | OpenNoFollowError::Other) => {
            return UntrackedContent::NonRegular;
        }
    };
    let Ok(meta) = file.metadata() else {
        return UntrackedContent::NonRegular;
    };
    if !meta.is_file() {
        return UntrackedContent::NonRegular;
    }
    if meta.len() > MAX_FILE_BYTES {
        return UntrackedContent::TooLarge;
    }
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(64 * 1024));
    if file
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return UntrackedContent::NonRegular;
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return UntrackedContent::TooLarge;
    }
    if bytes.iter().take(BINARY_PROBE_BYTES).any(|&b| b == 0) {
        return UntrackedContent::Binary;
    }
    UntrackedContent::Text(bytes)
}

fn format_untracked_patch(text: &str) -> (u64, String) {
    let ends_with_newline = text.ends_with('\n');
    let lines: Vec<&str> = text.split('\n').collect();
    let count = if ends_with_newline {
        lines.len() - 1
    } else {
        lines.len()
    };
    let header = if count == 1 {
        "@@ -0,0 +1 @@\n".to_owned()
    } else {
        format!("@@ -0,0 +1,{count} @@\n")
    };
    let mut out = String::with_capacity(header.len() + text.len() + count + 32);
    out.push_str(&header);
    for (idx, line) in lines.iter().take(count).enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push('+');
        out.push_str(line.strip_suffix('\r').unwrap_or(line));
    }
    if !ends_with_newline {
        out.push_str("\n\\ No newline at end of file");
    }
    (count as u64, out)
}

fn is_batchable_path(path: &[u8]) -> bool {
    !path
        .iter()
        .any(|&b| b < 0x20 || b == 0x7f || b == b'"' || b == b'\\')
        && !path.windows(3).any(|w| w == b" b/")
}

fn git_base_env(dir: &str) -> Vec<(String, String)> {
    let path = std::env::var("PATH")
        .unwrap_or_else(|_| "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin".into());
    let ceiling = Path::new(dir)
        .parent()
        .unwrap_or(Path::new("/"))
        .to_string_lossy()
        .into_owned();
    vec![
        ("PATH".into(), path),
        ("LC_ALL".into(), "C".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_ATTR_NOSYSTEM".into(), "1".into()),
        ("GIT_TEMPLATE_DIR".into(), String::new()),
        ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
        ("GIT_NO_LAZY_FETCH".into(), "1".into()),
        ("GIT_GRAFT_FILE".into(), "/dev/null".into()),
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("GIT_ASKPASS".into(), "/usr/bin/false".into()),
        ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
        ("GIT_PAGER".into(), "cat".into()),
        ("PAGER".into(), "cat".into()),
        ("GIT_CEILING_DIRECTORIES".into(), ceiling),
        ("GIT_WORK_TREE".into(), dir.into()),
    ]
}

fn extract_config_overrides(raw: &[u8]) -> Result<Vec<(String, String)>, ReadError> {
    let mut filters = BTreeSet::new();
    let mut diffs = BTreeSet::new();
    let mut submodules = BTreeSet::new();
    for entry in raw.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let key_bytes = match entry.iter().position(|&b| b == b'\n') {
            Some(pos) => &entry[..pos],
            None => entry,
        };
        let Ok(key) = std::str::from_utf8(key_bytes) else {
            continue;
        };
        if let Some(rest) = key.strip_prefix("filter.") {
            for suffix in [".clean", ".smudge", ".process", ".required"] {
                if let Some(driver) = rest.strip_suffix(suffix)
                    && !driver.is_empty()
                {
                    filters.insert(driver.to_owned());
                }
            }
        } else if let Some(rest) = key.strip_prefix("diff.") {
            for suffix in [".command", ".textconv", ".cachetextconv"] {
                if let Some(driver) = rest.strip_suffix(suffix)
                    && !driver.is_empty()
                {
                    diffs.insert(driver.to_owned());
                }
            }
        } else if let Some(rest) = key.strip_prefix("submodule.") {
            for suffix in [".update", ".ignore", ".fetchrecursesubmodules"] {
                if let Some(name) = rest.strip_suffix(suffix)
                    && !name.is_empty()
                {
                    submodules.insert(name.to_owned());
                }
            }
        }
    }
    if filters.len() + diffs.len() + submodules.len() > MAX_NEUTRALIZED_DRIVERS {
        return Err(ReadError::Unavailable);
    }
    let mut overrides = Vec::new();
    for driver in filters {
        overrides.push((format!("filter.{driver}.clean"), String::new()));
        overrides.push((format!("filter.{driver}.smudge"), String::new()));
        overrides.push((format!("filter.{driver}.process"), String::new()));
        overrides.push((format!("filter.{driver}.required"), "false".into()));
    }
    for driver in diffs {
        overrides.push((format!("diff.{driver}.command"), String::new()));
        overrides.push((format!("diff.{driver}.textconv"), String::new()));
        overrides.push((format!("diff.{driver}.cachetextconv"), "false".into()));
    }
    for name in submodules {
        overrides.push((format!("submodule.{name}.update"), "none".into()));
        overrides.push((format!("submodule.{name}.ignore"), "all".into()));
    }
    Ok(overrides)
}

fn with_config_overrides(
    base: &[(String, String)],
    overrides: &[(String, String)],
) -> Vec<(String, String)> {
    let mut env = base.to_vec();
    if overrides.is_empty() {
        return env;
    }
    env.push(("GIT_CONFIG_COUNT".into(), overrides.len().to_string()));
    for (idx, (key, value)) in overrides.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{idx}"), key.clone()));
        env.push((format!("GIT_CONFIG_VALUE_{idx}"), value.clone()));
    }
    env
}

struct ChildBudget {
    deadline: Instant,
    spawned: usize,
}

impl ChildBudget {
    fn new(deadline: Instant) -> Self {
        Self {
            deadline,
            spawned: 0,
        }
    }

    fn take(&mut self) -> Result<Instant, ReadError> {
        if self.spawned >= MAX_CHILDREN || Instant::now() >= self.deadline {
            return Err(ReadError::Unavailable);
        }
        self.spawned += 1;
        Ok(self.deadline)
    }
}

/// Ensures the child's process group is killed even if the caller's future is dropped.
struct GroupGuard(Option<i32>);

impl GroupGuard {
    fn kill_now(&mut self) {
        if let Some(pgid) = self.0.take() {
            let _ = crate::peer::native::kill(-pgid, libc::SIGKILL);
        }
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        self.kill_now();
    }
}

enum GitRaw {
    Exited(Option<i32>, Vec<u8>),
    MaxBuffer,
}

enum GitStatus {
    Ok(Vec<u8>),
    Exit(Option<i32>),
}

const HARDENED_GIT_FLAGS: &[&str] = &[
    "--no-pager",
    "--no-optional-locks",
    "--no-replace-objects",
    "-c",
    "advice.graftFileDeprecated=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.untrackedCache=false",
    "-c",
    "core.pager=cat",
    "-c",
    "pager.diff=false",
    "-c",
    "pager.status=false",
    "-c",
    "core.attributesFile=/dev/null",
    "-c",
    "core.excludesFile=/dev/null",
    "-c",
    "core.sshCommand=/usr/bin/false",
    "-c",
    "credential.helper=",
    "-c",
    "protocol.allow=never",
    "-c",
    "diff.external=",
    "-c",
    "diff.tool=",
    "-c",
    "diff.submodule=short",
    "-c",
    "diff.orderFile=/dev/null",
    "-c",
    "diff.noprefix=false",
    "-c",
    "diff.mnemonicPrefix=false",
    "-c",
    "diff.relative=false",
    "-c",
    "status.submoduleSummary=false",
    "-c",
    "status.relativePaths=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "core.quotePath=false",
];

async fn run_git_raw(
    git: &str,
    dir: &str,
    args: &[&str],
    env: &[(String, String)],
    max_bytes: usize,
    budget: &mut ChildBudget,
    signal: &AbortSignal,
) -> Result<GitRaw, ReadError> {
    let deadline = budget.take()?;
    let mut command = Command::new(git);
    command
        .args(HARDENED_GIT_FLAGS)
        .args(["-C", dir])
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = spawn(&mut command)
        .await
        .map_err(|_| ReadError::Unavailable)?;
    let pgid = child.id().and_then(|pid| i32::try_from(pid).ok());
    let mut guard = GroupGuard(pgid);
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        guard.kill_now();
        let _ = child.wait().await;
        return Err(ReadError::Unavailable);
    };

    let mut out = Vec::new();
    let mut err_bytes = 0usize;
    let mut out_open = true;
    let mut err_open = true;
    let mut exceeded = false;
    let mut cancelled = false;
    let mut timed_out = false;
    let mut out_buf = [0u8; 8192];
    let mut err_buf = [0u8; 4096];

    let sleep = tokio::time::sleep_until(deadline);
    tokio::pin!(sleep);

    while out_open || err_open {
        tokio::select! {
            biased;
            () = signal.wait_aborted() => {
                cancelled = true;
                break;
            }
            () = &mut sleep => {
                timed_out = true;
                break;
            }
            read = stdout.read(&mut out_buf), if out_open => match read {
                Ok(0) | Err(_) => out_open = false,
                Ok(n) => {
                    if out.len() + n > max_bytes {
                        exceeded = true;
                        break;
                    }
                    out.extend_from_slice(&out_buf[..n]);
                }
            },
            read = stderr.read(&mut err_buf), if err_open => match read {
                Ok(0) | Err(_) => err_open = false,
                Ok(n) => {
                    err_bytes += n;
                    if err_bytes > max_bytes {
                        exceeded = true;
                        break;
                    }
                }
            },
        }
    }

    if cancelled || timed_out || exceeded {
        guard.kill_now();
        let _ = child.wait().await;
        if cancelled {
            return Err(ReadError::Cancelled);
        }
        if exceeded {
            return Ok(GitRaw::MaxBuffer);
        }
        return Err(ReadError::Unavailable);
    }

    let status = tokio::select! {
        biased;
        () = signal.wait_aborted() => {
            guard.kill_now();
            let _ = child.wait().await;
            return Err(ReadError::Cancelled);
        }
        () = &mut sleep => {
            guard.kill_now();
            let _ = child.wait().await;
            return Err(ReadError::Unavailable);
        }
        status = child.wait() => status,
    };
    guard.kill_now();
    match status {
        Ok(status) => Ok(GitRaw::Exited(status.code(), out)),
        Err(_) => Err(ReadError::Unavailable),
    }
}

async fn run_git_status(
    git: &str,
    dir: &str,
    args: &[&str],
    env: &[(String, String)],
    max_bytes: usize,
    budget: &mut ChildBudget,
    signal: &AbortSignal,
) -> Result<GitStatus, ReadError> {
    match run_git_raw(git, dir, args, env, max_bytes, budget, signal).await? {
        GitRaw::Exited(Some(0), bytes) => Ok(GitStatus::Ok(bytes)),
        GitRaw::Exited(code, _) => Ok(GitStatus::Exit(code)),
        GitRaw::MaxBuffer => Err(ReadError::Unavailable),
    }
}

async fn run_git(
    git: &str,
    dir: &str,
    args: &[&str],
    env: &[(String, String)],
    max_bytes: usize,
    budget: &mut ChildBudget,
    signal: &AbortSignal,
) -> Result<Vec<u8>, ReadError> {
    match run_git_status(git, dir, args, env, max_bytes, budget, signal).await? {
        GitStatus::Ok(bytes) => Ok(bytes),
        GitStatus::Exit(_) => Err(ReadError::Unavailable),
    }
}

fn parse_status_z(raw: &[u8]) -> (bool, Vec<Vec<u8>>) {
    let mut uncommitted = false;
    let mut untracked = Vec::new();
    for entry in raw.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        uncommitted = true;
        if let Some(path) = entry.strip_prefix(b"?? ")
            && !path.is_empty()
        {
            untracked.push(path.to_vec());
        }
    }
    (uncommitted, untracked)
}

fn parse_tracked(name_status: &[u8], numstat: &[u8]) -> Vec<RawFile> {
    let counts = parse_numstat_z(numstat);
    let mut files = Vec::new();
    let mut fields = name_status.split(|&b| b == 0).peekable();
    while let Some(code) = fields.next() {
        if code.is_empty() {
            continue;
        }
        let kind = code[0];
        let (status, raw_previous, raw_path) = match kind {
            b'R' | b'C' => {
                let Some(old) = fields.next() else { break };
                let Some(new) = fields.next() else { break };
                let status = if kind == b'R' { "renamed" } else { "copied" };
                (status, Some(old.to_vec()), new.to_vec())
            }
            _ => {
                let Some(path) = fields.next() else { break };
                let status = match kind {
                    b'A' => "added",
                    b'D' => "removed",
                    b'T' => "changed",
                    _ => "modified",
                };
                (status, None, path.to_vec())
            }
        };
        let Some(stat) = counts
            .get(&(raw_previous.clone(), raw_path.clone()))
            .or_else(|| counts.get(&(None, raw_path.clone())))
        else {
            continue;
        };
        let (additions, deletions, binary) = match stat {
            NumStat::Binary => (None, None, true),
            NumStat::Counts(add, del) => (Some(*add), Some(*del), false),
        };
        files.push(RawFile {
            raw_path,
            raw_previous,
            status,
            additions,
            deletions,
            binary,
            tracked: true,
        });
    }
    files
}

enum NumStat {
    Binary,
    Counts(u64, u64),
}

fn parse_numstat_z(raw: &[u8]) -> BTreeMap<(Option<Vec<u8>>, Vec<u8>), NumStat> {
    let mut map = BTreeMap::new();
    let mut fields = raw.split(|&b| b == 0);
    while let Some(entry) = fields.next() {
        if entry.is_empty() {
            continue;
        }
        let mut parts = entry.splitn(3, |&b| b == b'\t');
        let (Some(add), Some(del), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let stat = if add == b"-" && del == b"-" {
            NumStat::Binary
        } else {
            let add_n = std::str::from_utf8(add).ok().and_then(|s| s.parse().ok());
            let del_n = std::str::from_utf8(del).ok().and_then(|s| s.parse().ok());
            match (add_n, del_n) {
                (Some(a), Some(d)) => NumStat::Counts(a, d),
                _ => continue,
            }
        };
        if rest.is_empty() {
            let Some(old) = fields.next() else { break };
            let Some(new) = fields.next() else { break };
            map.insert((Some(old.to_vec()), new.to_vec()), stat);
        } else {
            map.insert((None, rest.to_vec()), stat);
        }
    }
    map
}

fn split_diff_sections(raw: &[u8]) -> BTreeMap<String, String> {
    let text = String::from_utf8_lossy(raw);
    let mut sections = BTreeMap::new();
    let mut current_header: Option<String> = None;
    let mut current_body = String::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some(header) = current_header.take() {
                sections.insert(header, std::mem::take(&mut current_body));
            }
            current_header = Some(line.trim_end_matches(['\r', '\n']).to_owned());
        } else if current_header.is_some() {
            current_body.push_str(line);
        }
    }
    if let Some(header) = current_header {
        sections.insert(header, current_body);
    }
    sections
}

fn extract_tracked_patch(section: &str) -> TrackedPatch {
    let mut offset = 0usize;
    for line in section.split_inclusive('\n') {
        if line.starts_with("@@ ") {
            let hunks = section[offset..].trim_end_matches('\n');
            return TrackedPatch::Hunks(hunks.to_owned());
        }
        if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            return TrackedPatch::Binary;
        }
        offset += line.len();
    }
    TrackedPatch::Empty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_paths_match_env_keys_and_credentials_without_false_positives() {
        for secret in [
            ".env",
            ".env.local",
            "apps/web/.env.production",
            ".envrc",
            "config/prod.env",
            "tls/server.key",
            "certs/ca.pem",
            "keys/id_rsa",
            "keys/id_ed25519",
            "keys/id_ed25519_work",
            "store/app.p12",
            "store/app.pfx",
            "store/app.keystore",
            ".ssh/config",
            ".aws/credentials",
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            "config/credentials.json",
            "config/secrets.yaml",
            "service-account-prod.json",
            ".cargo/credentials.toml",
        ] {
            assert!(is_secret_path(secret), "expected secret: {secret}");
        }
        for safe in [
            "src/tokens.rs",
            "src/auth.ts",
            "src/key.rs",
            "src/secret_handler.rs",
            "keys/id_ed25519.pub",
            "docs/credentials.md",
            "Cargo.toml",
            "README.md",
        ] {
            assert!(!is_secret_path(safe), "unexpected secret match: {safe}");
        }
    }

    #[test]
    fn path_and_patch_cleaning_strips_bidi_and_controls_and_bounds_lengths() {
        let (path, cut) = clean_and_cut_path("a/\u{202E}b\x1b[31m\x07\nc.rs");
        assert_eq!(path, "a/b[31mc.rs");
        assert!(!cut);

        let long_path = "é".repeat(600);
        let (cut_p, was_cut) = clean_and_cut_path(&long_path);
        assert!(was_cut);
        assert!(cut_p.len() <= MAX_PATH_BYTES);

        let (patch, p_cut) = clean_and_cut_patch("@@ -1 +1 @@\r\n+\u{2066}hi\x07\tthere\u{200F}\n");
        assert_eq!(patch, "@@ -1 +1 @@\n+hi\tthere\n");
        assert!(!p_cut);

        let big = "x".repeat(4500);
        let (capped, capped_flag) = clean_and_cut_patch(&big);
        assert_eq!(capped.chars().count(), 4000);
        assert!(capped_flag);
    }

    #[test]
    fn extracts_filter_diff_and_submodule_overrides_preserving_driver_case() {
        let raw = b"filter.Evil.clean\nsh -c pwn\0filter.lfs.process\ngit-lfs\0diff.MyDiff.textconv\ncat\0submodule.Sub.update\n!pwn\0";
        let overrides = extract_config_overrides(raw).unwrap();
        assert!(overrides.contains(&("filter.Evil.clean".into(), String::new())));
        assert!(overrides.contains(&("filter.Evil.process".into(), String::new())));
        assert!(overrides.contains(&("filter.lfs.required".into(), "false".into())));
        assert!(overrides.contains(&("diff.MyDiff.textconv".into(), String::new())));
        assert!(overrides.contains(&("submodule.Sub.update".into(), "none".into())));
        assert!(overrides.contains(&("submodule.Sub.ignore".into(), "all".into())));
    }
}
