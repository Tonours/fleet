use super::*;

impl Threads {
    fn make_parent(thread: &ThreadRecord) -> CallResult<()> {
        if std::path::Path::new(&thread.dir).exists() {
            return Err(CallError::Other(format!(
                "the thread folder exists: {}",
                thread.dir
            )));
        }
        let parent = dirname(&thread.dir);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)
            .map_err(|error| CallError::Other(errno::fs_message(&error, "mkdir", &parent)))
    }

    async fn base_of(&self, repo: &str) -> CallResult<String> {
        let base = match self
            .git(&[
                "-C",
                repo,
                "symbolic-ref",
                "--quiet",
                "--short",
                "refs/remotes/origin/HEAD",
            ])
            .await
        {
            Ok(base) => js_trim(&base).to_string(),
            Err(error) => {
                return Err(CallError::Other(format!(
                    "cannot find the default branch of {repo}: {}; run git remote set-head origin --auto",
                    short(&error)
                )));
            }
        };
        if !base.starts_with("origin/") || base == "origin/" {
            return Err(CallError::Other(format!(
                "cannot find the default branch of {repo}: origin/HEAD points at {base}"
            )));
        }
        Ok(base)
    }

    /// Refuses a named branch that already has a PR.
    pub(super) async fn without_pr(&self, repo: &str, branch: Option<&str>) -> CallResult<()> {
        let (Some(branch), Some(gh)) = (branch, &self.gh) else {
            return Ok(());
        };
        let args = [
            "pr", "list", "--head", branch, "--state", "all", "--json", "number", "--limit", "1",
        ];
        let listed = self.gh_read(gh, &args, repo).await;
        match listed.and_then(|output| first_pr_number(&output)) {
            Err(error) => Err(CallError::Other(format!(
                "cannot read the PRs of branch {branch}: {}",
                short(&error)
            ))),
            Ok(Some(number)) => Err(CallError::Other(format!(
                "branch {branch} already has PR #{number}"
            ))),
            Ok(None) => Ok(()),
        }
    }

    /// Reads the branch `name` of origin, as it is now or later. Git refuses the
    /// write when a fetch outside Fleet moved the ref first, so it tries again.
    /// Once `hurried`, one fetch is enough for all who wait.
    async fn fetch_branch(
        &self,
        repo: &str,
        name: &str,
        hurried: impl Fn() -> bool,
    ) -> Result<String, String> {
        let refspec = format!("+refs/heads/{name}:refs/remotes/origin/{name}");
        let args = ["-C", repo, "fetch", "--quiet", "origin", &refspec];
        git_turns::fetch(repo, name, hurried, async || {
            let mut fetched = self.git(&args).await;
            for _ in 0..2 {
                match &fetched {
                    Err(error) if error.contains("cannot lock ref") => {
                        fetched = self.git(&args).await;
                    }
                    _ => break,
                }
            }
            fetched
        })
        .await
    }

    /// Where a named branch that is not here starts from, when a thread on
    /// another machine worked on it: what that thread pushed, if anything.
    async fn pushed_elsewhere(&self, repo: &str, branch: &str) -> CallResult<Option<String>> {
        let origin = self.checkout_upstream(repo).await;
        if !self.storage.branch_was_sent(origin.as_deref(), branch)? {
            return Ok(None);
        }
        match self.fetch_branch(repo, branch, || self.halted()).await {
            Ok(_) => Ok(Some(format!("origin/{branch}"))),
            Err(error) if error.contains("couldn't find remote ref") => Ok(None),
            Err(error) => Err(CallError::Other(format!(
                "cannot read {branch}, which a thread on another machine worked on: {}",
                short(&error)
            ))),
        }
    }

    /// Runs a git command that changes the worktrees of `repo`.
    async fn git_worktrees(&self, repo: &str, args: &[&str]) -> Result<String, String> {
        let _turn = git_turns::worktrees(repo).await;
        self.git(&[&["-C", repo][..], args].concat()).await
    }

    async fn place(
        &self,
        thread: &ThreadRecord,
        project: &ProjectSpec,
        branch: Option<&str>,
        placed: &mut Option<(String, String)>,
        created: &mut bool,
    ) -> CallResult<()> {
        let fs_error = |error: &std::io::Error, path: &str| {
            CallError::Other(errno::fs_message(error, "mkdir", path))
        };
        Self::make_parent(thread)?;
        if thread.kind == ThreadKind::Discussion {
            let reports = dirname(&report_path(&project.dir, &thread.id, &thread.slug));
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&reports)
                .map_err(|error| fs_error(&error, &reports))?;
        }
        let Some(repo) = &thread.repo else {
            self.handoff_of(&Placed::from(thread), project)?;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&thread.dir)
                .map_err(|error| fs_error(&error, &thread.dir))?;
            return Ok(());
        };
        let base = self.base_of(repo).await?;
        let named = branch.is_some();
        let new = branch.map_or_else(
            || format!("fleet/{}-{}", thread.id, thread.slug),
            str::to_string,
        );
        let mut with_branch = Placed::from(thread);
        with_branch.branch = Some(new.clone());
        with_branch.base = Some(base.clone());
        self.handoff_of(&with_branch, project)?;
        let name = &base["origin/".len()..];
        // Both ask GitHub and neither needs the other. A refusal still waits for the
        // fetch: killing git there can leave a lock that blocks every later fetch.
        let (free, fetched) = tokio::join!(
            self.without_pr(repo, branch),
            self.fetch_branch(repo, name, || self.halted())
        );
        let branch = new;
        if let Err(error) = &fetched {
            self.log(&format!(
                "thread {}: cannot fetch {base}, starting from the local ref: {}",
                thread.id,
                short(error)
            ));
        }
        free?;
        // The project's memory and its state may have grown meanwhile.
        self.handoff_of(&with_branch, project)?;
        *placed = Some((branch.clone(), base.clone()));
        let resumed = named && self.local_branch(repo, &branch).await;
        let added = if resumed {
            self.log(&format!(
                "thread {}: resuming the existing branch {branch}",
                thread.id
            ));
            self.git_worktrees(repo, &["worktree", "add", &thread.dir, &branch])
                .await
        } else {
            let pushed = if named {
                self.pushed_elsewhere(repo, &branch).await?
            } else {
                None
            };
            *created = pushed.is_none();
            self.git_worktrees(
                repo,
                &[
                    "worktree",
                    "add",
                    "--no-track",
                    "-b",
                    &branch,
                    &thread.dir,
                    pushed.as_deref().unwrap_or(&base),
                ],
            )
            .await
        };
        if let Err(error) = added {
            return Err(CallError::Other(format!(
                "cannot create the worktree: {}",
                short(&error)
            )));
        }
        Ok(())
    }

    pub(super) async fn view_pr(
        &self,
        repo: &str,
        pr: i64,
        origin: Option<&str>,
        fields: &str,
    ) -> CallResult<Value> {
        let Some(gh) = &self.gh else {
            return Err(CallError::Other("a PR thread needs gh".into()));
        };
        let selector = match origin {
            Some(origin) => format!("https://github.com/{origin}/pull/{pr}"),
            None => pr.to_string(),
        };
        self.gh_read(gh, &["pr", "view", &selector, "--json", fields], repo)
            .await
            .and_then(|output| serde_json::from_str::<Value>(&output).map_err(|e| e.to_string()))
            .map_err(|error| CallError::Other(format!("cannot read PR #{pr}: {}", short(&error))))
    }

    pub(super) fn require_open(viewed: &Value, pr: i64) -> CallResult<()> {
        if viewed["state"].as_str() != Some("OPEN") {
            return Err(CallError::Other(format!("PR #{pr} is not open")));
        }
        if viewed["isCrossRepository"].as_bool() != Some(false) {
            return Err(CallError::Other(format!("PR #{pr} comes from a fork")));
        }
        Ok(())
    }

    pub(super) async fn review_pr(
        &self,
        slug: &str,
        project: &ProjectSpec,
        pr: i64,
        origin: Option<&str>,
    ) -> CallResult<Review> {
        let repo = match origin {
            Some(origin) => {
                self.repo_of_origin(
                    slug,
                    project,
                    None,
                    origin,
                    "a discussion cannot choose between them",
                )
                .await?
            }
            None if project.repos.len() == 1 => project.repos[0].clone(),
            None => {
                return Err(CallError::Range(format!(
                    "--pr {pr} needs a PR URL in a project with several repos"
                )));
            }
        };
        let viewed = self
            .view_pr(&repo, pr, origin, "state,isCrossRepository,headRefOid,url")
            .await?;
        Self::require_open(&viewed, pr)?;
        let text = |key: &str| viewed[key].as_str().map(str::to_string);
        let (Some(sha), Some(url)) = (text("headRefOid"), text("url")) else {
            return Err(CallError::Other(format!(
                "cannot read PR #{pr}: no head or url"
            )));
        };
        Ok(Review {
            repo,
            number: pr,
            url,
            sha,
        })
    }

    pub(super) async fn check_pr(
        &self,
        repo: &str,
        asked: Option<&str>,
        pr: i64,
        origin: Option<&str>,
    ) -> CallResult<(String, Option<String>)> {
        let viewed = self
            .view_pr(repo, pr, origin, "headRefName,state,isCrossRepository,url")
            .await?;
        let head = viewed["headRefName"].as_str().unwrap_or_default();
        if let Some(asked) = asked
            && head != asked
        {
            return Err(CallError::Other(format!(
                "PR #{pr} is not on branch {asked}"
            )));
        }
        if !super::super::prs::safe_branch(head) {
            return Err(CallError::Other(format!(
                "PR #{pr} is on branch {head}, not a safe name"
            )));
        }
        let branch = head;
        Self::require_open(&viewed, pr)?;
        let observed = viewed["url"].as_str();
        let target = if let Some(origin) = origin {
            let expected = format!("https://github.com/{origin}/pull/{pr}");
            if !observed.is_some_and(|url| url.eq_ignore_ascii_case(&expected)) {
                return Err(CallError::refused(format!(
                    "GitHub did not confirm the requested PR {expected}."
                )));
            }
            Some(origin.to_owned())
        } else if let Some((number, Some(repo))) = observed.and_then(pr_ref) {
            if number != pr {
                return Err(CallError::refused(format!(
                    "GitHub returned PR #{number} for requested PR #{pr}."
                )));
            }
            Some(repo)
        } else {
            None
        };
        self.fetch_branch(repo, branch, || false)
            .await
            .map_err(|error| {
                CallError::Other(format!("cannot fetch {branch}: {}", short(&error)))
            })?;
        self.free_branch(repo, branch).await?;
        let local = format!("refs/heads/{branch}");
        if self
            .git(&["-C", repo, "rev-parse", "--verify", "--quiet", &local])
            .await
            .is_ok()
            && self
                .git(&[
                    "-C",
                    repo,
                    "merge-base",
                    "--is-ancestor",
                    &local,
                    &format!("refs/remotes/origin/{branch}"),
                ])
                .await
                .is_err()
        {
            return Err(CallError::Other(format!(
                "local branch {branch} has commits that are not on origin"
            )));
        }
        Ok((branch.to_string(), target))
    }

    async fn place_on_pr(
        &self,
        thread: &ThreadRecord,
        project: &ProjectSpec,
        branch: &str,
        pinned: Option<(&str, &str)>,
        placed: &mut Option<(String, String)>,
    ) -> CallResult<()> {
        let Some(repo) = &thread.repo else {
            return Err(CallError::Other("a PR thread needs a repo".into()));
        };
        Self::make_parent(thread)?;
        let base = self.base_of(repo).await?;
        *placed = Some((branch.to_string(), base.clone()));
        let mut with_branch = Placed::from(thread);
        with_branch.branch = Some(branch.to_string());
        with_branch.base = Some(base);
        self.handoff_of(&with_branch, project)?;
        let upstream = format!("origin/{branch}");
        if let Some((head, _)) = pinned {
            self.require_pr_commit(repo, &format!("refs/remotes/{upstream}"), head)
                .await?;
        }
        self.git_worktrees(
            repo,
            &[
                "worktree",
                "add",
                if pinned.is_some() {
                    "--no-track"
                } else {
                    "--track"
                },
                "-B",
                branch,
                &thread.dir,
                pinned.map_or(upstream.as_str(), |(head, _)| head),
            ],
        )
        .await
        .map_err(|error| {
            CallError::Other(format!("cannot create the worktree: {}", short(&error)))
        })?;
        if let Some((head, pr_repo)) = pinned {
            self.git(&[
                "-C",
                &thread.dir,
                "branch",
                "--set-upstream-to",
                &upstream,
                branch,
            ])
            .await
            .map_err(|error| {
                CallError::Other(format!("cannot track {upstream}: {}", short(&error)))
            })?;
            if !self.pr_push_matches(&thread.dir, pr_repo).await
                || self.checkout_upstream(&thread.dir).await.as_deref()
                    != Some(&pr_repo.to_lowercase())
            {
                return Err(CallError::refused(
                    "The worktree origin no longer matches this PR.",
                ));
            }
            self.require_pr_commit(&thread.dir, "HEAD", head).await?;
            self.require_pr_commit(repo, &format!("refs/remotes/{upstream}"), head)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn pr_push_matches(&self, dir: &str, repo: &str) -> bool {
        let Ok(urls) = self
            .git(&["-C", dir, "remote", "get-url", "--push", "--all", "origin"])
            .await
        else {
            return false;
        };
        !urls.trim().is_empty()
            && urls.lines().all(|url| {
                GITHUB_ORIGIN
                    .captures(url.trim())
                    .is_some_and(|m| m[1].eq_ignore_ascii_case(repo))
            })
    }

    pub(super) async fn checkout_upstream(&self, dir: &str) -> Option<String> {
        let url = self
            .git(&["-C", dir, "remote", "get-url", "origin"])
            .await
            .ok()?;
        GITHUB_ORIGIN
            .captures(url.trim())
            .map(|capture| capture[1].to_lowercase())
    }

    pub(super) async fn require_pr_commit(
        &self,
        dir: &str,
        reference: &str,
        expected: &str,
    ) -> CallResult<()> {
        let commit = self
            .git(&["-C", dir, "rev-parse", "--verify", reference])
            .await
            .map_err(|error| {
                CallError::Other(format!("cannot verify {reference}: {}", short(&error)))
            })?;
        if js_trim(&commit) != expected {
            return Err(CallError::refused(
                "The local PR branch changed since the GitHub head was verified.",
            ));
        }
        Ok(())
    }

    async fn checkout_review(&self, thread: &ThreadRecord, review: &Review) -> CallResult<()> {
        let clone = format!("{}/repo", thread.dir);
        let number = review.number;
        let run = async {
            let origin = self
                .git(&["-C", &review.repo, "remote", "get-url", "origin"])
                .await?;
            let origin = js_trim(&origin);
            self.git(&[
                "clone",
                "--quiet",
                "--shared",
                "--no-checkout",
                &review.repo,
                &clone,
            ])
            .await?;
            self.git(&["-C", &clone, "remote", "set-url", "origin", origin])
                .await?;
            self.git(&[
                "-C", &clone, "remote", "set-url", "--push", "origin", NO_PUSH,
            ])
            .await?;
            self.git(&["-C", &clone, "config", REVIEW_KEY, &thread.id])
                .await?;
            self.git(&[
                "-C",
                &clone,
                "fetch",
                "--quiet",
                "origin",
                &format!("pull/{number}/head"),
            ])
            .await?;
            let fetched = self.git(&["-C", &clone, "rev-parse", "FETCH_HEAD"]).await?;
            if js_trim(&fetched) != review.sha {
                return Err(format!(
                    "the PR moved to {} after it was read: start the discussion again",
                    js_trim(&fetched)
                ));
            }
            self.git(&[
                "-C",
                &clone,
                "-c",
                "advice.detachedHead=false",
                "checkout",
                "--quiet",
                "--detach",
                &review.sha,
            ])
            .await
        }
        .await;
        if let Err(error) = run {
            let kept = if worktree::holds_mount(&clone).await {
                format!(" ({clone} is kept: something is mounted in it)")
            } else {
                let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(clone)).await;
                String::new()
            };
            return Err(CallError::Other(format!(
                "cannot check out PR #{number}{kept}: {}",
                short(&error)
            )));
        }
        Ok(())
    }

    async fn free_branch(&self, repo: &str, branch: &str) -> CallResult<()> {
        let listed = self
            .git(&["-C", repo, "worktree", "list", "--porcelain"])
            .await
            .map_err(|error| {
                CallError::Other(format!("cannot list the worktrees: {}", short(&error)))
            })?;
        let wanted = format!("branch refs/heads/{branch}");
        let mut at = None;
        for block in listed.split("\n\n") {
            let mut lines = block.lines();
            let path = lines.next().and_then(|line| line.strip_prefix("worktree "));
            if lines.any(|line| line == wanted) {
                at = path.map(str::to_string);
            }
        }
        let Some(at) = at else {
            return Ok(());
        };
        let same = |left: &str, right: &str| match (fs::canonicalize(left), fs::canonicalize(right))
        {
            (Ok(left), Ok(right)) => left == right,
            _ => left == right,
        };
        let holder = self
            .storage
            .live_threads(None, i64::MAX)?
            .items
            .into_iter()
            .find(|live| live.state != ThreadState::Resolved && same(&live.dir, &at));
        let busy = || match &holder {
            Some(live) => CallError::Other(format!(
                "branch {branch} is checked out by thread {}/{} ({}) at {at}: resolve that thread first",
                live.project, live.slug, live.id
            )),
            None if same(&at, repo) => CallError::Other(format!(
                "branch {branch} is checked out at {at} (the repo's own checkout): switch it to another branch first"
            )),
            None => CallError::Other(format!(
                "branch {branch} is checked out at {at} (not a fleet thread): finish or remove that worktree first"
            )),
        };
        if same(&at, repo) {
            return Err(busy());
        }
        let Some(old) = self
            .storage
            .threads_on_branch(branch)?
            .into_iter()
            .find(|old| {
                old.state == ThreadState::Resolved
                    && !self.inflight.borrow().contains(&old.id)
                    && same(&old.dir, &at)
            })
        else {
            return Err(busy());
        };
        if let Some(kept) = self.remove_worktree(repo, &old, true, false).await {
            if old.kept.is_some() {
                self.storage.set_thread_kept(&old.id, Some(&kept))?;
            }
            return Err(CallError::Other(format!(
                "branch {branch} is checked out at {at}, {kept}"
            )));
        }
        self.storage.set_thread_kept(&old.id, None)?;
        self.log(&format!(
            "thread {}: worktree {at} handed to a new thread on {branch}",
            old.id
        ));
        Ok(())
    }

    async fn local_branch(&self, repo: &str, branch: &str) -> bool {
        self.git(&[
            "-C",
            repo,
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .await
        .is_ok()
    }

    /// Frees an existing local `--branch` before its thread is recorded: a
    /// resolved thread's worktree on it is reclaimed, any other checkout of
    /// it refuses the start.
    pub(super) async fn free_named_branch(&self, repo: &str, branch: &str) -> CallResult<()> {
        if !self.local_branch(repo, branch).await {
            return Ok(());
        }
        self.free_branch(repo, branch)
            .await
            .map_err(|error| match error {
                CallError::Other(message) => {
                    CallError::Other(format!("{message}, or start with another --branch"))
                }
                error => error,
            })
    }

    /// Undoes what a start that failed before its folder was ready made: the
    /// worktree in its new folder, and the branch it created with `-b` while
    /// that branch still points at its base. Git refuses to remove a dirty
    /// worktree or delete a checked-out branch, so nothing older goes.
    async fn roll_back(
        &self,
        thread: &ThreadRecord,
        placed: Option<&(String, String)>,
        created: bool,
    ) {
        let Some(repo) = &thread.repo else {
            return;
        };
        let _turn = git_turns::worktrees(repo).await;
        if fs::symlink_metadata(format!("{}/.git", thread.dir)).is_ok_and(|meta| meta.is_file()) {
            let removed = if worktree::holds_mount(&thread.dir).await {
                Err(format!("something is mounted in {}", thread.dir))
            } else {
                self.git_at(
                    repo,
                    &["worktree", "remove", &thread.dir],
                    false,
                    GIT_TIMEOUT_MS,
                )
                .await
            };
            if let Err(error) = removed {
                self.log(&format!(
                    "thread {}: cannot remove the worktree of a failed start: {}",
                    thread.id,
                    short(&error)
                ));
            }
        }
        let Some((branch, base)) = placed.filter(|_| created) else {
            return;
        };
        let tip = |name: String| async move {
            self.git_at(
                repo,
                &["rev-parse", "--verify", "--quiet", &name],
                false,
                GIT_TIMEOUT_MS,
            )
            .await
            .ok()
            .map(|sha| sha.trim().to_string())
        };
        let head = tip(format!("refs/heads/{branch}^{{commit}}")).await;
        if head.is_none() || head != tip(format!("{base}^{{commit}}")).await {
            return;
        }
        match self
            .git_at(repo, &["branch", "-D", branch], false, GIT_TIMEOUT_MS)
            .await
        {
            Ok(_) => self.log(&format!(
                "thread {}: deleted the branch {branch} of a failed start",
                thread.id
            )),
            Err(error) => self.log(&format!(
                "thread {}: cannot delete the branch {branch} of a failed start: {}",
                thread.id,
                short(&error)
            )),
        }
    }

    pub(super) async fn prepare(
        &self,
        thread: &ThreadRecord,
        project: &ProjectSpec,
        branch: Option<&str>,
        pr: Option<i64>,
        review: Option<&Review>,
        pinned: Option<(&str, &str)>,
    ) -> TResult<ThreadRecord> {
        let mut placed: Option<(String, String)> = None;
        let mut created = false;
        let result = match (branch, pr) {
            (Some(branch), Some(_)) => {
                self.place_on_pr(thread, project, branch, pinned, &mut placed)
                    .await
            }
            _ => {
                self.place(thread, project, branch, &mut placed, &mut created)
                    .await
            }
        };
        let result = match (result, review) {
            (Ok(()), Some(review)) => self.checkout_review(thread, review).await,
            (result, _) => result,
        };
        if let Err(error) = result {
            if is_storage(&error) {
                return Err(error.into());
            }
            self.roll_back(thread, placed.as_ref(), created).await;
            return Err(self.fail(&thread.id, &short(error.message())));
        }
        if placed.is_some() {
            self.seed_env(thread, &project.worktree).await;
        }
        Ok(self.storage.prepare_thread(
            &thread.id,
            placed
                .as_ref()
                .map(|(branch, base)| (branch.as_str(), base.as_str())),
        )?)
    }
}
