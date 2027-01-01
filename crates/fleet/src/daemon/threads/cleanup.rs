use super::*;

impl Threads {
    async fn listed(&self, repo: &str, dir: &str) -> Result<bool, String> {
        let list = self
            .git_at(
                repo,
                &["worktree", "list", "--porcelain"],
                false,
                GIT_TIMEOUT_MS,
            )
            .await?;
        let wanted = format!("worktree {dir}");
        Ok(list.split('\n').any(|line| line == wanted))
    }

    /// Whether the folder of a worktree is gone, once git has forgotten it and no
    /// cleanup left it aside. The caller has the turn of the worktrees: beside
    /// it, a folder that a cleanup moves aside would come back.
    async fn gone(&self, repo: &str, dir: &str) -> Result<bool, String> {
        if folder_gone(dir)
            && let Some(aside) = left_aside(dir)
        {
            fs::rename(&aside, dir).map_err(|error| format!("cannot put {aside} back: {error}"))?;
        }
        if !folder_gone(dir) {
            return Ok(false);
        }
        if self.listed(repo, dir).await? {
            self.git_at(repo, &["worktree", "remove", dir], false, GIT_TIMEOUT_MS)
                .await?;
        }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    async fn move_aside(
        &self,
        repo: &str,
        dir: &str,
        gitdir: &Path,
        common: &Path,
        expected_head: &str,
        expected_status: &str,
        unchanged: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        let stamp = now_ms();
        let removing = format!("{dir}.{stamp}.removing");
        if let Err(error) = fs::rename(dir, &removing) {
            return Some(format!("{CLEANUP_FAILED}cannot move it aside: {error}"));
        }
        let restore = |reason: String| -> Option<String> {
            if !folder_gone(dir) {
                return Some(format!("{reason}; left at {removing}: {dir} came back"));
            }
            Some(match fs::rename(&removing, dir) {
                Ok(()) => reason,
                Err(back) => format!("{reason}; left at {removing}: {back}"),
            })
        };
        let moved_ok = match fs::canonicalize(&removing) {
            Ok(moved_root) if worktree::contains_mount(&moved_root) => {
                return restore("worktree kept: contains a mount point".into());
            }
            Err(error) => {
                return restore(format!(
                    "{CLEANUP_FAILED}cannot inspect moved worktree: {error}"
                ));
            }
            Ok(_) => {
                self.worktree_status_moved(gitdir, common, &removing, GIT_TIMEOUT_MS)
                    .await
            }
        };
        match moved_ok {
            Ok(moved_status) => {
                if moved_status.has_submodule {
                    return restore("worktree kept: contains a submodule".into());
                }
                let moved_head = match self
                    .git_at(
                        repo,
                        &[
                            "--git-dir",
                            &gitdir.to_string_lossy(),
                            "rev-parse",
                            "--verify",
                            "HEAD",
                        ],
                        false,
                        GIT_TIMEOUT_MS,
                    )
                    .await
                {
                    Ok(head) => head,
                    Err(error) => return restore(format!("{CLEANUP_FAILED}{}", why(&error))),
                };
                if moved_status.porcelain != expected_status
                    || moved_head.trim() != expected_head
                    || !unchanged(&removing)
                    || !folder_gone(dir)
                {
                    return restore("worktree kept: worktree changed during cleanup".into());
                }
            }
            Err(error) => return restore(format!("{CLEANUP_FAILED}{}", why(&error))),
        }
        if let Err(error) = self
            .git_at(repo, &["worktree", "remove", dir], false, GIT_TIMEOUT_MS)
            .await
            && !matches!(self.listed(repo, dir).await, Ok(false))
        {
            return restore(format!("{CLEANUP_FAILED}{}", why(&error)));
        }
        self.delete_aside(&removing, dir);
        None
    }

    fn delete_aside(&self, aside: &str, dir: &str) {
        if let Err(error) = fs::rename(aside, format!("{dir}.{}.deleting", now_ms())) {
            self.log(&format!(
                "worktree {aside}: cannot move it to deletion: {error}"
            ));
        }
        self.delete_leftovers_of(dir);
    }

    fn delete_leftovers_of(&self, dir: &str) {
        let parent = dirname(dir);
        let log = Rc::clone(&self.log);
        tokio::task::spawn_local(async move {
            let failed = tokio::task::spawn_blocking(move || delete_leftovers(&parent))
                .await
                .unwrap_or_else(|error| vec![error.to_string()]);
            for line in failed {
                log(&line);
            }
        });
    }

    pub(super) async fn remove_review(&self, thread: &ThreadRecord) -> Option<String> {
        let clone = format!("{}/repo", thread.dir);
        if !std::path::Path::new(&clone).join(".git").exists() {
            return None;
        }
        let owner = match self
            .git_at(
                &clone,
                &["config", "--default", "", "--get", REVIEW_KEY],
                false,
                GIT_TIMEOUT_MS,
            )
            .await
        {
            Ok(owner) => owner,
            Err(error) => return Some(format!("{REVIEW_KEPT}{error}")),
        };
        if js_trim(&owner) != thread.id {
            return None;
        }
        if let Err(error) = fs::rename(&clone, format!("{}.{}.deleting", thread.dir, now_ms())) {
            return Some(format!("{REVIEW_KEPT}{error}"));
        }
        self.delete_leftovers_of(&thread.dir);
        Some("review checkout removed".to_string())
    }

    async fn index_hides(&self, dir: &str) -> Result<bool, String> {
        let entries = self
            .git_at_up_to(
                dir,
                &["ls-files", "-v", "-z"],
                true,
                GIT_TIMEOUT_MS,
                INDEX_LIST_BYTES,
            )
            .await?;
        Ok(entries.split('\0').any(|entry| {
            entry.split_once(' ').is_some_and(|(flag, _)| {
                flag == "S" || flag.bytes().any(|b| b.is_ascii_lowercase())
            })
        }))
    }

    pub(super) async fn remove_worktree(
        &self,
        repo: &str,
        thread: &ThreadRecord,
        reclaim: bool,
        discard: bool,
    ) -> Option<String> {
        let dir = &thread.dir;
        let run = async {
            if folder_gone(dir) {
                let _turn = git_turns::worktrees(repo).await;
                if self.gone(repo, dir).await? {
                    return Ok(None);
                }
            }
            if let Some(aside) = left_aside(dir) {
                return Ok(Some(format!("worktree kept: worktree left at {aside}")));
            }

            self.worktree_identity(repo, dir, GIT_TIMEOUT_MS).await?;
            let root = fs::canonicalize(dir).map_err(|error| error.to_string())?;
            if fs::canonicalize(repo).map_err(|error| error.to_string())? == root {
                return Err("worktree is the shared repository".into());
            }
            if worktree::contains_mount(&root) {
                return Ok(Some("worktree kept: contains a mount point".into()));
            }
            let head = self
                .git_at(
                    dir,
                    &["rev-parse", "--verify", "HEAD"],
                    true,
                    GIT_TIMEOUT_MS,
                )
                .await?;
            let head = head.trim();
            if reclaim || discard {
                let branch = self
                    .git_at(dir, &["symbolic-ref", "HEAD"], true, GIT_TIMEOUT_MS)
                    .await?;
                if thread
                    .branch
                    .as_ref()
                    .is_none_or(|name| branch.trim() != format!("refs/heads/{name}"))
                {
                    return Ok(Some(
                        "worktree kept: checked-out branch changed".to_string(),
                    ));
                }
            } else {
                if !self.published(repo, thread, head).await? {
                    return Ok(Some(
                        "worktree kept: HEAD is not verified on origin".to_string(),
                    ));
                }
                if !worktree::valid_note(dir) {
                    return Ok(Some(
                        "worktree kept: handoff note missing or unreadable".to_string(),
                    ));
                }
            }

            let policy = self.worktree_policy(thread);
            let mut status_info = self.worktree_status_info(repo, dir, GIT_TIMEOUT_MS).await?;
            if let Some(names) = reports(worktree::dirty_status(&status_info.porcelain))
                .filter(|names| !names.is_empty())
            {
                if let Err(why) = save_reports(dir, &names) {
                    return Ok(Some(format!("worktree kept: {why}")));
                }
                status_info = self.worktree_status_info(repo, dir, GIT_TIMEOUT_MS).await?;
            }
            if worktree::dirty_status(&status_info.porcelain)
                .next()
                .is_some()
            {
                return Ok(Some("worktree kept: uncommitted changes".to_string()));
            }
            if status_info.has_submodule {
                return Ok(Some("worktree kept: contains a submodule".to_string()));
            }
            let status = status_info.porcelain;
            let plan_names =
                plan_archive_names(dir).map_err(|error| format!("docs/plan: {error}"))?;
            let mut saved_plans = Vec::new();
            if let Some(kept) = self.keep_plans(repo, dir, &mut saved_plans).await? {
                return Ok(Some(kept));
            }
            let disposable = match self.saved_ignored(repo, dir, &status, &policy).await? {
                Ok(disposable) => disposable,
                Err(_) if discard => worktree::IgnoredDisposal::default(),
                Err(reason) => return Ok(Some(format!("worktree kept: {reason}"))),
            };
            let index_file = self
                .git_at(
                    dir,
                    &["rev-parse", "--path-format=absolute", "--git-path", "index"],
                    true,
                    GIT_TIMEOUT_MS,
                )
                .await?;
            let index_file = index_file.trim_end_matches(['\n', '\r']).to_string();
            let index_before = file_stamp(&index_file);
            let plan_bytes = |path: &str| {
                open_nofollow(path)
                    .ok()
                    .and_then(|file| read_plan(file).ok())
            };
            let unchanged = |at: &str| {
                file_stamp(&index_file) == index_before
                    && disposable.unchanged(repo, at)
                    && plan_archive_names(at).is_ok_and(|current| current == plan_names)
                    && saved_plans.iter().all(|(path, archived)| {
                        plan_bytes(&format!("{at}/{path}"))
                            .is_some_and(|local| plan_bytes(archived) == Some(local))
                    })
            };
            if self.index_hides(dir).await? {
                return Ok(Some(INDEX_HIDES.into()));
            }
            let _turn = git_turns::worktrees(repo).await;
            if self.gone(repo, dir).await? {
                return Ok(None);
            }
            if let Some(aside) = left_aside(dir) {
                return Ok(Some(format!("worktree kept: worktree left at {aside}")));
            }
            if reclaim && self.inflight.borrow().contains(&thread.id) {
                return Ok(Some(
                    "worktree kept: worktree changed during cleanup".to_string(),
                ));
            }
            self.worktree_identity(repo, dir, GIT_TIMEOUT_MS).await?;
            let current_head = self
                .git_at(
                    dir,
                    &["rev-parse", "--verify", "HEAD"],
                    true,
                    GIT_TIMEOUT_MS,
                )
                .await?;
            let branch_head_file = if reclaim || discard {
                Some(
                    self.git_at(
                        dir,
                        &["rev-parse", "--path-format=absolute", "--git-path", "HEAD"],
                        true,
                        GIT_TIMEOUT_MS,
                    )
                    .await?,
                )
            } else {
                None
            };
            let current_status = self.worktree_status_info(repo, dir, GIT_TIMEOUT_MS).await?;
            if current_status.has_submodule {
                return Ok(Some("worktree kept: contains a submodule".to_string()));
            }
            if current_head.trim() != head
                || current_status.porcelain != status
                || !unchanged(dir)
                || worktree::contains_mount(&root)
                || (!reclaim && !discard && !worktree::valid_note(dir))
            {
                return Ok(Some(
                    "worktree kept: worktree changed during cleanup".to_string(),
                ));
            }

            if self
                .storage
                .thread_sessions(&thread.id)
                .map_err(|error| error.to_string())?
                .iter()
                .any(|session| session.ended_at.is_none() || self.panes.has_survivors(&session.id))
            {
                return Ok(Some(
                    "worktree kept: cannot confirm the pane stopped".to_string(),
                ));
            }
            if self
                .jobs
                .borrow()
                .as_ref()
                .is_some_and(|jobs| jobs.busy_in(&thread.id, &root))
            {
                return Ok(Some(
                    "worktree kept: a job still uses the worktree".to_string(),
                ));
            }
            if let Some(path) = branch_head_file {
                let file = open_nofollow(path.trim_end_matches(['\n', '\r']))
                    .map_err(|error| format!("cannot read worktree HEAD: {error}"))?;
                if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
                    return Err("worktree HEAD is not a regular file".into());
                }
                let mut current = String::new();
                file.take(4096)
                    .read_to_string(&mut current)
                    .map_err(|error| format!("cannot read worktree HEAD: {error}"))?;
                if thread
                    .branch
                    .as_ref()
                    .is_none_or(|name| current.trim_end() != format!("ref: refs/heads/{name}"))
                {
                    return Ok(Some("worktree kept: checked-out branch changed".into()));
                }
            }
            if file_stamp(&index_file) != index_before {
                return Ok(Some(
                    "worktree kept: worktree changed during cleanup".to_string(),
                ));
            }
            Ok::<Option<String>, String>(
                self.move_aside(
                    repo,
                    dir,
                    &current_status.gitdir,
                    &current_status.common,
                    head,
                    &status,
                    &unchanged,
                )
                .await,
            )
        }
        .await;
        match run {
            Ok(None) => {
                if let Some(jobs) = self.jobs.borrow().as_ref() {
                    jobs.clear_cache_purge(&thread.id);
                }
                for file in [
                    format!("{dir}.settings.json"),
                    crate::daemon::adversary_tab::log_path(dir),
                ] {
                    if let Err(error) = fs::remove_file(&file)
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        self.log(&format!("worktree {dir}: cannot delete {file}: {error}"));
                    }
                }
                None
            }
            Ok(kept) => kept,
            Err(error) => Some(format!("{CLEANUP_FAILED}{}", why(&error))),
        }
    }

    pub(super) async fn clean_kept(self: &Rc<Self>) -> CallResult<()> {
        for thread in self.storage.kept_threads(-1)?.items {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            let kept = thread.kept.as_deref().unwrap_or_default();
            let recheck = self.cleanup_recheck.borrow().contains(&thread.id);
            let gone = (kept.starts_with("worktree kept: ") || kept.starts_with(CLEANUP_FAILED))
                && folder_gone(&thread.dir);
            let retry = thread.decider_at.is_none()
                && transient_kept(kept)
                && thread.kept_attempts < KEPT_ATTEMPTS;
            if !(gone || retry || recheck) || self.inflight.borrow().contains(&thread.id) {
                continue;
            }
            if kept.starts_with(CLEANUP_FAILED) && !Path::new(&dirname(&thread.dir)).is_dir() {
                continue;
            }
            if !recheck {
                let now = now_ms();
                let due = thread.kept_retry_at.as_deref().and_then(parse_ms);
                let Some(due) = due else {
                    self.storage.kept_retry(
                        &thread.id,
                        thread.kept_attempts,
                        Some(&iso_string(now + KEPT_RETRY_MS)),
                    )?;
                    continue;
                };
                if due > now {
                    continue;
                }
            }
            self.cleanup_recheck.borrow_mut().remove(&thread.id);
            let attempts = if recheck {
                (thread.kept_attempts + 1).min(KEPT_ATTEMPTS)
            } else {
                thread.kept_attempts + 1
            };
            let step = self
                .held(
                    &thread.id,
                    self.resolve_step(&thread.id, ThreadResolution::Owner, None, true, false),
                )
                .await;
            if let Err(error) = step {
                if is_storage(&error) {
                    return Err(error);
                }
                let line = format!(
                    "thread {}: cannot clean what it kept: {}",
                    thread.id,
                    short(error.message())
                );
                self.once(&self.resolve_logs, &thread.id, &line, &line);
            }
            let Some(left) = self
                .storage
                .thread(&thread.id)?
                .and_then(|after| after.kept)
            else {
                continue;
            };
            let next = (attempts < KEPT_ATTEMPTS && transient_kept(&left))
                .then(|| iso_string(now_ms() + KEPT_RETRY_MS));
            self.storage
                .kept_retry(&thread.id, attempts, next.as_deref())?;
        }
        Ok(())
    }

    pub(super) async fn ignored(
        &self,
        dir: &str,
        paths: &[String],
    ) -> Result<HashSet<String>, String> {
        self.worktree_identity(dir, dir, GIT_TIMEOUT_MS).await?;
        let args: Vec<String> = [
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
            "check-ignore",
            "--stdin",
            "-z",
        ]
        .iter()
        .map(|arg| (*arg).to_string())
        .collect();
        let mut env = prune::git_env(dir, true);
        env.extend([
            ("GIT_NO_LAZY_FETCH".into(), "1".into()),
            ("GIT_ALLOW_PROTOCOL".into(), "fleet-none".into()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GIT_ASKPASS".into(), "/usr/bin/false".into()),
            ("SSH_ASKPASS_REQUIRE".into(), "never".into()),
            ("GIT_PAGER".into(), "cat".into()),
            ("PAGER".into(), "cat".into()),
        ]);
        let options = ExecOptions {
            health: self.storage.health_recorder(),
            timeout_ms: GIT_TIMEOUT_MS,
            max_buffer: READ_COMMAND_BYTES,
            stdin: Some(paths.join("\0").into_bytes()),
            env: Some(env),
            ..ExecOptions::default()
        };
        let stdout = match exec_file(&self.git, &args, &options).await {
            Ok(output) => output.stdout,
            Err(ExecError::Exited { code: Some(1), .. }) => String::new(),
            Err(ExecError::Exited { message, .. } | ExecError::Spawn { message }) => {
                return Err(format!("git check-ignore failed: {message}"));
            }
            Err(ExecError::MaxBuffer) => return Err("git check-ignore printed too much".into()),
            Err(ExecError::Killed) => return Err("git check-ignore timed out".into()),
        };
        Ok(stdout
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_string)
            .collect())
    }

    async fn keep_plans(
        &self,
        repo: &str,
        dir: &str,
        saved: &mut Vec<(String, String)>,
    ) -> Result<Option<String>, String> {
        let mut paths = Vec::new();
        if fs::symlink_metadata(format!("{dir}/PLAN.md")).is_ok() {
            paths.push("PLAN.md".to_string());
        }
        for name in plan_archive_names(dir).map_err(|error| format!("docs/plan: {error}"))? {
            let Some(name) = name.to_str() else {
                return Ok(Some(
                    "worktree kept: docs/plan holds a name that is not UTF-8".into(),
                ));
            };
            paths.push(format!("docs/plan/{name}"));
        }
        if paths.is_empty() {
            return Ok(None);
        }
        let ignored = self.ignored(dir, &paths).await?;
        if ignored.contains("PLAN.md") {
            if let Err(why) = save_plan(dir) {
                return Ok(Some(format!("worktree kept: PLAN.md {why}")));
            }
            saved.push(("PLAN.md".into(), format!("{dir}.plan.md")));
        }
        let copies: Vec<String> = paths
            .into_iter()
            .filter(|path| path != "PLAN.md" && ignored.contains(path))
            .collect();
        if copies.is_empty() {
            return Ok(None);
        }
        for path in &copies {
            if !PLAN_ARCHIVE.is_match(&path["docs/plan/".len()..]) {
                return Ok(Some(format!("worktree kept: {path} is not a plan archive")));
            }
        }
        if self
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
            return Ok(Some(format!(
                "worktree kept: {} has no destination in bare repo",
                copies[0]
            )));
        }
        let there = self.ignored(repo, &copies).await?;
        if let Some(path) = copies.iter().find(|path| !there.contains(*path)) {
            return Ok(Some(format!(
                "worktree kept: {path} is not ignored in {repo}"
            )));
        }
        let target = format!("{repo}/docs/plan");
        fs::create_dir_all(&target).map_err(|error| format!("{target}: {error}"))?;
        let into = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY)
            .open(&target)
            .map_err(|error| format!("{target}: {error}"))?;
        let root = fs::canonicalize(repo).map_err(|error| format!("{repo}: {error}"))?;
        if !fd_path(&into)
            .map_err(|error| format!("{target}: {error}"))?
            .starts_with(root)
        {
            return Ok(Some(format!("worktree kept: {target} leaves the repo")));
        }
        for path in &copies {
            let name = &path["docs/plan/".len()..];
            if let Err(why) = copy_plan(&format!("{dir}/{path}"), &into, name, "the repo's") {
                return Ok(Some(format!("worktree kept: {path} {why}")));
            }
            saved.push((path.clone(), format!("{repo}/{path}")));
        }
        Ok(None)
    }

    pub(super) async fn remove_branch(
        &self,
        repo: &str,
        branch: &str,
        head: Option<&str>,
    ) -> (String, Option<String>) {
        let keep = |reason: &str| {
            let kept = format!("branch kept: {reason}");
            (kept.clone(), Some(kept))
        };
        let run = async {
            let _turn = git_turns::worktrees(repo).await;
            let current = self
                .git_at(
                    repo,
                    &[
                        "for-each-ref",
                        "--format=%(objectname)",
                        &format!("refs/heads/{branch}"),
                    ],
                    false,
                    GIT_TIMEOUT_MS,
                )
                .await?;
            let current = js_trim(&current).to_string();
            if current.is_empty() {
                return Ok((format!("branch {branch} gone"), None));
            }
            if Some(current.as_str()) != head {
                return Ok(keep("local commits after the PR head"));
            }
            self.git_at(repo, &["branch", "-D", branch], false, GIT_TIMEOUT_MS)
                .await?;
            Ok::<(String, Option<String>), String>((format!("branch {branch} deleted"), None))
        }
        .await;
        match run {
            Ok(done) => done,
            Err(error) => keep(&why(&error)),
        }
    }
}
