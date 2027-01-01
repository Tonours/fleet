use super::*;
use std::time::Instant;

const LIMIT: i64 = 50;
const ASSESS_SECONDS: u64 = 30;

pub(crate) fn prune_age_ms(text: &str) -> Option<i64> {
    let (digits, unit) = text.split_at_checked(text.len().checked_sub(1)?)?;
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let scale = match unit {
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    digits
        .parse::<i64>()
        .ok()?
        .checked_mul(scale)
        .filter(|n| *n <= 36500 * 86_400_000)
}

pub(super) fn git_env(dir: &str, bind: bool) -> Vec<(String, String)> {
    let mut env: Vec<_> = std::env::vars()
        .filter(|(key, _)| !key.starts_with("GIT_"))
        .collect();
    env.push((
        "GIT_CEILING_DIRECTORIES".into(),
        Path::new(dir)
            .parent()
            .unwrap_or(Path::new("/"))
            .to_string_lossy()
            .into_owned(),
    ));
    env.push(("GIT_OPTIONAL_LOCKS".into(), "0".into()));
    env.push(("LC_ALL".into(), "C".into()));
    if bind {
        env.push(("GIT_WORK_TREE".into(), dir.into()));
    }
    env
}

fn canonical(path: &str) -> Result<std::path::PathBuf, String> {
    fs::canonicalize(path).map_err(|e| format!("cannot inspect directory: {e}"))
}

impl Threads {
    pub(super) async fn read_git(
        &self,
        dir: &str,
        args: &[&str],
        bind: bool,
    ) -> Result<String, String> {
        self.git_at(dir, args, bind, 3_000).await
    }

    pub(super) async fn git_at(
        &self,
        dir: &str,
        args: &[&str],
        bind: bool,
        timeout_ms: u64,
    ) -> Result<String, String> {
        self.git_at_up_to(dir, args, bind, timeout_ms, READ_COMMAND_BYTES)
            .await
    }

    pub(super) async fn git_at_up_to(
        &self,
        dir: &str,
        args: &[&str],
        bind: bool,
        timeout_ms: u64,
        max_bytes: usize,
    ) -> Result<String, String> {
        let argv: Vec<String> = [
            "-C",
            dir,
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.pager=cat",
            "-c",
            "protocol.allow=never",
        ]
        .into_iter()
        .chain(args.iter().copied())
        .map(str::to_string)
        .collect();
        let mut env = git_env(dir, bind);
        env.extend([
            ("GIT_NO_LAZY_FETCH".into(), "1".into()),
            ("GIT_ALLOW_PROTOCOL".into(), "fleet-none".into()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GIT_ASKPASS".into(), "/usr/bin/false".into()),
            ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
            ("GIT_PAGER".into(), "cat".into()),
            ("PAGER".into(), "cat".into()),
        ]);
        read_command_up_to(
            &self.git,
            &argv,
            timeout_ms,
            max_bytes,
            Some(&ReadCommandOptions {
                health: self.storage.health_recorder(),
                env: Some(env),
                ..ReadCommandOptions::default()
            }),
        )
        .await
        .map_err(|(message, _)| message)
    }

    pub(super) async fn worktree_identity(
        &self,
        repo: &str,
        dir: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        if fs::symlink_metadata(dir)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err("worktree directory is a symlink".into());
        }
        let root = canonical(dir)?;
        let common_args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        // Keep the four concurrent git futures off the stack of every
        // enclosing worker, relay and cleanup operation.
        let (top, common, expected, listed) = Box::pin(async {
            tokio::join!(
                self.git_at(dir, &["rev-parse", "--show-toplevel"], false, timeout_ms),
                self.git_at(dir, &common_args, false, timeout_ms),
                self.git_at(repo, &common_args, false, timeout_ms),
                self.git_at(
                    repo,
                    &["worktree", "list", "--porcelain", "-z"],
                    false,
                    timeout_ms
                )
            )
        })
        .await;
        if canonical(top?.trim())? != root {
            return Err("worktree resolves to a different repository root".into());
        }
        if canonical(common?.trim())? != canonical(expected?.trim())? {
            return Err("worktree belongs to a different repository".into());
        }
        let listed = listed?;
        if !listed
            .split('\0')
            .filter_map(|line| line.strip_prefix("worktree "))
            .any(|path| canonical(path).ok().as_ref() == Some(&root))
        {
            return Err("worktree is not registered in its repository".into());
        }
        Ok(())
    }

    pub(super) async fn worktree_status(
        &self,
        repo: &str,
        dir: &str,
        timeout_ms: u64,
    ) -> Result<String, String> {
        self.worktree_status_info(repo, dir, timeout_ms)
            .await
            .map(|status| status.porcelain)
    }

    pub(super) async fn worktree_status_info(
        &self,
        repo: &str,
        dir: &str,
        timeout_ms: u64,
    ) -> Result<status::WorktreeStatus, String> {
        status::worktree_status_info(
            &self.git,
            self.status_dir.as_deref(),
            &self.status_slots,
            repo,
            dir,
            timeout_ms,
            self.storage.health_recorder(),
        )
        .await
    }

    pub(super) async fn worktree_status_moved(
        &self,
        gitdir: &Path,
        common: &Path,
        moved_dir: &str,
        timeout_ms: u64,
    ) -> Result<status::WorktreeStatus, String> {
        status::worktree_status_moved(
            &self.git,
            self.status_dir.as_deref(),
            &self.status_slots,
            gitdir,
            common,
            moved_dir,
            timeout_ms,
            self.storage.health_recorder(),
        )
        .await
    }

    async fn saved_work(&self, thread: &ThreadRecord) -> Result<Option<String>, String> {
        // Discussion directories belong to their project, not to the resolved task.
        if thread.kind == ThreadKind::Discussion {
            return Ok(thread
                .kept
                .as_ref()
                .map(|_| "discussion has a saved-work marker".into()));
        }
        let Some(repo) = thread.repo.as_deref() else {
            return if thread.kept.is_none() {
                Ok(None)
            } else {
                Err("saved work has no repository to inspect".into())
            };
        };
        if let Some(aside) = left_aside(&thread.dir) {
            return Ok(Some(format!("recovery directory remains: {aside}")));
        }
        match fs::symlink_metadata(&thread.dir) {
            Ok(_) => {
                self.worktree_identity(repo, &thread.dir, 3_000).await?;
                if canonical(repo)? == canonical(&thread.dir)? {
                    return Err("thread directory is the shared repository".into());
                }
                if fs::symlink_metadata(format!("{}/.gitmodules", thread.dir)).is_ok() {
                    return Err("worktree has submodules".into());
                }
                if let Some(reason) = &thread.kept
                    && (owner_worktree_keep(reason) || reason.starts_with(CLEANUP_FAILED))
                {
                    return Ok(Some(reason.clone()));
                }
                let status_info = self.worktree_status_info(repo, &thread.dir, 3_000).await?;
                if status_info.has_submodule {
                    return Err("worktree has submodules".into());
                }
                let status = status_info.porcelain;
                if worktree::dirty_status(&status).next().is_some() {
                    return Ok(Some("uncommitted changes".into()));
                }
                if worktree::ignored_paths(&status).any(|entry| {
                    let path = entry.trim_end_matches('/');
                    path == "PLAN.md"
                        || path == "docs/plan"
                        || path.starts_with("docs/plan/")
                        || (path == "docs"
                            && fs::symlink_metadata(format!("{}/docs/plan", thread.dir)).is_ok())
                }) {
                    return Ok(Some("ignored plan recovery files remain".into()));
                }
                let refs = self
                    .read_git(
                        &thread.dir,
                        &[
                            "for-each-ref",
                            "--contains",
                            "HEAD",
                            "--count=1",
                            "--format=%(refname)",
                            "refs/heads",
                            "refs/remotes",
                        ],
                        true,
                    )
                    .await?;
                if refs.trim().is_empty() {
                    return Ok(Some("commits on no branch".into()));
                }
                // The worktree may have moved since resolution: judge its actual HEAD,
                // not only the branch recorded when the thread was resolved.
                let head = self
                    .read_git(&thread.dir, &["rev-parse", "HEAD"], true)
                    .await?;
                let head = head.trim();
                if thread.resolution == Some(ThreadResolution::Merged) {
                    if thread.resolved_head.as_deref() != Some(head) {
                        return Ok(Some(
                            "worktree HEAD differs from the resolved PR head".into(),
                        ));
                    }
                } else {
                    let count = self
                        .read_git(
                            &thread.dir,
                            &["rev-list", "--count", "HEAD", "--not", "--remotes"],
                            true,
                        )
                        .await?;
                    if count
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| "invalid unpushed commit count")?
                        > 0
                    {
                        return Ok(Some("unpushed local commits".into()));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot inspect worktree: {e}")),
        }
        if let Some(branch) = &thread.branch {
            let reference = format!("refs/heads/{branch}");
            let head = self
                .read_git(
                    repo,
                    &["for-each-ref", "--format=%(objectname)", &reference],
                    false,
                )
                .await?;
            let head = head.trim();
            if !head.is_empty() {
                if thread.resolution == Some(ThreadResolution::Merged) {
                    if thread.resolved_head.as_deref() != Some(head) {
                        return Ok(Some("local commits after the PR head".into()));
                    }
                } else {
                    let count = self
                        .read_git(
                            repo,
                            &["rev-list", "--count", &reference, "--not", "--remotes"],
                            false,
                        )
                        .await?;
                    if count
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| "invalid unpushed commit count")?
                        > 0
                    {
                        return Ok(Some("unpushed local commits".into()));
                    }
                }
            }
        }
        Ok(None)
    }

    pub async fn prune(self: &Rc<Self>, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        if fields
            .keys()
            .any(|key| !["olderThan", "dryRun", "force", "after"].contains(&key.as_str()))
        {
            return Err(CallError::other(
                "thread prune takes only olderThan, dryRun, force and after",
            ));
        }
        let age = optional_text(&fields, "olderThan")?.unwrap_or_else(|| "1d".into());
        let age_ms = prune_age_ms(&age).ok_or_else(|| {
            CallError::range("olderThan must be an integer with s, m, h or d, at most 36500d")
        })?;
        let boolean = |name| -> CallResult<bool> {
            match fields.get(name) {
                None => Ok(false),
                Some(Value::Bool(value)) => Ok(*value),
                _ => Err(CallError::other(format!("{name} must be a boolean"))),
            }
        };
        let dry_run = boolean("dryRun")?;
        let force = boolean("force")?;
        let after = optional_text(&fields, "after")?.unwrap_or_default();
        if !after.is_empty() && !valid_prune_cursor(&after) {
            return Err(CallError::range("after must be a thread id"));
        }
        let now = now_ms();
        let cutoff = now - age_ms;
        let (rows, total) = self.storage.thread_prune_page(&after, LIMIT)?;
        let mut holds = Vec::new();
        let mut allowed = HashSet::new();
        let mut reports = BTreeMap::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(ASSESS_SECONDS);
        let started = Instant::now();
        const PRUNE_CONCURRENCY: usize = 4;
        let mut to_assess = Vec::new();
        for row in &rows {
            let at = row.resolved_at.as_deref().and_then(parse_ms);
            let reason = if at.is_none_or(|at| at > now) {
                Some("unknown resolved_at".to_string())
            } else if at.is_some_and(|at| at >= cutoff) {
                Some("resolution is too recent".into())
            } else if self.inflight.borrow().contains(&row.id) {
                Some("thread operation is in progress".into())
            } else if self
                .jobs
                .borrow()
                .as_ref()
                .is_some_and(|jobs| !jobs.listed(&row.id).is_empty())
            {
                Some("thread job is running or queued".into())
            } else if tokio::time::Instant::now() >= deadline {
                Some("not assessed: time budget exhausted".into())
            } else if self.halted() {
                Some("daemon is stopping".into())
            } else {
                None
            };
            if let Some(reason) = reason {
                reports.insert(row.id.clone(), json!({"id":row.id,"project":row.project,"slug":row.slug,"resolution":row.resolution,"ageMs":at.map(|at| now-at),"recordedSavedWork":row.kept,"savedWork":Value::Null,"reason":reason}));
            } else {
                to_assess.push((row, at));
            }
        }
        for chunk in to_assess.chunks(PRUNE_CONCURRENCY) {
            let mut active = Vec::new();
            for &(row, at) in chunk {
                let reason = if self.inflight.borrow().contains(&row.id) {
                    Some("thread operation is in progress".to_string())
                } else if self
                    .jobs
                    .borrow()
                    .as_ref()
                    .is_some_and(|jobs| !jobs.listed(&row.id).is_empty())
                {
                    Some("thread job is running or queued".into())
                } else if tokio::time::Instant::now() >= deadline {
                    Some("not assessed: time budget exhausted".into())
                } else if self.halted() {
                    Some("daemon is stopping".into())
                } else {
                    None
                };
                if let Some(reason) = reason {
                    reports.insert(row.id.clone(), json!({"id":row.id,"project":row.project,"slug":row.slug,"resolution":row.resolution,"ageMs":at.map(|at| now-at),"recordedSavedWork":row.kept,"savedWork":Value::Null,"reason":reason}));
                } else {
                    holds.push(self.hold(&row.id));
                    active.push((row, at));
                }
            }
            if active.is_empty() {
                continue;
            }
            let assessments = futures_util::future::join_all(
                active
                    .iter()
                    .map(|&(row, _)| tokio::time::timeout_at(deadline, self.saved_work(row))),
            )
            .await;
            for ((row, at), assessment) in active.into_iter().zip(assessments) {
                let mut saved = None;
                let reason = match assessment {
                    Ok(Ok(reason)) => {
                        saved = reason;
                        if saved.is_some() && !force {
                            Some("saved work; use --force to forget metadata".to_string())
                        } else {
                            None
                        }
                    }
                    Ok(Err(error)) => {
                        saved = Some(format!("unknown: {}", why(&error)));
                        if force {
                            None
                        } else {
                            Some("unknown saved work; use --force to forget metadata".into())
                        }
                    }
                    Err(_) => Some("not assessed: time budget exhausted".into()),
                };
                if reason.is_none() {
                    allowed.insert(row.id.clone());
                }
                reports.insert(row.id.clone(), json!({"id":row.id,"project":row.project,"slug":row.slug,"resolution":row.resolution,"ageMs":at.map(|at| now-at),"recordedSavedWork":row.kept,"savedWork":saved,"reason":reason}));
            }
        }
        // Recheck filesystem evidence after the batch's asynchronous reads; editors remain outside Fleet's lock.
        let to_recheck: Vec<&ThreadRecord> = rows
            .iter()
            .filter(|row| allowed.contains(&row.id))
            .collect();
        for chunk in to_recheck.chunks(PRUNE_CONCURRENCY) {
            let mut active = Vec::new();
            for &row in chunk {
                let reason = if self.halted() {
                    Some("daemon is stopping".to_string())
                } else if self
                    .jobs
                    .borrow()
                    .as_ref()
                    .is_some_and(|jobs| !jobs.listed(&row.id).is_empty())
                {
                    Some("thread job is running or queued".into())
                } else if tokio::time::Instant::now() >= deadline {
                    Some("not assessed: time budget exhausted".into())
                } else {
                    None
                };
                if let Some(reason) = reason {
                    allowed.remove(&row.id);
                    reports.get_mut(&row.id).unwrap()["reason"] = json!(reason);
                } else {
                    active.push(row);
                }
            }
            if active.is_empty() {
                continue;
            }
            let rechecks = futures_util::future::join_all(
                active
                    .iter()
                    .map(|&row| tokio::time::timeout_at(deadline, self.saved_work(row))),
            )
            .await;
            for (row, recheck) in active.into_iter().zip(rechecks) {
                let reason = match recheck {
                    Ok(Ok(saved)) => {
                        reports.get_mut(&row.id).unwrap()["savedWork"] = json!(saved);
                        if saved.is_some() && !force {
                            Some("saved work changed during inspection".to_string())
                        } else {
                            None
                        }
                    }
                    Ok(Err(error)) => {
                        reports.get_mut(&row.id).unwrap()["savedWork"] =
                            json!(format!("unknown: {}", why(&error)));
                        if !force {
                            Some("saved work became uncertain during inspection".into())
                        } else {
                            None
                        }
                    }
                    Err(_) => Some("not assessed: time budget exhausted".into()),
                };
                if let Some(reason) = reason {
                    allowed.remove(&row.id);
                    reports.get_mut(&row.id).unwrap()["reason"] = json!(reason);
                }
            }
        }
        let commit = self
            .storage
            .prune_threads(&rows, &allowed, cutoff, dry_run)?;
        for (id, reason) in &commit.retained {
            reports.get_mut(id).unwrap()["reason"] = json!(reason);
        }
        for report in reports.values_mut() {
            report["action"] = json!(if report["reason"].is_null() {
                if dry_run { "would-remove" } else { "removed" }
            } else {
                "keep"
            });
        }
        if !dry_run {
            for id in &commit.removed {
                self.forget(id)?;
            }
        }
        drop(holds);
        Ok(
            json!({"dryRun":dry_run,"olderThan":age,"force":force,"threads":reports.into_values().collect::<Vec<_>>(),"removed":if dry_run {0} else {commit.removed.len()},"wouldRemove":commit.removed.len(),"sessions":commit.sessions,"retainedSessions":commit.retained_sessions,"remaining":total-rows.len() as i64,"next":if total>rows.len() as i64 {rows.last().map(|r| r.id.clone())} else {None},"elapsedMs":started.elapsed().as_millis(),"note":"metadata only; files and Git refs are retained; a client timeout is not a rollback"}),
        )
    }
}

pub(crate) fn valid_prune_cursor(id: &str) -> bool {
    id.len() == 10 && id.starts_with('t') && id.as_bytes()[1..].iter().all(|c| ID_CHARS.contains(c))
}
