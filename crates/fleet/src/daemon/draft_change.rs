//! On-demand, read-only diff of a Fleet thread's worktree before its push.
//!
//! Only identity reads (`rev-parse`, `merge-base`, registration) touch the
//! repository itself; listing and diffing run against a private minimal
//! `GIT_DIR` written by Fleet (with private `objects` and the repository's
//! objects mounted as an alternate), and patches and counts run in a private
//! `GIT_WORK_TREE` populated by a no-follow regular-file reader on a blocking
//! worker thread under the request deadline and concurrency permit.

use super::ahead_sandbox::CREDENTIAL_NAMES;
use super::dispatch::Dispatcher;
use super::machine_link::LinkError;
use super::proofs::{cut_bytes, is_bidi};
use super::socket::{CallError, CallResult};
use crate::harness::run::AbortSignal;
use crate::harness::trust_check::{LinkedWorktree, LinkedWorktreeError, linked_worktree};
use crate::peer::native::{kill, open_at_bytes};
use crate::storage::db::{DispatchState, Storage, ThreadKind, ThreadRecord, ThreadState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, DirBuilder, File};
use std::io::{ErrorKind, Read, Write};
use std::ops::ControlFlow;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout, timeout_at};

pub const METHOD: &str = "desktop-agent-change";

const PAGE_SIZE: usize = 20;
const MAX_PAGES: usize = 150;
const MAX_PATH_BYTES: usize = 1024;
const MAX_PATCH_CHARS: usize = 4000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_META_BYTES: usize = 1024 * 1024;
const MAX_TREE_SCAN_BYTES: usize = 64 * 1024 * 1024;
const MAX_TREE_ENTRY_BYTES: usize = 64 * 1024;
const MAX_SECRET_BLOBS: usize = 16_384;
const MAX_CHILDREN: usize = 32;
const CONCURRENCY: usize = 4;
const REAP_GRACE: Duration = Duration::from_millis(250);
const ID_FLAGS: &str = "--no-pager --no-optional-locks --no-replace-objects \
    -c advice.graftFileDeprecated=false -c core.hooksPath=/dev/null \
    -c core.fsmonitor=false -c core.pager=cat -c protocol.allow=never";
const PRIV_FLAGS: &str =
    "--no-pager --no-optional-locks --no-replace-objects -c core.attributesFile=/dev/null";
const DIFF_BASE: &str = "diff-index --no-ext-diff --no-textconv --no-color \
    --ignore-submodules=dirty --submodule=short -M";
const STATUS_FLAGS: &str = "--no-pager --no-replace-objects -c core.attributesFile=/dev/null";
const STATUS_BASE: &str = "status --porcelain=v1 -z --untracked-files=all --ignored=no \
    --ignore-submodules=dirty --no-renames";
const COMMON_ENV: &str = "LC_ALL=C GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GIT_ATTR_NOSYSTEM=1 GIT_TEMPLATE_DIR= GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 \
    GIT_ALLOW_PROTOCOL=fleet-none GIT_GRAFT_FILE=/dev/null GIT_TERMINAL_PROMPT=0 \
    GIT_ASKPASS=/usr/bin/false SSH_ASKPASS_REQUIRE=never GIT_PAGER=cat PAGER=cat";

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: String,
    thread: String,
    page: Option<usize>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reply {
    version: u8,
    state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uncommitted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    more: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    partial: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<Vec<FileEntry>>,
}

#[derive(Default)]
struct RawFile {
    raw_path: Vec<u8>,
    raw_previous: Option<Vec<u8>>,
    status: &'static str,
    gitlink: bool,
    src_oid: Vec<u8>,
    dst_oid: Vec<u8>,
    tracked: bool,
}

type Env = Vec<(OsString, OsString)>;
enum WorktreeRead {
    File(Vec<u8>, bool),
    TooLarge,
    NonRegular,
    Missing,
}
enum StagedSlot {
    Tracked(PathBuf),
    Untracked(Vec<u8>),
    TooLarge,
    None,
}
enum GitRaw {
    Exited(Option<i32>, Vec<u8>),
    Truncated(Vec<u8>),
}
#[derive(Debug)]
enum ReadError {
    Cancelled,
    Gone,
    Refused,
    Unavailable,
}

/// Shared reader for `desktop-agent-change` requests.
pub struct DraftChange {
    storage: Rc<Storage>,
    dispatcher: Rc<Dispatcher>,
    git: String,
    runtime_dir: PathBuf,
    slots: Arc<Semaphore>,
}

impl DraftChange {
    pub fn new(
        storage: Rc<Storage>,
        dispatcher: Rc<Dispatcher>,
        git: String,
        runtime_dir: PathBuf,
    ) -> Self {
        sweep_runtime_dir(&runtime_dir);
        Self {
            storage,
            dispatcher,
            git,
            runtime_dir,
            slots: Arc::new(Semaphore::new(CONCURRENCY)),
        }
    }

    pub async fn call(
        self: Rc<Self>,
        params: Option<Value>,
        signal: Rc<AbortSignal>,
    ) -> CallResult<Value> {
        let bad = || CallError::range("invalid agent change request");
        let req: Request = serde_json::from_value(params.unwrap_or_default()).map_err(|_| bad())?;
        let page = req.page.unwrap_or(1);
        let ok_id = !req.thread.is_empty() && clean_inline(&req.thread, 128);
        if req.epoch != self.storage.journal_epoch()? || !ok_id || !(1..=MAX_PAGES).contains(&page)
        {
            return Err(bad());
        }
        match self.storage.thread(&req.thread)? {
            Some(thread) => self.call_local(thread, page, signal).await,
            None => self.call_remote(&req.thread, page, signal).await,
        }
    }

    async fn call_local(
        &self,
        t: ThreadRecord,
        page: usize,
        sig: Rc<AbortSignal>,
    ) -> CallResult<Value> {
        let cancel = || CallError::other("agent change read cancelled");
        let held = t.kind != ThreadKind::Discussion
            && (t.state != ThreadState::Resolved || t.kept.is_some());
        let Some(repo) = t.repo.as_deref().filter(|_| held) else {
            return Ok(state("refused"));
        };
        let Some(base) = t.base.as_deref() else {
            return Ok(state("unavailable"));
        };
        if base.is_empty()
            || base.starts_with('-')
            || !clean_inline(base, 256)
            || base.chars().any(char::is_whitespace)
        {
            return Ok(state("refused"));
        }
        let missing = if t.state == ThreadState::Starting {
            "unavailable"
        } else {
            "gone"
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let permit = tokio::select! {
            biased;
            () = sig.wait_aborted() => return Err(cancel()),
            p = timeout_at(deadline, Arc::clone(&self.slots).acquire_owned()) => match p {
                Ok(Ok(p)) => Arc::new(p),
                _ => return Ok(state("unavailable")),
            }
        };
        let (repo_p, dir_p) = (PathBuf::from(repo), PathBuf::from(&t.dir));
        let wt = match run_blocking(deadline, &sig, &permit, move || {
            linked_worktree(&repo_p, &dir_p).map_err(|e| match e {
                LinkedWorktreeError::Gone => ReadError::Gone,
                LinkedWorktreeError::Refused => ReadError::Refused,
            })
        })
        .await
        {
            Ok(wt) => wt,
            Err(ReadError::Cancelled) => return Err(cancel()),
            Err(ReadError::Gone) => return Ok(state(missing)),
            Err(ReadError::Refused) => return Ok(state("refused")),
            Err(ReadError::Unavailable) => return Ok(state("unavailable")),
        };
        let dir = Path::new(&t.dir);
        match self
            .read_local(dir, &wt, base, page, deadline, &sig, &permit)
            .await
        {
            Ok(v) => Ok(v),
            Err(ReadError::Cancelled) => Err(cancel()),
            Err(ReadError::Gone) => Ok(state(missing)),
            Err(ReadError::Refused) => Ok(state("refused")),
            Err(ReadError::Unavailable) => {
                let d = dir.to_path_buf();
                let gone = run_blocking(deadline, &sig, &permit, move || {
                    Ok(fs::symlink_metadata(&d).is_err_and(|e| e.kind() == ErrorKind::NotFound))
                })
                .await
                .unwrap_or(false);
                Ok(state(if gone { missing } else { "unavailable" }))
            }
        }
    }

    async fn call_remote(
        &self,
        thread: &str,
        page: usize,
        sig: Rc<AbortSignal>,
    ) -> CallResult<Value> {
        let Some(d) = self
            .storage
            .dispatches_by_ref(thread)?
            .into_iter()
            .find(|d| {
                d.thread.as_deref() == Some(thread)
                    && d.state == DispatchState::Started
                    && d.kind != ThreadKind::Discussion
            })
        else {
            return Ok(state("refused"));
        };
        let req = json!({ "fleet": d.fleet, "dispatch": d.id, "method": METHOD, "params": { "epoch": d.fleet, "thread": thread, "page": page } });
        let ans = tokio::select! {
            biased;
            () = sig.wait_aborted() => return Err(CallError::other("agent change read cancelled")),
            r = self.dispatcher.ask(&d.ssh, super::machine::CALL, req, Duration::from_secs(10)) => r,
        };
        match ans {
            Ok(v) => Ok(sanitize_remote_reply(v).unwrap_or_else(|| state("unavailable"))),
            Err(LinkError::Answered { code, .. }) if code == "refused" || code == "forbidden" => {
                Ok(state("refused"))
            }
            Err(LinkError::Answered { code, message }) if code == "invalid" => {
                Err(CallError::range(message))
            }
            _ => Ok(state("unavailable")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn read_local(
        &self,
        dir: &Path,
        wt: &LinkedWorktree,
        base_ref: &str,
        page: usize,
        deadline: Instant,
        signal: &AbortSignal,
        permit: &Arc<OwnedSemaphorePermit>,
    ) -> Result<Value, ReadError> {
        let mut r = GitRunner {
            git: &self.git,
            deadline,
            spawned: 0,
            signal,
            permit,
        };
        let (head, base) = r.resolve_commits(dir, base_ref).await?;
        let rt = self.runtime_dir.clone();
        let scratch = Arc::new(
            run_blocking(deadline, signal, permit, move || ScratchDir::create(&rt)).await?,
        );
        let (global_ign, ign_partial) = r.resolve_global_ignore(&scratch.0).await?;
        let sha256 = head.len() == 64;
        let (priv_git, exclude, excl_partial) = run_blocking(deadline, signal, permit, {
            let (s, wt, h) = (Arc::clone(&scratch), wt.clone(), head.clone());
            move || setup_private_git(&s.0, &wt, &h, sha256, global_ign.as_deref())
        })
        .await?;
        let (list_env, repo_env) = (priv_env(&priv_git, dir), priv_env(&priv_git, &scratch.0));

        let mut partial = excl_partial || ign_partial;
        let mut ex = OsString::from("core.excludesFile=");
        ex.push(&exclude);
        let mut s_args = vec![OsString::from("-c"), ex];
        s_args.extend(STATUS_BASE.split_whitespace().map(OsString::from));
        let mut st_env = list_env.clone();
        st_env.push(("GIT_OPTIONAL_LOCKS".into(), "1".into()));
        let st_raw = match r
            .run(dir, STATUS_FLAGS, &s_args, &st_env, MAX_META_BYTES)
            .await?
        {
            GitRaw::Exited(Some(0), b) => b,
            GitRaw::Truncated(b) => {
                partial = true;
                trim_nul(&b).to_vec()
            }
            GitRaw::Exited(..) => return Err(ReadError::Unavailable),
        };
        let st_it = st_raw.split(|&b| b == 0).filter(|e| !e.is_empty());
        let uncommitted = st_it.clone().next().is_some();
        let untracked: Vec<Vec<u8>> = st_it
            .filter_map(|e| e.strip_prefix(b"?? ").filter(|p| !p.is_empty()))
            .map(<[u8]>::to_vec)
            .collect();

        let raw_args = diff_args(&["--raw", "-z", &base, "--"]);
        let raw_b = r.run_list(dir, &raw_args, &list_env, &mut partial).await?;
        let mut all = parse_tracked_raw(&raw_b);
        let seen: HashSet<Vec<u8>> = all.iter().map(|i| i.raw_path.clone()).collect();
        for p in untracked {
            if !seen.contains(&p) {
                all.push(RawFile {
                    raw_path: p,
                    status: "untracked",
                    ..RawFile::default()
                });
            }
        }
        all.sort_by(|a, b| a.raw_path.cmp(&b.raw_path));
        if all.len() > PAGE_SIZE * MAX_PAGES {
            partial = true;
            all.truncate(PAGE_SIZE * MAX_PAGES);
        }
        let (total, start) = (all.len(), (page - 1) * PAGE_SIZE);
        let end = (start + PAGE_SIZE).min(total);
        let slice = if start < total { &all[start..end] } else { &[] };

        let (sb, sb_ok) = r
            .collect_secret_blobs(&scratch.0, &repo_env, &base, &head, sha256)
            .await?;
        let ctx = PageCtx {
            dir,
            scratch: &scratch,
            priv_git: &priv_git,
            repo_env: &repo_env,
            base: &base,
            sb: &sb,
            deadline,
            signal,
            permit,
        };
        let files = ctx
            .build_entries(&mut r, slice, sb_ok, &mut partial)
            .await?;
        serde_json::to_value(Reply {
            version: 1,
            state: "ok".into(),
            at: Some(crate::time::iso_string(crate::time::now_ms())),
            base: Some(base),
            head: Some(head),
            uncommitted: Some(uncommitted),
            page: Some(page),
            total: Some(total),
            more: Some(end < total),
            partial: Some(partial),
            files: Some(files),
        })
        .map_err(|_| ReadError::Unavailable)
    }
}

struct PageCtx<'a> {
    dir: &'a Path,
    scratch: &'a Arc<ScratchDir>,
    priv_git: &'a Path,
    repo_env: &'a Env,
    base: &'a str,
    sb: &'a HashSet<Vec<u8>>,
    deadline: Instant,
    signal: &'a AbortSignal,
    permit: &'a Arc<OwnedSemaphorePermit>,
}

fn finish_untracked(e: &mut FileEntry, bytes: &[u8], any_cut: bool) {
    if bytes.iter().take(8192).any(|&b| b == 0) {
        e.binary = true;
        return;
    }
    let text = String::from_utf8_lossy(bytes);
    let (n, raw) = if bytes.is_empty() {
        (0u64, String::new())
    } else {
        let nl = text.ends_with('\n');
        let ls: Vec<&str> = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        let n = ls.len() - usize::from(nl);
        let hdr = if n == 1 {
            "@@ -0,0 +1 @@\n+".into()
        } else {
            format!("@@ -0,0 +1,{n} @@\n+")
        };
        let tail = if nl {
            ""
        } else {
            "\n\\ No newline at end of file"
        };
        (n as u64, format!("{hdr}{}{tail}", ls[..n].join("\n+")))
    };
    let (cleaned, cut) = clean_and_cut_patch(&raw);
    (e.additions, e.deletions, e.partial, e.patch) =
        (Some(n), Some(0), any_cut || cut, Some(cleaned));
}

impl PageCtx<'_> {
    async fn diff_tracked(
        &self,
        r: &mut GitRunner<'_>,
        wt: &Path,
        item: &RawFile,
        e: &mut FileEntry,
        path_cut: bool,
    ) -> Result<(), ReadError> {
        let owned;
        let (env, extra): (&Env, &[&str]) = if item.gitlink {
            (self.repo_env, &["--cached", "--numstat"])
        } else {
            owned = priv_env(self.priv_git, wt);
            (&owned, &["--numstat"])
        };
        let mut args = os(&["--literal-pathspecs"]);
        args.extend(diff_args(extra));
        args.extend(os(&[
            "-p",
            "-U3",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            self.base,
            "--",
        ]));
        if !item.gitlink
            && let Some(prev) = &item.raw_previous
        {
            args.push(OsStr::from_bytes(prev).into());
        }
        args.push(OsStr::from_bytes(&item.raw_path).into());

        let bytes = match r.run(wt, PRIV_FLAGS, &args, env, 512 * 1024).await? {
            GitRaw::Exited(Some(0), b) => b,
            GitRaw::Truncated(_) => {
                e.too_large = true;
                return Ok(());
            }
            GitRaw::Exited(..) => return Ok(()),
        };
        let (add, del, body, bin) = split_leading_numstat(&bytes);
        if bin {
            e.binary = true;
            return Ok(());
        }
        if add.unwrap_or(0).saturating_add(del.unwrap_or(0)) > 10_000 {
            (e.additions, e.deletions, e.too_large) = (add, del, true);
            return Ok(());
        }
        let old = item.raw_previous.as_deref().unwrap_or(&item.raw_path);
        match extract_matching_patch(body, old, &item.raw_path) {
            None => e.binary = true,
            Some(Some(raw)) => {
                let (cleaned, cut) = clean_and_cut_patch(&raw);
                (e.additions, e.deletions, e.partial, e.patch) =
                    (add, del, path_cut || cut, Some(cleaned));
            }
            Some(None) => {
                let zero = add == Some(0) && del == Some(0);
                let empty = zero && matches!(item.status, "added" | "removed");
                let pure = zero && matches!(item.status, "renamed" | "copied");
                let part = path_cut || (!empty && !pure);
                (e.additions, e.deletions, e.partial, e.patch) =
                    (add, del, part, empty.then(String::new));
            }
        }
        Ok(())
    }

    async fn build_entries(
        &self,
        r: &mut GitRunner<'_>,
        slice: &[RawFile],
        mut sb_ok: bool,
        top_partial: &mut bool,
    ) -> Result<Vec<FileEntry>, ReadError> {
        let has_sb = !self.sb.is_empty();
        let mut staged = HashMap::new();
        if sb_ok && has_sb && slice.iter().any(|f| f.tracked) {
            let mut args = os(&["--literal-pathspecs", "ls-files", "--stage", "-z", "--"]);
            args.extend(
                slice
                    .iter()
                    .filter(|f| f.tracked)
                    .map(|f| OsStr::from_bytes(&f.raw_path).into()),
            );
            let mut cut = false;
            match r
                .run_list(&self.scratch.0, &args, self.repo_env, &mut cut)
                .await
            {
                Ok(b) if !cut => {
                    for e in b.split(|&c| c == 0) {
                        if let Some(t) = e.iter().position(|&c| c == b'\t')
                            && let Some(oid) = e[..t].split(|&c| c == b' ').nth(1)
                        {
                            staged
                                .entry(e[t + 1..].to_vec())
                                .or_insert_with(|| oid.to_vec());
                        }
                    }
                }
                Err(ReadError::Cancelled) => return Err(ReadError::Cancelled),
                _ => sb_ok = false,
            }
        }

        let prep = |b: &[u8]| {
            let raw = String::from_utf8_lossy(b);
            let (clean, cut) = clean_and_cut_path(&raw);
            let sec = is_secret_path(&raw) || is_secret_path(&clean);
            (clean, cut, sec)
        };
        let (mut entries, mut cuts, mut specs) = (
            Vec::with_capacity(slice.len()),
            Vec::with_capacity(slice.len()),
            Vec::with_capacity(slice.len()),
        );
        for item in slice {
            let (path, p_cut, p_sec) = prep(&item.raw_path);
            let (prev, prev_cut, prev_sec) =
                item.raw_previous
                    .as_deref()
                    .map_or((None, false, false), |b| {
                        let (c, k, s) = prep(b);
                        (Some(c), k, s)
                    });
            let mut e = FileEntry {
                path,
                previous_path: prev,
                status: cut_bytes(item.status, 64).0.to_owned(),
                partial: true,
                ..FileEntry::default()
            };
            let blob_sec = has_sb
                && (self.sb.contains(&item.src_oid)
                    || self.sb.contains(&item.dst_oid)
                    || staged
                        .get(&item.raw_path)
                        .is_some_and(|o| self.sb.contains(o)));
            let mode = if p_sec || prev_sec || blob_sec {
                e.secret = true;
                0u8
            } else if !sb_ok {
                *top_partial = true;
                0
            } else if item.tracked && item.gitlink {
                1
            } else if item.tracked && item.status == "removed" {
                2
            } else {
                3
            };
            entries.push(e);
            cuts.push(p_cut || prev_cut);
            specs.push((item.raw_path.clone(), item.tracked, mode));
        }

        let (slots, to_hash) = run_blocking(self.deadline, self.signal, self.permit, {
            let (dir, scratch) = (self.dir.to_path_buf(), Arc::clone(self.scratch));
            move || stage_page_work(&dir, &scratch.0, &specs, has_sb)
        })
        .await?;

        let mut blob_secrets = HashSet::new();
        if sb_ok && !to_hash.is_empty() {
            let mut args = os(&["hash-object", "--no-filters", "--"]);
            args.extend(to_hash.iter().map(|(_, p)| p.as_os_str().to_owned()));
            match r
                .run(
                    &self.scratch.0,
                    PRIV_FLAGS,
                    &args,
                    self.repo_env,
                    MAX_META_BYTES,
                )
                .await?
            {
                GitRaw::Exited(Some(0), out) => {
                    for ((idx, _), line) in to_hash.iter().zip(out.split(|&b| b == b'\n')) {
                        if self.sb.contains(line.trim_ascii_end()) {
                            blob_secrets.insert(*idx);
                        }
                    }
                }
                _ => {
                    sb_ok = false;
                    *top_partial = true;
                }
            }
        }

        for (idx, (((item, e), any_cut), slot)) in slice
            .iter()
            .zip(entries.iter_mut())
            .zip(cuts)
            .zip(slots)
            .enumerate()
        {
            if blob_secrets.contains(&idx) {
                e.secret = true;
            } else if !sb_ok {
                *top_partial = true;
            } else {
                match slot {
                    StagedSlot::Tracked(wt) => self.diff_tracked(r, &wt, item, e, any_cut).await?,
                    StagedSlot::Untracked(bytes) => finish_untracked(e, &bytes, any_cut),
                    StagedSlot::TooLarge => e.too_large = true,
                    StagedSlot::None => {}
                }
            }
        }
        Ok(entries)
    }
}

fn stage_page_work(
    dir: &Path,
    scratch: &Path,
    specs: &[(Vec<u8>, bool, u8)],
    has_sb: bool,
) -> Result<(Vec<StagedSlot>, Vec<(usize, PathBuf)>), ReadError> {
    let work_root = scratch.join("work");
    mkdir700(&work_root)?;
    let root_fd = open_dir_nofollow(dir, ReadError::Refused)?;
    let (mut slots, mut to_hash) = (Vec::with_capacity(specs.len()), Vec::new());
    for (idx, (raw_path, tracked, mode)) in specs.iter().enumerate() {
        let slot = match mode {
            0 => StagedSlot::None,
            1 => StagedSlot::Tracked(scratch.to_path_buf()),
            2 => {
                let wt = work_root.join(idx.to_string());
                mkdir700(&wt)?;
                StagedSlot::Tracked(wt)
            }
            _ => {
                let wt = work_root.join(idx.to_string());
                mkdir700(&wt)?;
                match read_regular_file(&root_fd, raw_path) {
                    WorktreeRead::File(bytes, exec) => {
                        let copied = (*tracked || has_sb)
                            .then(|| copy_to_wt(&wt, raw_path, &bytes, *tracked && exec).ok())
                            .flatten();
                        if has_sb && let Some(p) = &copied {
                            to_hash.push((idx, p.clone()));
                        }
                        if *tracked {
                            copied.map_or(StagedSlot::None, |_| StagedSlot::Tracked(wt))
                        } else if has_sb && copied.is_none() {
                            StagedSlot::None
                        } else {
                            StagedSlot::Untracked(bytes)
                        }
                    }
                    WorktreeRead::TooLarge => StagedSlot::TooLarge,
                    WorktreeRead::Missing if *tracked => StagedSlot::Tracked(wt),
                    _ => StagedSlot::None,
                }
            }
        };
        slots.push(slot);
    }
    Ok((slots, to_hash))
}

async fn run_blocking<T: Send + 'static>(
    deadline: Instant,
    sig: &AbortSignal,
    permit: &Arc<OwnedSemaphorePermit>,
    f: impl FnOnce() -> Result<T, ReadError> + Send + 'static,
) -> Result<T, ReadError> {
    if Instant::now() >= deadline {
        return Err(ReadError::Unavailable);
    }
    let hold = Arc::clone(permit);
    let task = tokio::task::spawn_blocking(move || {
        let _permit = hold;
        f()
    });
    tokio::select! {
        biased;
        () = sig.wait_aborted() => Err(ReadError::Cancelled),
        r = timeout_at(deadline, task) => r.ok().and_then(Result::ok).unwrap_or(Err(ReadError::Unavailable)),
    }
}

fn sweep_runtime_dir(runtime_dir: &Path) {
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

/// Private 0700 per-request folder under the daemon runtime directory, removed on drop.
struct ScratchDir(PathBuf);
impl ScratchDir {
    fn create(runtime_dir: &Path) -> Result<Self, ReadError> {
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
            _ => return Err(ReadError::Unavailable),
        }
        let _ = open_dir_nofollow(runtime_dir, ReadError::Unavailable)?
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
}
impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mkdir700(path: &Path) -> Result<(), ReadError> {
    DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|_| ReadError::Unavailable)
}
fn write_private(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    mtime: Option<SystemTime>,
) -> Result<(), ReadError> {
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(|_| ReadError::Unavailable)?;
    f.write_all(bytes).map_err(|_| ReadError::Unavailable)?;
    if let Some(t) = mtime {
        let _ = f.set_modified(t);
    }
    Ok(())
}
fn read_at_opt(
    dir: &File,
    name: &[u8],
    max: u64,
) -> Result<Option<(Vec<u8>, Option<SystemTime>)>, ReadError> {
    match open_at_bytes(dir, name, libc::O_RDONLY | libc::O_NONBLOCK)
        .and_then(|f| read_fd_bounded(f, max))
    {
        Ok((b, _, mtime)) => Ok(Some((b, mtime))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(ReadError::Unavailable),
    }
}

fn copy_shared_index(
    real_fd: &File,
    gd: &Path,
    idx: &[u8],
    sha256: bool,
    rem: u64,
) -> Result<(), ReadError> {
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

fn setup_private_git(
    scratch: &Path,
    wt: &LinkedWorktree,
    head: &str,
    sha256: bool,
    global_ignore: Option<&Path>,
) -> Result<(PathBuf, PathBuf, bool), ReadError> {
    let (gd, obj_info) = (scratch.join("git"), scratch.join("git/objects/info"));
    for sub in [
        gd.as_path(),
        &gd.join("refs"),
        &gd.join("objects"),
        &obj_info,
    ] {
        mkdir700(sub)?;
    }
    let real_objs = wt.common.join("objects");
    let alt_b = real_objs.as_os_str().as_bytes();
    if alt_b.contains(&b'\n') {
        return Err(ReadError::Unavailable);
    }
    write_private(
        &obj_info.join("alternates"),
        &[alt_b, b"\n"].concat(),
        0o600,
        None,
    )?;
    write_private(
        &gd.join("HEAD"),
        format!("{head}\n").as_bytes(),
        0o600,
        None,
    )?;
    let ext = if sha256 {
        "[extensions]\n\tobjectFormat = sha256\n"
    } else {
        ""
    };
    let cfg = format!(
        "[core]\n\trepositoryformatversion = {}\n\tbare = false\n\tquotePath = false\n\tsparseCheckout = true\n\tfsmonitor = false\n\tuntrackedCache = false\n\thooksPath = /dev/null\n\tpager = cat\n{ext}[advice]\n\tsparseIndexExpanded = false\n\tgraftFileDeprecated = false\n[protocol]\n\tallow = never\n",
        usize::from(sha256)
    );
    write_private(&gd.join("config"), cfg.as_bytes(), 0o600, None)?;
    let real_fd = open_dir_nofollow(&wt.gitdir, ReadError::Unavailable)?;
    let rem = 64 * 1024 * 1024u64;
    if let Some((idx, mtime)) = read_at_opt(&real_fd, b"index", rem)? {
        write_private(&gd.join("index"), &idx, 0o600, mtime)?;
        copy_shared_index(
            &real_fd,
            &gd,
            &idx,
            sha256,
            rem.saturating_sub(idx.len() as u64),
        )?;
    }
    let mut excl = Vec::new();
    let mut excl_partial = false;
    if let Some(p) = global_ignore.filter(|&p| p != Path::new("/dev/null")) {
        match File::options()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC)
            .open(p)
            .and_then(|f| read_fd_bounded(f, 256 * 1024))
        {
            Ok((b, _, _)) => {
                excl.extend_from_slice(&b);
                if !excl.is_empty() && !excl.ends_with(b"\n") {
                    excl.push(b'\n');
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(_) => excl_partial = true,
        }
    }
    let common_fd = open_dir_nofollow(&wt.common, ReadError::Unavailable)?;
    match open_at_bytes(&common_fd, b"info", libc::O_RDONLY | libc::O_DIRECTORY) {
        Ok(fd) => match read_at_opt(&fd, b"exclude", 256 * 1024) {
            Ok(Some((b, _))) => excl.extend_from_slice(&b),
            Ok(None) => {}
            Err(_) => excl_partial = true,
        },
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => excl_partial = true,
    }
    let excl_path = scratch.join("exclude");
    write_private(&excl_path, &excl, 0o600, None)?;
    Ok((gd, excl_path, excl_partial))
}

fn copy_to_wt(wt: &Path, rel: &[u8], bytes: &[u8], exec: bool) -> Result<PathBuf, ReadError> {
    let segs = safe_rel_segments(rel).ok_or(ReadError::Unavailable)?;
    let mut target = wt.to_path_buf();
    for &seg in &segs[..segs.len() - 1] {
        target.push(OsStr::from_bytes(seg));
        if !target.exists() {
            mkdir700(&target)?;
        }
    }
    target.push(OsStr::from_bytes(segs[segs.len() - 1]));
    write_private(&target, bytes, if exec { 0o700 } else { 0o600 }, None)?;
    Ok(target)
}

fn safe_rel_segments(rel: &[u8]) -> Option<Vec<&[u8]>> {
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

fn open_dir_nofollow(path: &Path, other_err: ReadError) -> Result<File, ReadError> {
    let mut o = File::options();
    o.read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    o.open(path).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            ReadError::Gone
        } else {
            other_err
        }
    })
}

fn read_fd_bounded(file: File, max: u64) -> std::io::Result<(Vec<u8>, bool, Option<SystemTime>)> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("not regular"));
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

/// Walks every path segment from `root` with `O_NOFOLLOW`, rejecting symlinks,
/// `..`, `.git`, non-regular files and cross-device jumps.
fn read_regular_file(root: &File, rel: &[u8]) -> WorktreeRead {
    let (Ok(dev), Some(segs)) = (root.metadata().map(|m| m.dev()), safe_rel_segments(rel)) else {
        return WorktreeRead::NonRegular;
    };
    let mut cur: Option<File> = None;
    for (idx, &seg) in segs.iter().enumerate() {
        let leaf = idx + 1 == segs.len();
        let flags = if leaf {
            libc::O_RDONLY | libc::O_NONBLOCK
        } else {
            libc::O_RDONLY | libc::O_DIRECTORY
        };
        let next = match open_at_bytes(cur.as_ref().unwrap_or(root), seg, flags) {
            Ok(f) => f,
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return WorktreeRead::Missing,
            Err(_) => return WorktreeRead::NonRegular,
        };
        if !next
            .metadata()
            .is_ok_and(|m| m.dev() == dev && if leaf { m.is_file() } else { m.is_dir() })
        {
            return WorktreeRead::NonRegular;
        }
        if leaf {
            return match read_fd_bounded(next, MAX_FILE_BYTES) {
                Ok((b, exec, _)) => WorktreeRead::File(b, exec),
                Err(e) if e.kind() == ErrorKind::FileTooLarge => WorktreeRead::TooLarge,
                Err(_) => WorktreeRead::NonRegular,
            };
        }
        cur = Some(next);
    }
    WorktreeRead::NonRegular
}

fn state(name: &str) -> Value {
    json!({ "version": 1, "state": name })
}
fn is_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}
fn clean_inline(s: &str, max: usize) -> bool {
    s.len() <= max && !s.chars().any(|c| c.is_control() || is_bidi(c))
}

/// Validates and rebuilds a remote machine's reply through typed structs.
fn sanitize_remote_reply(v: Value) -> Option<Value> {
    let r: Reply = serde_json::from_value(v).ok()?;
    if r.version != 1 {
        return None;
    }
    match r.state.as_str() {
        "refused" | "gone" | "unavailable" => {
            let extra = r.at.is_some()
                || r.base.is_some()
                || r.head.is_some()
                || r.uncommitted.is_some()
                || r.page.is_some()
                || r.total.is_some()
                || r.more.is_some()
                || r.partial.is_some()
                || r.files.is_some();
            return (!extra).then(|| state(&r.state));
        }
        "ok" => {}
        _ => return None,
    }
    let files = r.files.as_ref()?;
    let patch_ok = |s: &str| s.chars().count() <= MAX_PATCH_CHARS && s.chars().all(ok_patch_char);
    let ok = r.at.as_deref().is_some_and(|s| clean_inline(s, 64))
        && r.base.as_deref().is_some_and(is_oid)
        && r.head.as_deref().is_some_and(is_oid)
        && r.uncommitted.is_some()
        && r.more.is_some()
        && r.partial.is_some()
        && r.page.is_some_and(|p| (1..=MAX_PAGES).contains(&p))
        && r.total.is_some_and(|t| t <= PAGE_SIZE * MAX_PAGES)
        && files.len() <= PAGE_SIZE
        && files.iter().all(|f| {
            let must_redact =
                is_secret_path(&f.path) || f.previous_path.as_deref().is_some_and(is_secret_path);
            clean_inline(&f.path, MAX_PATH_BYTES)
                && f.previous_path
                    .as_deref()
                    .is_none_or(|p| clean_inline(p, MAX_PATH_BYTES))
                && clean_inline(&f.status, 64)
                && f.patch.as_deref().is_none_or(patch_ok)
                && (!f.secret || f.patch.is_none())
                && (!must_redact || (f.secret && f.patch.is_none()))
        });
    ok.then(|| serde_json::to_value(r).ok()).flatten()
}

fn ok_patch_char(c: char) -> bool {
    c != '\r' && !is_bidi(c) && (!c.is_control() || matches!(c, '\n' | '\t'))
}

fn clean_and_cut_path(raw: &str) -> (String, bool) {
    let clean: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !is_bidi(c))
        .collect();
    let (cut, trunc) = cut_bytes(&clean, MAX_PATH_BYTES);
    (cut.to_owned(), trunc)
}

fn clean_and_cut_patch(raw: &str) -> (String, bool) {
    let mut it = raw.chars().filter(|&c| ok_patch_char(c));
    let out: String = it.by_ref().take(MAX_PATCH_CHARS).collect();
    (out, it.next().is_some())
}

/// Whether `path` looks like a secret file (`.env*`, private keys, credentials).
pub(crate) fn is_secret_path(path: &str) -> bool {
    const SEGMENTS: &str = ".ssh .aws .azure .gnupg .netrc _netrc .git-credentials .gitconfig .npmrc .pypirc .docker .kube .claude.json .htpasswd .pgpass .my.cnf .dockercfg";
    const EXTS: &str = ".pem .key .p12 .pfx .p8 .pkcs8 .pkcs12 .jks .keystore .kdbx .ppk .ovpn .age .gpg .tfvars .tfvars.json";
    const SSH: &str = "id_rsa id_dsa id_ecdsa id_ed25519 id_ecdsa_sk id_ed25519_sk";
    const BASES: &str = "credentials .credentials.json settings.local.json credentials.json credentials.toml credentials.yml credentials.yaml secrets.json secrets.toml secrets.yml secrets.yaml secret.json secret.toml secret.yml secret.yaml tokens.json auth.json .token terraform.tfstate";

    let lower = path.replace('\\', "/").to_ascii_lowercase();
    let segs: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    let Some(&base) = segs.last() else {
        return false;
    };
    let wrapped = format!("/{lower}/");
    segs.iter().any(|&s| {
        s.starts_with(".env")
            || s == ".dev.vars"
            || s.starts_with(".dev.vars.")
            || s.ends_with(".env")
            || SEGMENTS.split(' ').any(|k| k == s)
    }) || segs[..segs.len() - 1]
        .iter()
        .any(|&s| matches!(s, "secrets" | ".secrets"))
        || segs
            .windows(2)
            .any(|w| w[0] == ".cargo" && w[1].starts_with("credentials"))
        || CREDENTIAL_NAMES.iter().any(|&cred| {
            let c = cred.to_ascii_lowercase();
            c.contains('/')
                && !matches!(c.as_str(), ".cargo/config" | ".cargo/config.toml")
                && wrapped.contains(&format!("/{c}/"))
        })
        || EXTS.split(' ').any(|e| base.ends_with(e))
        || BASES.split(' ').any(|b| b == base)
        || base.starts_with("terraform.tfstate.")
        || (base.starts_with("service-account") && base.ends_with(".json"))
        || (!base.ends_with(".pub")
            && SSH.split(' ').any(|p| {
                base == p
                    || base
                        .strip_prefix(p)
                        .is_some_and(|r| r.starts_with(['_', '-', '.']))
            }))
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}
fn diff_args(extra: &[&str]) -> Vec<OsString> {
    DIFF_BASE
        .split_whitespace()
        .chain(extra.iter().copied())
        .map(OsString::from)
        .collect()
}

fn priv_env(gd: &Path, wt: &Path) -> Env {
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

fn git_env(pairs: &str, extra: &[(&str, &OsStr)]) -> Env {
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

struct GroupGuard(Option<i32>);
impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(pgid) = self.0.take() {
            let _ = kill(-pgid, libc::SIGKILL);
        }
    }
}

struct GitRunner<'a> {
    git: &'a str,
    deadline: Instant,
    spawned: usize,
    signal: &'a AbortSignal,
    permit: &'a Arc<OwnedSemaphorePermit>,
}

impl GitRunner<'_> {
    fn take_slot(&mut self) -> Result<Instant, ReadError> {
        if self.spawned >= MAX_CHILDREN || Instant::now() >= self.deadline {
            return Err(ReadError::Unavailable);
        }
        self.spawned += 1;
        Ok(self.deadline)
    }

    async fn resolve_commits(
        &mut self,
        dir: &Path,
        base: &str,
    ) -> Result<(String, String), ReadError> {
        let ceil = dir.parent().unwrap_or(Path::new("/")).as_os_str();
        let env = git_env(
            COMMON_ENV,
            &[
                ("GIT_CEILING_DIRECTORIES", ceil),
                ("GIT_WORK_TREE", dir.as_os_str()),
            ],
        );
        let mut pair = None;
        for pfx in if base.starts_with("refs/") {
            &[""][..]
        } else {
            &["refs/remotes/", "refs/heads/"][..]
        } {
            let spec = format!("{pfx}{base}^{{commit}}");
            let args = os(&["rev-parse", "HEAD^{commit}", &spec]);
            let GitRaw::Exited(Some(0), out) = self.run(dir, ID_FLAGS, &args, &env, 4096).await?
            else {
                continue;
            };
            let t = String::from_utf8_lossy(&out);
            let v: Vec<&str> = t.lines().map(str::trim).filter(|s| !s.is_empty()).collect();
            if let [h, b] = v.as_slice()
                && is_oid(h)
                && is_oid(b)
            {
                pair = Some(((*h).to_owned(), (*b).to_owned()));
                break;
            }
        }
        let (head, tip) = pair.ok_or(ReadError::Unavailable)?;
        let mb = os(&["merge-base", "--", &tip, &head]);
        let base_oid = match self.run(dir, ID_FLAGS, &mb, &env, 4096).await? {
            GitRaw::Exited(Some(0), b) => {
                let s = String::from_utf8_lossy(&b).trim().to_owned();
                is_oid(&s).then_some(s).ok_or(ReadError::Unavailable)?
            }
            GitRaw::Exited(Some(1), _) => tip,
            _ => return Err(ReadError::Unavailable),
        };
        Ok((head, base_oid))
    }

    /// The owner's ignore file, and whether their configuration could not say.
    async fn resolve_global_ignore(
        &mut self,
        scratch: &Path,
    ) -> Result<(Option<PathBuf>, bool), ReadError> {
        let mut env = git_env(
            "LC_ALL=C GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 GIT_PAGER=cat PAGER=cat",
            &[("GIT_CEILING_DIRECTORIES", scratch.as_os_str())],
        );
        env.extend(
            ["HOME", "XDG_CONFIG_HOME"]
                .into_iter()
                .filter_map(|k| std::env::var_os(k).map(|v| (k.into(), v))),
        );
        let args = os(&["config", "--global", "--path", "--get", "core.excludesFile"]);
        let unset = match self
            .run(
                scratch,
                "--no-pager --no-optional-locks",
                &args,
                &env,
                MAX_PATH_BYTES * 4,
            )
            .await?
        {
            GitRaw::Exited(Some(0), b) => {
                let raw = b.strip_suffix(b"\n").unwrap_or(&b);
                let path = (!raw.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(raw)));
                return Ok((path, false));
            }
            GitRaw::Exited(code, _) => code == Some(1),
            GitRaw::Truncated(_) => false,
        };
        let env_p = |k, sub| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(|d| PathBuf::from(d).join(sub))
        };
        let path =
            env_p("XDG_CONFIG_HOME", "git/ignore").or_else(|| env_p("HOME", ".config/git/ignore"));
        let partial = !unset && path.is_some();
        Ok((path, partial))
    }

    async fn collect_secret_blobs(
        &mut self,
        scratch: &Path,
        env: &Env,
        base: &str,
        head: &str,
        sha256: bool,
    ) -> Result<(HashSet<Vec<u8>>, bool), ReadError> {
        let empty: &[u8] = if sha256 {
            b"473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"
        } else {
            b"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        };
        let (mut blobs, mut complete) = (HashSet::new(), true);
        for tree in [Some(base), (head != base).then_some(head)]
            .into_iter()
            .flatten()
        {
            let (mut rec, mut scanned, mut ok) = (Vec::new(), 0usize, true);
            let args = os(&["ls-tree", "-r", "-z", tree]);
            match self
                .run_stream(scratch, PRIV_FLAGS, &args, env, MAX_META_BYTES, |chunk| {
                    scanned += chunk.len();
                    if scanned > MAX_TREE_SCAN_BYTES {
                        ok = false;
                        return ControlFlow::Break(());
                    }
                    let mut rest = chunk;
                    while let Some(nul) = rest.iter().position(|&b| b == 0) {
                        if rec.len() + nul > MAX_TREE_ENTRY_BYTES {
                            ok = false;
                            return ControlFlow::Break(());
                        }
                        rec.extend_from_slice(&rest[..nul]);
                        if !record_secret_blob(&rec, empty, &mut blobs) {
                            ok = false;
                            return ControlFlow::Break(());
                        }
                        rec.clear();
                        rest = &rest[nul + 1..];
                    }
                    if rec.len() + rest.len() > MAX_TREE_ENTRY_BYTES {
                        ok = false;
                        return ControlFlow::Break(());
                    }
                    rec.extend_from_slice(rest);
                    ControlFlow::Continue(())
                })
                .await
            {
                Ok(Some(0))
                    if ok && (rec.is_empty() || record_secret_blob(&rec, empty, &mut blobs)) => {}
                Err(ReadError::Cancelled) => return Err(ReadError::Cancelled),
                _ => {
                    complete = false;
                    break;
                }
            }
        }
        Ok((blobs, complete))
    }

    async fn run_list(
        &mut self,
        cwd: &Path,
        args: &[OsString],
        env: &Env,
        partial: &mut bool,
    ) -> Result<Vec<u8>, ReadError> {
        match self.run(cwd, PRIV_FLAGS, args, env, MAX_META_BYTES).await? {
            GitRaw::Exited(Some(0), b) => Ok(b),
            GitRaw::Truncated(b) => {
                *partial = true;
                Ok(trim_nul(&b).to_vec())
            }
            GitRaw::Exited(..) => Err(ReadError::Unavailable),
        }
    }

    async fn run(
        &mut self,
        cwd: &Path,
        flags: &str,
        args: &[OsString],
        env: &Env,
        max_bytes: usize,
    ) -> Result<GitRaw, ReadError> {
        let mut out = Vec::new();
        let code = self
            .run_stream(cwd, flags, args, env, max_bytes, |chunk| {
                if out.len() + chunk.len() > max_bytes {
                    out.extend_from_slice(&chunk[..max_bytes - out.len()]);
                    ControlFlow::Break(())
                } else {
                    out.extend_from_slice(chunk);
                    ControlFlow::Continue(())
                }
            })
            .await?;
        Ok(match code {
            Some(c) => GitRaw::Exited(Some(c), out),
            None => GitRaw::Truncated(out),
        })
    }

    async fn run_stream(
        &mut self,
        cwd: &Path,
        flags: &str,
        args: &[OsString],
        env: &Env,
        max_err: usize,
        on_out: impl FnMut(&[u8]) -> ControlFlow<()>,
    ) -> Result<Option<i32>, ReadError> {
        let deadline = self.take_slot()?;
        let mut cmd = Command::new(self.git);
        cmd.args(flags.split_whitespace())
            .arg("-C")
            .arg(cwd)
            .args(args)
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        let mut child = crate::exec::spawn(&mut cmd)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        let guard = GroupGuard(child.id().and_then(|p| i32::try_from(p).ok()));
        let res = tokio::select! {
            biased;
            () = self.signal.wait_aborted() => Err(ReadError::Cancelled),
            r = timeout_at(deadline, drain_child(&mut child, max_err, on_out)) => r.unwrap_or(Err(ReadError::Unavailable)),
        };
        drop(guard);
        if !matches!(res, Ok(Some(_))) {
            let wait = async move {
                let _ = child.wait().await;
            };
            reap(wait, self.permit).await;
        }
        res
    }
}

/// Waits a moment for a killed child. One that the kernel still holds keeps
/// its permit, so stuck reads stay bounded, but no longer keeps the request.
async fn reap(wait: impl Future<Output = ()> + Send + 'static, permit: &Arc<OwnedSemaphorePermit>) {
    let mut wait = Box::pin(wait);
    if timeout(REAP_GRACE, &mut wait).await.is_err() {
        let hold = Arc::clone(permit);
        tokio::spawn(async move {
            wait.await;
            drop(hold);
        });
    }
}

async fn drain_child(
    child: &mut Child,
    max_err: usize,
    mut on_out: impl FnMut(&[u8]) -> ControlFlow<()>,
) -> Result<Option<i32>, ReadError> {
    let (Some(mut out_r), Some(mut err_r)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(ReadError::Unavailable);
    };
    let (mut err_n, mut o_open, mut e_open) = (0usize, true, true);
    let (mut ob, mut eb) = ([0u8; 16384], [0u8; 4096]);
    while o_open || e_open {
        tokio::select! {
            r = out_r.read(&mut ob), if o_open => match r {
                Ok(0) | Err(_) => o_open = false,
                Ok(n) if on_out(&ob[..n]).is_break() => return Ok(None),
                Ok(_) => {}
            },
            r = err_r.read(&mut eb), if e_open => match r {
                Ok(0) | Err(_) => e_open = false,
                Ok(n) => { err_n += n; if err_n > max_err { return Ok(None); } }
            },
        }
    }
    child
        .wait()
        .await
        .map(|s| Some(s.code().unwrap_or(1)))
        .map_err(|_| ReadError::Unavailable)
}

fn record_secret_blob(entry: &[u8], empty: &[u8], blobs: &mut HashSet<Vec<u8>>) -> bool {
    let Some(tab) = entry.iter().position(|&b| b == b'\t') else {
        return true;
    };
    let cols: Vec<&[u8]> = entry[..tab].split(|&b| b == b' ').collect();
    if let [_, b"blob", oid] = cols.as_slice()
        && *oid != empty
    {
        let raw = String::from_utf8_lossy(&entry[tab + 1..]);
        if is_secret_path(&raw) || is_secret_path(&clean_and_cut_path(&raw).0) {
            if !blobs.contains(*oid) && blobs.len() >= MAX_SECRET_BLOBS {
                return false;
            }
            blobs.insert(oid.to_vec());
        }
    }
    true
}

fn trim_nul(b: &[u8]) -> &[u8] {
    b.iter().rposition(|&x| x == 0).map_or(&[], |i| &b[..i])
}

fn parse_tracked_raw(raw: &[u8]) -> Vec<RawFile> {
    let mut files = Vec::new();
    let mut fields = raw.split(|&b| b == 0);
    while let Some(hdr) = fields.next() {
        let Some(rest) = hdr.strip_prefix(b":") else {
            continue;
        };
        let cols: Vec<&[u8]> = rest.split(|&b| b == b' ').collect();
        let [sm, dm, soid, doid, code] = cols.as_slice() else {
            continue;
        };
        let Some(&kind) = code.first() else { continue };
        let (status, prev, path) = if matches!(kind, b'R' | b'C') {
            let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
                break;
            };
            (
                if kind == b'R' { "renamed" } else { "copied" },
                Some(old.to_vec()),
                new.to_vec(),
            )
        } else {
            let Some(path) = fields.next() else { break };
            let st = match kind {
                b'A' => "added",
                b'D' => "removed",
                b'T' => "changed",
                _ => "modified",
            };
            (st, None, path.to_vec())
        };
        files.push(RawFile {
            raw_path: path,
            raw_previous: prev,
            status,
            gitlink: *sm == b"160000" || *dm == b"160000",
            src_oid: soid.to_vec(),
            dst_oid: doid.to_vec(),
            tracked: true,
        });
    }
    files
}

fn parse_numstat_line(line: &[u8]) -> Option<(Option<(u64, u64)>, &[u8])> {
    let mut p = line.splitn(3, |&b| b == b'\t');
    let (a, d, rest) = (p.next()?, p.next()?, p.next()?);
    let stat = if a == b"-" && d == b"-" {
        None
    } else {
        Some((
            std::str::from_utf8(a).ok()?.parse().ok()?,
            std::str::from_utf8(d).ok()?.parse().ok()?,
        ))
    };
    Some((stat, rest))
}

fn split_leading_numstat(raw: &[u8]) -> (Option<u64>, Option<u64>, &[u8], bool) {
    if let Some(nl) = raw.iter().position(|&b| b == b'\n')
        && let Some((stat, _)) = parse_numstat_line(&raw[..nl])
    {
        return match stat {
            None => (None, None, &raw[nl + 1..], true),
            Some((a, d)) => (Some(a), Some(d), &raw[nl + 1..], false),
        };
    }
    (None, None, raw, false)
}

/// Extracts only diff sections whose `diff --git` header matches
/// `(old, new)` verbatim (supporting C-quoted paths).
/// Returns `None` for binary, `Some(Some(hunks))` for text, `Some(None)` for empty.
fn extract_matching_patch(raw: &[u8], old: &[u8], new: &[u8]) -> Option<Option<String>> {
    let (mut hunks, mut bin, mut matched, mut in_hunks) = (String::new(), false, false, false);
    for line in raw.split_inclusive(|&b| b == b'\n') {
        if line.starts_with(b"diff --git ") {
            (matched, in_hunks) = (header_matches(line, old, new), false);
        } else if matched && (in_hunks || line.starts_with(b"@@ ")) {
            if !in_hunks && !hunks.is_empty() && !hunks.ends_with('\n') {
                hunks.push('\n');
            }
            in_hunks = true;
            hunks.push_str(&String::from_utf8_lossy(line));
        } else if matched
            && (line.starts_with(b"Binary files ") || line.starts_with(b"GIT binary patch"))
        {
            bin = true;
        }
    }
    if !hunks.is_empty() {
        Some(Some(hunks.trim_end_matches('\n').to_owned()))
    } else if bin {
        None
    } else {
        Some(None)
    }
}

fn header_matches(line: &[u8], old: &[u8], new: &[u8]) -> bool {
    fn tok<'a>(b: &'a [u8], pfx: &[u8], exp: &[u8]) -> Option<&'a [u8]> {
        if let Some(after) = b.strip_prefix(b"\"") {
            let (u, rest) = unquote_git_path(after)?;
            (u.strip_prefix(pfx)? == exp).then_some(rest)
        } else {
            b.strip_prefix(pfx)?.strip_prefix(exp)
        }
    }
    line.strip_suffix(b"\n")
        .unwrap_or(line)
        .strip_prefix(b"diff --git ")
        .and_then(|r| tok(r, b"a/", old))
        .and_then(|r| r.strip_prefix(b" "))
        .and_then(|r| tok(r, b"b/", new))
        .is_some_and(<[u8]>::is_empty)
}

fn unquote_git_path(bytes: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    const ESC_KEYS: &[u8] = b"\\\"nrtabfv";
    const ESC_VALS: &[u8] = b"\\\"\n\r\t\x07\x08\x0c\x0b";
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, &bytes[i + 1..])),
            b'\\' => {
                i += 1;
                let esc = *bytes.get(i)?;
                if let Some(pos) = ESC_KEYS.iter().position(|&k| k == esc) {
                    out.push(ESC_VALS[pos]);
                } else if (b'0'..=b'7').contains(&esc) {
                    let s = std::str::from_utf8(bytes.get(i..i + 3)?).ok()?;
                    out.push(u8::from_str_radix(s, 8).ok()?);
                    i += 2;
                } else {
                    out.push(esc);
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_untracked_file_that_cannot_be_compared_with_the_secrets_shows_nothing() {
        let root = tempfile::tempdir().unwrap();
        let (dir, scratch) = (root.path().join("d"), root.path().join("s".repeat(200)));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&scratch).unwrap();
        let length = libc::PATH_MAX as usize - root.path().as_os_str().len() - 100;
        let mut rel = vec!["p".repeat(200); (length - 1) / 201].join("/");
        rel.push('/');
        rel.push_str(&"f".repeat(length - rel.len()));
        let file = dir.join(&rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "token").unwrap();
        for (known, shows) in [(false, true), (true, false)] {
            let specs = [(rel.clone().into_bytes(), false, 3)];
            let (slots, to_hash) = stage_page_work(&dir, &scratch, &specs, known).unwrap();
            assert!(to_hash.is_empty());
            assert_eq!(matches!(slots[0], StagedSlot::Untracked(_)), shows);
            fs::remove_dir_all(scratch.join("work")).unwrap();
        }
    }

    #[test]
    fn secret_paths_match_env_keys_and_credentials_without_false_positives() {
        for secret in [
            ".env",
            ".env.local",
            ".env-prod",
            ".env_prod",
            ".env.prod (copy)",
            ".env~",
            ".gitconfig",
            "terraform.tfstate",
            "terraform.tfstate.backup",
            "secrets/db.txt",
            ".dev.vars",
            ".dev.vars.local",
            "infra/terraform.tfvars",
            "infra/prod.tfvars.json",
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
            ".AWS/k",
            ".Env",
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            "config/credentials.json",
            "config/secrets.yaml",
            "service-account-prod.json",
            ".cargo/credentials",
            ".cargo/credentials.toml",
            ".claude/.credentials.json",
            ".claude/settings.local.json",
            ".codex/auth.json",
            ".pi/agent/auth.json",
        ] {
            assert!(is_secret_path(secret), "expected secret: {secret}");
        }
        for safe in [
            ".claude/settings.json",
            ".claude/skills/review/SKILL.md",
            "src/tokens.rs",
            "src/auth.ts",
            "src/key.rs",
            "src/secret_handler.rs",
            "keys/id_ed25519.pub",
            "docs/credentials.md",
            ".cargo/config.toml",
            ".cargo/config",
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
        let (cut_p, was_cut) = clean_and_cut_path(&"é".repeat(600));
        assert!(was_cut && cut_p.len() <= MAX_PATH_BYTES);
        let (patch, p_cut) = clean_and_cut_patch("@@ -1 +1 @@\r\n+\u{2066}hi\x07\tthere\u{200F}\n");
        assert_eq!(patch, "@@ -1 +1 @@\n+hi\tthere\n");
        assert!(!p_cut);
        let (capped, capped_flag) = clean_and_cut_patch(&"x".repeat(4500));
        assert_eq!(capped.chars().count(), 4000);
        assert!(capped_flag);
    }

    #[test]
    fn child_budget_enforces_max_children_bound() {
        let signal = AbortSignal::default();
        let permit = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
        let mut runner = GitRunner {
            git: "git",
            deadline: Instant::now() + Duration::from_secs(10),
            spawned: 0,
            signal: &signal,
            permit: &Arc::new(permit),
        };
        for _ in 0..32 {
            assert!(runner.take_slot().is_ok());
        }
        assert!(runner.take_slot().is_err());
    }

    #[test]
    fn a_file_name_that_ends_with_a_space_keeps_its_patch() {
        let header = b"diff --git a/foo  b/foo \n";
        assert!(header_matches(header, b"foo ", b"foo "));
        assert!(!header_matches(header, b"foo ", b"foo"));
    }

    #[tokio::test]
    async fn a_child_that_cannot_be_reaped_keeps_its_permit_and_not_the_request() {
        let slots = Arc::new(Semaphore::new(1));
        let permit = Arc::new(Arc::clone(&slots).acquire_owned().await.unwrap());
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        let reaped = reap(
            async move {
                let _ = ended.await;
            },
            &permit,
        );
        tokio::time::timeout(Duration::from_secs(5), reaped)
            .await
            .expect("the request must not wait for the child");
        drop(permit);
        assert_eq!(slots.available_permits(), 0);
        end.send(()).unwrap();
        let freed = tokio::time::timeout(Duration::from_secs(5), slots.acquire()).await;
        assert!(freed.is_ok_and(|slot| slot.is_ok()));
    }

    #[test]
    fn extract_matching_patch_ignores_nested_secret_section_and_keeps_quoted_exact_path() {
        let diff = concat!(
            "diff --git \"a/conf\\\"\" \"b/conf\\\"\"\n",
            "deleted file mode 100644\n",
            "--- \"a/conf\\\"\"\n",
            "+++ /dev/null\n",
            "@@ -1 +0,0 @@\n",
            "-base\n",
            "diff --git \"a/conf\\\"/.env\" \"b/conf\\\"/.env\"\n",
            "new file mode 100644\n",
            "--- /dev/null\n",
            "+++ \"b/conf\\\"/.env\"\n",
            "@@ -0,0 +1 @@\n",
            "+API=CANARY_ENV\n",
        );
        match extract_matching_patch(diff.as_bytes(), b"conf\"", b"conf\"") {
            Some(Some(hunks)) => {
                assert_eq!(hunks, "@@ -1 +0,0 @@\n-base");
                assert!(!hunks.contains("CANARY_ENV"));
            }
            _ => panic!("expected hunks"),
        }
    }

    #[test]
    fn sanitize_remote_reply_enforces_sizes_bidi_control_and_secret_invariants() {
        let valid = json!({
            "version": 1, "state": "ok", "at": "2027-01-01T00:00:00.000Z",
            "base": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "head": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "uncommitted": false, "page": 1, "total": 1, "more": false, "partial": false,
            "files": [{
                "path": "src/a.rs", "previousPath": null, "status": "modified",
                "additions": 1, "deletions": 0, "partial": false,
                "patch": "@@ -1 +1,2 @@\n+x\t1",
                "binary": false, "tooLarge": false, "secret": false
            }]
        });
        assert!(sanitize_remote_reply(valid.clone()).is_some());
        for s in ["refused", "gone", "unavailable"] {
            assert_eq!(sanitize_remote_reply(state(s)), Some(state(s)));
        }
        for mutator in [
            |v: &mut Value| v["files"][0]["path"] = json!("a/\u{202E}b.rs"),
            |v: &mut Value| v["files"][0]["patch"] = json!("@@ -1 +1 @@\n+\u{2066}x"),
            |v: &mut Value| v["files"][0]["patch"] = json!("x".repeat(4001)),
            |v: &mut Value| v["files"][0]["secret"] = json!(true),
            |v: &mut Value| v["extra"] = json!(1),
            |v: &mut Value| v["files"][0]["extra"] = json!(1),
            |v: &mut Value| v["files"][0]["path"] = json!(".env"),
        ] {
            let mut bad = valid.clone();
            mutator(&mut bad);
            assert!(sanitize_remote_reply(bad.clone()).is_none(), "{bad}");
        }
        assert!(
            sanitize_remote_reply(json!({"version": 1, "state": "refused", "files": []})).is_none()
        );
        assert!(
            sanitize_remote_reply(json!({"version": 1, "state": "gone", "extra": 1})).is_none()
        );
    }

    #[test]
    fn read_regular_file_rejects_intermediate_dir_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let wt = dir.path().join("wt");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&wt).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "CANARY_DIRLINK\n").unwrap();
        std::os::unix::fs::symlink(&outside, wt.join("sub")).unwrap();
        let root_fd = open_dir_nofollow(&wt, ReadError::Refused).unwrap();
        assert!(matches!(
            read_regular_file(&root_fd, b"sub/secret.txt"),
            WorktreeRead::NonRegular
        ));
    }

    #[test]
    fn blocking_work_does_not_freeze_runtime_and_keeps_permit_while_stuck() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let local = tokio::task::LocalSet::new();
        rt.block_on(local.run_until(async {
            let slots = Arc::new(Semaphore::new(CONCURRENCY));
            let sig = Rc::new(AbortSignal::default());
            let mut gates = Vec::new();
            let mut handles = Vec::new();
            for _ in 0..CONCURRENCY {
                let p = Arc::new(Arc::clone(&slots).acquire_owned().await.unwrap());
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                gates.push(tx);
                let sig_c = Rc::clone(&sig);
                let dl = Instant::now() + Duration::from_millis(120);
                handles.push(tokio::task::spawn_local(async move {
                    run_blocking(dl, &sig_c, &p, move || {
                        let _ = rx.recv();
                        Ok(())
                    })
                    .await
                }));
            }
            let t0 = Instant::now();
            tokio::time::sleep(Duration::from_millis(15)).await;
            assert!(t0.elapsed() < Duration::from_millis(80));
            for h in handles {
                assert!(matches!(h.await.unwrap(), Err(ReadError::Unavailable)));
            }
            assert_eq!(slots.available_permits(), 0);
            drop(gates);
            let released = timeout_at(
                Instant::now() + Duration::from_secs(2),
                Arc::clone(&slots).acquire_many_owned(CONCURRENCY as u32),
            )
            .await;
            assert!(released.is_ok());
        }));
    }
}
