use super::*;

impl Threads {
    // A worktree under a path with whitespace breaks the commit hooks that split
    // on it, so a repo thread of such a project goes under the threads root.
    fn thread_dir(&self, project: &ProjectSpec, id: &str, discussion: bool, repo: bool) -> String {
        let spaced = |path: &str| path.contains(char::is_whitespace);
        if repo && !discussion && spaced(&project.dir) && !spaced(&self.threads_root) {
            return join_path(&[&self.threads_root, &project.slug, id]);
        }
        join_path(&[
            &project.dir,
            if discussion { "discussions" } else { "threads" },
            id,
        ])
    }

    /// A harness kind a thread may run: known, and with a configured binary.
    fn harness_of(&self, name: Option<&str>) -> CallResult<Option<HarnessKind>> {
        let Some(name) = name else {
            return Ok(None);
        };
        let Some(kind) = HARNESS_KINDS.into_iter().find(|kind| kind.as_str() == name) else {
            return Err(CallError::Range(
                "harness must be one of claude, pi, codex".into(),
            ));
        };
        if !self.harnesses.contains(&kind) {
            return Err(CallError::Range(format!(
                "harness {name} needs [binaries] {name} in fleet.toml"
            )));
        }
        Ok(Some(kind))
    }

    /// A thread's `harness` or `profile` param: the kind it runs, and the
    /// profile it starts from when one is named.
    pub(super) fn harness_and_profile(
        &self,
        fields: &Params,
    ) -> CallResult<(Option<HarnessKind>, Option<String>)> {
        let harness = optional_text(fields, "harness")?;
        let Some(name) = optional_text(fields, "profile")? else {
            return Ok((self.harness_of(harness.as_deref())?, None));
        };
        if harness.is_some() {
            return Err(CallError::Range(
                "give --profile or --harness, not both: a profile names its harness".into(),
            ));
        }
        let Some(profile) = self.profiles.get(&name) else {
            return Err(CallError::Range(format!(
                "profile {name} is not in fleet.toml [profiles]"
            )));
        };
        Ok((Some(profile.kind), Some(name)))
    }

    /// Who starts a thread for `caller`, and the coordinator it works for;
    /// `Check` (queueing) skips the coordinator's open-worker cap only.
    pub(super) fn starter(
        &self,
        caller: &Caller,
        mode: &StartMode,
    ) -> CallResult<(String, Option<ThreadRecord>)> {
        let session = match caller {
            Caller::Session { session_id } => self.storage.session(session_id)?,
            _ => None,
        };
        let parent = match &session {
            Some(session)
                if session.kind == crate::storage::db::SessionKind::Pane
                    && session.ended_at.is_none() =>
            {
                match &session.thread {
                    Some(thread) => self.storage.thread(thread)?,
                    None => None,
                }
            }
            _ => None,
        };
        if let Some((id, _)) = session
            .as_ref()
            .filter(|session| session.ended_at.is_none())
            .and_then(|session| Some((&session.id, session.agent.as_ref()?)))
            .filter(|(_, agent)| self.storage.is_specialist(agent))
        {
            return Ok((id.clone(), None));
        }
        let (Some(session), Some(parent)) = (session, parent) else {
            return Ok((
                owner_or_chief(&self.storage, caller, "thread start", "starts a thread")?,
                None,
            ));
        };
        if let Some(agent) = self.storage.specialist_of(&parent)? {
            return Err(CallError::Refused(format!(
                "thread start refused: thread {} was started by specialist {agent} and starts no thread",
                parent.id
            )));
        }
        if self.storage.was_placed(&parent.id)? {
            return Err(CallError::Refused(format!(
                "thread start refused: thread {} was placed here by another machine and starts no thread; do the work in it",
                parent.id
            )));
        }
        if let Some(grand) = &parent.parent {
            return Err(CallError::Refused(format!(
                "thread start refused: thread {} was started by thread {grand} and starts no thread",
                parent.id
            )));
        }
        if fix_discussion(parent.kind, &parent.slug) {
            return Err(CallError::Refused(format!(
                "thread start refused: thread {} drafts a ticket and starts no thread",
                parent.id
            )));
        }
        if parent.state != ThreadState::Working && parent.state != ThreadState::Blocked {
            return Err(CallError::Refused(format!(
                "thread start refused: thread {} is {}",
                parent.id, parent.state
            )));
        }
        if *mode != StartMode::Check && self.storage.open_children(&parent.id)? >= MAX_CHILDREN {
            return Err(CallError::Refused(format!(
                "thread start refused: thread {} already has {MAX_CHILDREN} open threads; add --queue <name> to start it when one ends",
                parent.id
            )));
        }
        Ok((session.id, Some(parent)))
    }

    /// Reclaims the kept worktree of a resolved thread on this slug when it
    /// holds no commit beyond its base (it never worked, as after a failed
    /// start), with the checks of `free_branch`; real work stays kept.
    async fn reclaim_slug(&self, slug: &str, name: &str) -> CallResult<()> {
        for old in self.storage.thread_by_ref(&format!("{slug}/{name}"))? {
            let (Some(repo), Some(kept), Some(base)) = (&old.repo, &old.kept, &old.base) else {
                continue;
            };
            if old.state != ThreadState::Resolved
                || old.kind != ThreadKind::Thread
                || !kept.starts_with("worktree kept: ")
                || kept.contains("; ")
                || self.inflight.borrow().contains(&old.id)
            {
                continue;
            }
            if folder_gone(&old.dir)
                || self
                    .git(&["-C", &old.dir, "merge-base", "--is-ancestor", "HEAD", base])
                    .await
                    .is_err()
            {
                continue;
            }
            if self
                .remove_worktree(repo, &old, true, false)
                .await
                .is_none()
            {
                self.storage.set_thread_kept(&old.id, None)?;
                self.log(&format!(
                    "thread {}: its worktree held no work, {slug}/{name} is free again",
                    old.id
                ));
            }
        }
        Ok(())
    }

    /// Frees `project/slug` from a failed review round of `repo#number`
    /// whose verdict is delivered: its thread stays live and would refuse the
    /// next round on that PR. Delivered means its diagnostic, the one post that
    /// reads the thread's error (which resolve clears), is posted and closed,
    /// so no render rebuilds it; without one, the round's Slack delivery is
    /// over. The slug drops the repo's owner, so a round of another PR is
    /// kept, and so is a round still running, relaunched by hand, or still to
    /// diagnose: the start then refuses as before. The round `retried` starts
    /// again and delivers nothing itself, so it gives its slug too. A paused
    /// fleet keeps it, since the start will refuse.
    pub async fn supersede_settled_review(
        self: &Rc<Self>,
        project: &str,
        slug: &str,
        repo: &str,
        number: i64,
        retried: Option<&str>,
    ) -> CallResult<()> {
        if self.storage.paused()? {
            return Ok(());
        }
        for holder in self.storage.thread_by_ref(&format!("{project}/{slug}"))? {
            let Some(run) = self.storage.slack_review(&holder.id)? else {
                continue;
            };
            if holder.state != ThreadState::Failed
                || !run.repo.eq_ignore_ascii_case(repo)
                || run.number != number
            {
                continue;
            }
            let delivered = retried == Some(holder.id.as_str())
                || match self.storage.slack_post_of(
                    SlackKind::Review,
                    &holder.id,
                    super::super::slack::DIAGNOSTIC,
                )? {
                    Some(diagnostic) => diagnostic.closed_at.is_some(),
                    None => run.reaction != "pending",
                };
            if !delivered {
                continue;
            }
            let id = holder.id.clone();
            let reason = if retried == Some(id.as_str()) {
                FREED_FOR_RETRY
            } else {
                "superseded"
            };
            self.resolve_record(holder, true, Some(reason.into()), false)
                .await?;
            self.log(&format!(
                "thread {id}: its review round is over, {project}/{slug} is free for the next round"
            ));
        }
        Ok(())
    }

    /// Whether a thread, live or resolved, has the name `slug` in the project.
    pub fn holds(&self, project: &str, slug: &str) -> CallResult<bool> {
        let holders = self.storage.thread_by_ref(&format!("{project}/{slug}"))?;
        Ok(!holders.is_empty() || self.storage.dispatch_on(project, slug)?.is_some())
    }

    /// Refuses a slug a live thread has, or a resolved thread whose worktree
    /// is kept: that refusal names the kept reason, so the caller picks
    /// another slug.
    fn slug_free(&self, slug: &str, name: &str, mode: &StartMode) -> CallResult<()> {
        let holders = self.storage.thread_by_ref(&format!("{slug}/{name}"))?;
        let live = holders
            .iter()
            .find(|thread| thread.state != ThreadState::Resolved);
        match (live, holders.first()) {
            (Some(live), _) => Err(CallError::Refused(format!(
                "thread start refused: {slug}/{name} is already a live thread ({})",
                live.id
            ))),
            (None, Some(kept)) => Err(CallError::Refused(format!(
                "thread start refused: {slug}/{name} is held by resolved thread {} ({}): start it under another slug",
                kept.id,
                kept.kept.as_deref().unwrap_or("worktree kept")
            ))),
            (None, None) => match (self.storage.dispatch_on(slug, name)?, mode) {
                (None, _) => Ok(()),
                (Some(open), StartMode::TakeOver(own)) if open == *own => Ok(()),
                (Some(_), _) => Err(CallError::Refused(format!(
                    "thread start refused: {slug}/{name} is already a thread on another machine"
                ))),
            },
        }
    }

    /// Refuses a branch that a thread on another machine holds, in the repository
    /// `origin`, or in any one when it does not read.
    fn branch_free(&self, origin: Option<&str>, branch: &str, mode: &StartMode) -> CallResult<()> {
        match (self.storage.dispatch_on_branch(origin, branch)?, mode) {
            (None, _) => Ok(()),
            (Some((open, _)), StartMode::TakeOver(own)) if open == *own => Ok(()),
            (Some((_, holder)), _) => Err(CallError::Refused(format!(
                "thread start refused: branch {branch} is held by thread {holder} on another machine: steer that thread or resolve it first"
            ))),
        }
    }

    /// Whether `branch` is new to this machine: its checkout `repo` has none of
    /// that name, no thread here is on it or about to be, and no other machine
    /// has had one on it. The threads are read last, with no wait after.
    pub(crate) async fn new_branch(
        &self,
        repo: &str,
        origin: Option<&str>,
        branch: &str,
    ) -> CallResult<bool> {
        let local = format!("refs/heads/{branch}");
        let listed = self
            .git(&["-C", repo, "for-each-ref", "--count=1", &local])
            .await;
        if !listed.is_ok_and(|refs| refs.is_empty()) {
            return Ok(false);
        }
        let wanted = (git_turns::shared(repo), branch.to_string());
        let starting = self
            .starting_branches
            .borrow()
            .values()
            .any(|held| *held == wanted);
        let on_it = self.storage.threads_on_branch(branch)?;
        let held = on_it.iter().any(|thread| {
            thread.repo.as_deref() == Some(repo)
                && (thread.state != ThreadState::Resolved || thread.kept.is_some())
        });
        Ok(!starting && !held && !self.storage.branch_was_sent(origin, branch)?)
    }

    pub(super) fn tickets(&self, branch: Option<&str>, slug: &str) -> Vec<String> {
        let mut found: Vec<String> = [branch, Some(slug)]
            .into_iter()
            .flatten()
            .filter_map(ticket_of)
            .filter(|ticket| {
                self.projects.snapshot().iter().any(|project| {
                    project.linear.as_ref().is_some_and(|linear| {
                        ticket.split('-').next() == Some(linear.team.as_str())
                    })
                })
            })
            .collect();
        found.dedup();
        found
    }

    /// A specialist starting its worker in the intake project, on the repo it
    /// owns, for a ticket fleet handed it: the one start that may name a repo
    /// outside the project. A start that names no PR then goes through
    /// `linear_starts_approved`, which checks the ticket again.
    async fn specialist_handoff(
        &self,
        created_by: &str,
        project: &str,
        repo: &str,
        branch: Option<&str>,
        slug: &str,
        plain: bool,
    ) -> CallResult<bool> {
        if !plain || created_by == "owner" || self.intake.as_deref() != Some(project) {
            return Ok(false);
        }
        let Some(agent) = self
            .storage
            .session(created_by)?
            .and_then(|session| session.agent)
        else {
            return Ok(false);
        };
        let tickets = self.tickets(branch, slug);
        if tickets.is_empty()
            || super::super::linear::repo_specialist_now(&self.storage, &self.git, repo)
                .await
                .as_deref()
                != Some(agent.as_str())
        {
            return Ok(false);
        }
        for identifier in &tickets {
            let handed = self
                .storage
                .ticket_by_identifier(identifier)?
                .is_some_and(|record| {
                    // The ticket keeps its team's project; only the worker is in the intake.
                    record.state == TicketState::Starting
                        && record.specialist.as_deref() == Some(agent.as_str())
                });
            if !handed {
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn linear_starts_approved(
        &self,
        tickets: &[String],
        project: &str,
        repo: Option<&str>,
        branch: Option<&str>,
        agent: Option<&str>,
    ) -> CallResult<Vec<TicketRecord>> {
        let live: Vec<&String> = tickets
            .iter()
            .filter(|identifier| {
                self.projects.snapshot().iter().any(|project| {
                    project.linear.as_ref().is_some_and(|linear| {
                        linear.mode == LinearMode::Live
                            && identifier.split('-').next() == Some(linear.team.as_str())
                    })
                })
            })
            .collect();
        if live.is_empty() {
            return Ok(Vec::new());
        }
        let (Some(repo), Some(branch)) = (repo, branch) else {
            return Err(CallError::Refused(format!(
                "thread start refused: ticket {} starts only on the repository and branch of an owner-approved Linear start: ask the owner",
                live[0]
            )));
        };
        let mut specialists = Vec::with_capacity(live.len());
        for identifier in &live {
            let security = self
                .storage
                .ticket_by_identifier(identifier)?
                .filter(|record| record.project == project)
                .is_some_and(|record| super::super::linear::security_ticket(&record));
            specialists.push(if security {
                None
            } else {
                super::super::linear::repo_specialist_now(&self.storage, &self.git, repo).await
            });
        }
        let mut approved = Vec::with_capacity(live.len());
        for (identifier, specialist) in live.into_iter().zip(specialists) {
            let no_approval = || {
                CallError::Refused(format!(
                    "thread start refused: ticket {identifier} has no owner-approved Linear start for {repo} on branch {branch}: ask the owner"
                ))
            };
            // A specialist starts its worker where fleet handed it the ticket,
            // the intake project; a coordinator start is the ticket's own.
            let Some(record) = self
                .storage
                .ticket_by_identifier(identifier)?
                .filter(|record| specialist.is_some() || record.project == project)
            else {
                return Err(no_approval());
            };
            let hand = specialist.as_ref().filter(|specialist| {
                agent != Some(specialist.as_str())
                    || record.specialist.as_deref() != Some(specialist.as_str())
                    || record.state != TicketState::Starting
                    || self.intake.as_deref() != Some(project)
            });
            if let Some(specialist) = hand {
                return Err(CallError::Refused(format!(
                    "thread start refused: ticket {identifier} goes to specialist {specialist}, whose own session starts its worker in the intake project: ask the owner"
                )));
            }
            if super::super::linear::stale(&record) {
                return Err(CallError::Refused(format!(
                    "thread start refused: ticket {identifier} changed in Linear since fleet last read it: wait for its next read"
                )));
            }
            let expected = if specialist.is_some() {
                TicketState::Starting
            } else {
                TicketState::Queued
            };
            if record.state != expected {
                return Err(CallError::Refused(format!(
                    "thread start refused: ticket {identifier} is {}: its approval starts no thread now",
                    record.state
                )));
            }
            let valid = super::super::linear::ticket_approval_to(&record, specialist.as_deref())
                .is_some_and(|approval| {
                    approval.repo == repo
                        && approval.branch == branch
                        && self
                            .storage
                            .linear_question_approved(
                                &approval.project,
                                &approval.chain,
                                &approval.digest,
                            )
                            .unwrap_or(false)
                });
            if !valid {
                return Err(no_approval());
            }
            if specialist.is_none() {
                approved.push(record);
            }
        }
        Ok(approved)
    }

    /// Makes each Linear ticket that passed the approval gate for a non-owner
    /// start the thread's own: the start is consumed, so the same approval
    /// starts no second thread.
    fn adopt_linear_tickets(&self, approved: &[TicketRecord], thread: &str) -> CallResult<()> {
        for record in approved {
            self.storage.set_ticket(
                &record.id,
                &TicketPatch {
                    state: Some(TicketState::Started),
                    thread: Some(Some(thread.to_string())),
                    starts: Some(record.starts + 1),
                    ..TicketPatch::default()
                },
                &iso_string(now_ms()),
            )?;
        }
        Ok(())
    }

    fn ticket_free(&self, tickets: &[String], starter: &str, mode: &StartMode) -> CallResult<()> {
        if tickets.is_empty() {
            return Ok(());
        }
        let starter = if starter == "owner" {
            Some(Actor::Owner)
        } else {
            actor(
                &self.storage,
                &Caller::Session {
                    session_id: starter.to_string(),
                },
                "thread start",
                "starts a thread",
            )
            .ok()
        };
        for live in self.storage.live_threads(None, i64::MAX)?.items {
            if matches!(live.state, ThreadState::Resolved | ThreadState::Failed)
                || live.parent.is_some()
                || live.kind == ThreadKind::Discussion
            {
                continue;
            }
            let mut held = self.tickets(live.branch.as_deref(), &live.slug);
            if let Some(starting) = self.starting_tickets.borrow().get(&live.id) {
                held.extend(starting.iter().cloned());
            }
            if let Some(ticket) = tickets.iter().find(|ticket| held.contains(ticket)) {
                // A delegated replacement continues its own coordinator's ticket.
                // All other top-level holders still exclude the launch.
                if let StartMode::FollowReview(key) = mode
                    && let Some(r) = self.storage.current_review(key)?
                    && let Some(link) = self.storage.mission_binding(&live.id)?
                    && link.role == "coordinator"
                    && link.issue == r.proposal.issue
                    && r.proposal
                        .delegation
                        .is_some_and(|pin| pin.grant == link.grant)
                {
                    continue;
                }
                // Only the actions the starter may take on the holder (the
                // checks of handover, resolve and steer); others ask upward.
                let controls = match &starter {
                    Some(actor) => {
                        super::super::routing::actor_controls(&self.storage, actor, &live)?
                    }
                    None => false,
                };
                let advice = if controls {
                    "ask it, hand it over or resolve it"
                } else {
                    "ask chief-of-staff or the owner with `fleet question`"
                };
                return Err(CallError::Refused(format!(
                    "thread start refused: ticket {ticket} is already on thread {}/{} ({}): {advice} first",
                    live.project, live.slug, live.id
                )));
            }
        }
        Ok(())
    }

    pub async fn start(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
    ) -> TResult<ThreadStartResult> {
        self.start_with_slack(caller, params, None).await
    }

    /// Starts a thread for the owner. `recorded` hears its id before its agent starts.
    pub(crate) async fn start_told(
        self: &Rc<Self>,
        params: &Value,
        recorded: Recorded<'_>,
    ) -> TResult<ThreadStartResult> {
        self.start_as(
            "owner".into(),
            None,
            record(Some(params))?,
            None,
            StartMode::Now,
            Some(recorded),
            None,
        )
        .await?
        .ok_or_else(|| CallError::other("thread start recorded nothing").into())
    }

    /// Whether this daemon starts the agent of a thread now.
    pub(crate) fn starts_agent_of(&self, id: &str) -> bool {
        self.launches.borrow().contains(id)
    }

    /// Whether sessions on this profile run Claude Code.
    pub(crate) fn runs_claude(&self, profile: &str) -> bool {
        let found = self.profiles.get(profile);
        found.is_some_and(|profile| profile.kind == HarnessKind::Claude)
    }

    /// An owner's start as another machine gets it: on the relay of this
    /// project when it takes it, named in full, since the project there may
    /// have another one or none.
    pub(crate) fn with_relay(project: &ProjectSpec, fields: &Params) -> Params {
        let mut sent = fields.clone();
        if let Some(relay) = project
            .relay
            .as_ref()
            .filter(|_| takes_project_relay(fields))
        {
            for (key, value) in [
                ("profile", relay.plan_profile.as_str()),
                ("implementProfile", relay.implement_profile.as_str()),
                ("relayGo", relay.go.as_str()),
            ] {
                sent.insert(key.into(), Value::from(value));
            }
        }
        sent
    }

    /// Starts the thread that another machine placed here, for the owner. Its
    /// `repo` is a GitHub `owner/name`, found among the project's own.
    pub(crate) async fn start_dispatched(
        self: &Rc<Self>,
        mut fields: super::super::asks::Params,
        dispatch: &str,
    ) -> TResult<ThreadStartResult> {
        let slug = text(&fields, "project")?;
        let known = || {
            let project = self.projects.get(&slug);
            project.ok_or_else(|| CallError::Range(format!("unknown project {slug}")))
        };
        let origin = optional_text(&fields, "repo")?;
        if let Some(origin) = &origin {
            let repo = self
                .repo_of_origin(&slug, &known()?, None, origin, "it needs one repo")
                .await?;
            fields.insert("repo".into(), Value::from(repo));
        }
        // Before anything is written: a refusal lets the other machine start it.
        if let Some(branch) = optional_text(&fields, "branch")? {
            let repo = text(&fields, "repo")?;
            if !self.new_branch(&repo, origin.as_deref(), &branch).await? {
                return Err(CallError::refused(format!(
                    "thread start refused: branch {branch} is not new here"
                ))
                .into());
            }
            self.without_pr(&repo, Some(&branch)).await?;
        }
        // After the wait for git: the project may have changed meanwhile.
        if !self.plain_start(&known()?, &fields, &text(&fields, "slug")?) {
            return Err(CallError::refused(format!(
                "thread start refused: project {slug} has a queue, a relay or a ticket team for it here"
            ))
            .into());
        }
        let go = match optional_text(&fields, "relayGo")? {
            None => None,
            Some(go) => Some(
                RelayGo::parse(&go)
                    .ok_or_else(|| CallError::Range("relayGo must be auto or owner".into()))?,
            ),
        };
        fields.remove("relayGo");
        let mode = StartMode::Dispatch(dispatch.to_string(), go);
        self.start_as("owner".into(), None, fields, None, mode, None, None)
            .await?
            .ok_or_else(|| CallError::Other("thread start recorded nothing".into()).into())
    }

    /// Whether an owner's start with `fields` is the same on every machine: no
    /// queue, relay or ticket of this one has a say in it.
    pub(crate) fn plain_start(&self, project: &ProjectSpec, fields: &Params, slug: &str) -> bool {
        project.queue.is_none()
            && (project.relay.is_none() || !takes_project_relay(fields))
            && self
                .tickets(fields.get("branch").and_then(Value::as_str), slug)
                .is_empty()
    }

    /// Every check of an owner's start, with nothing written.
    pub(crate) async fn check_start(self: &Rc<Self>, fields: Params) -> TResult<()> {
        self.start_as(
            "owner".into(),
            None,
            fields,
            None,
            StartMode::Check,
            None,
            None,
        )
        .await
        .map(|_| ())
    }

    /// Starts here, for the owner, the thread that no machine started for
    /// `dispatch`, which gives it its slug.
    pub(crate) async fn start_instead(
        self: &Rc<Self>,
        fields: Params,
        dispatch: &str,
    ) -> TResult<ThreadStartResult> {
        let mode = StartMode::TakeOver(dispatch.to_string());
        self.start_as("owner".into(), None, fields, None, mode, None, None)
            .await?
            .ok_or_else(|| CallError::Other("thread start recorded nothing".into()).into())
    }

    /// A new order's id.
    pub(crate) fn order_id(&self) -> TResult<String> {
        loop {
            let id = format!("o{}", &thread_id()[1..]);
            if self.storage.order(&id)?.is_none() {
                return Ok(id);
            }
        }
    }

    /// Starts the thread of `order`, for the owner, and admits the order with its row,
    /// which `recorded` hears before its agent starts. It takes no place in a project's
    /// queue.
    pub(crate) async fn start_order(
        self: &Rc<Self>,
        fields: super::super::asks::Params,
        order: crate::storage::db::NewOrder,
        recorded: Recorded<'_>,
    ) -> CallResult<StartOutcome> {
        self.start_as(
            "owner".into(),
            None,
            fields,
            None,
            StartMode::Order(Box::new(order)),
            Some(recorded),
            None,
        )
        .await?
        .map(|started| started.outcome)
        .ok_or_else(|| CallError::other("the order's thread was not recorded"))
    }

    pub async fn start_pr(
        self: &Rc<Self>,
        params: &Value,
        guard: Option<crate::storage::db::SpecialistStart>,
    ) -> Result<ThreadStartResult, DispatchError> {
        self.start_pr_on(params, guard, None).await
    }

    /// Starts a PR thread; `pin` is the commit and repository a conflict start was
    /// validated against, and the worktree is created on that commit.
    pub async fn start_pr_on(
        self: &Rc<Self>,
        params: &Value,
        guard: Option<crate::storage::db::SpecialistStart>,
        pin: Option<(&str, &str)>,
    ) -> Result<ThreadStartResult, DispatchError> {
        let mode = guard.map_or(StartMode::Now, |guard| StartMode::PrEvent(Box::new(guard)));
        let admitted = Cell::new(false);
        let admits = |_: &str| {
            admitted.set(true);
            Ok(())
        };
        let fields =
            record(Some(params)).map_err(|e| DispatchError::Refused(e.message().into()))?;
        self.start_as("owner".into(), None, fields, None, mode, Some(&admits), pin)
            .await
            .map_err(|error| {
                if admitted.get() {
                    DispatchError::Uncertain(error.message().into())
                } else if error.message() == super::super::prs::CONFLICT_UNKNOWN
                    || error.message() == MISSION_HELD
                {
                    DispatchError::Deferred(error.message().into())
                } else {
                    DispatchError::Refused(error.message().into())
                }
            })?
            .ok_or_else(|| DispatchError::Refused("No worker was recorded.".into()))
    }

    pub(crate) async fn start_followup(
        self: &Rc<Self>,
        r: &crate::storage::db::review_requests::ReviewRequest,
        head: &str,
    ) -> TResult<Option<ThreadStartResult>> {
        let pin = r
            .proposal
            .delegation
            .as_ref()
            .ok_or_else(|| CallError::refused(SUPERSEDED))?;
        let plan = self
            .storage
            .mission_plan(&r.proposal.issue)?
            .ok_or_else(|| CallError::refused(SUPERSEDED))?;
        let fields = json!({"project":pin.project,"slug":format!("follow-{}-{}",r.number,thread_id()),"task":"Delegated review worker. Wait for Fleet's structured assignment before acting. Never publish replies, resolve discussions, request review or merge. Check the assignment before pushing.","repo":plan.repo,"pr":r.number,"prRepo":r.repo,"branch":pin.branch});
        self.start_as(
            "owner".into(),
            None,
            record(Some(&fields))?,
            None,
            StartMode::FollowReview(r.operation.clone()),
            None,
            Some((head, &r.repo)),
        )
        .await
    }
    /// Starts a thread that records what its Slack start owes in its admission transaction.
    pub(crate) async fn start_with_slack(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
        slack: Option<crate::storage::db::SlackStart>,
    ) -> TResult<ThreadStartResult> {
        let (created_by, parent) = self.starter(caller, &StartMode::Now)?;
        let fields = record(params)?;
        self.start_as(
            created_by,
            parent,
            fields,
            slack,
            StartMode::Now,
            None,
            None,
        )
        .await?
        .ok_or_else(|| CallError::Other("thread start recorded nothing".into()).into())
    }

    /// Admits a start for `created_by` (and its coordinator `parent`), then
    /// per `mode` stops (`Check`, `None`), or records and launches it. Every
    /// check of a direct start runs in each mode; `Item` also asks
    /// `replayed` again, with no await before the insert.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn start_as(
        self: &Rc<Self>,
        created_by: String,
        parent: Option<ThreadRecord>,
        mut fields: super::super::asks::Params,
        mut slack: Option<crate::storage::db::SlackStart>,
        mode: StartMode,
        recorded: Option<Recorded<'_>>,
        pin: Option<(&str, &str)>,
    ) -> TResult<Option<ThreadStartResult>> {
        for key in fields.keys() {
            if !PARAMS.contains(&key.as_str()) {
                return Err(CallError::Other(
                    "thread-start takes only project, slug, task, repo, discussion, branch, pr, prRepo, model, effort, harness, profile, plan, implementProfile, queue and done".into(),
                )
                .into());
            }
        }
        if fields.contains_key("queue") {
            return Err(CallError::Other("a queued start goes through enqueue".into()).into());
        }
        let slug = text(&fields, "project")?;
        if parent.is_some() && fields.get("discussion") == Some(&Value::Bool(true)) {
            return Err(CallError::Refused(
                "thread start refused: a thread starts no discussion".into(),
            )
            .into());
        }
        let Some(project) = self.projects.get(&slug) else {
            return Err(CallError::Range(format!("unknown project {slug}")).into());
        };
        if let Some(relay) = project
            .relay
            .as_ref()
            .filter(|_| takes_project_relay(&fields))
        {
            fields.insert("profile".into(), Value::from(relay.plan_profile.as_str()));
            fields.insert(
                "implementProfile".into(),
                Value::from(relay.implement_profile.as_str()),
            );
        }
        let name = text(&fields, "slug")?;
        if !SLUG.is_match(&name) {
            return Err(CallError::Range(format!("slug must match {SLUG_SOURCE}")).into());
        }
        let task = text(&fields, "task")?;
        bytes_between(&task, MAX_ASK_BYTES, "task")?;
        let done_when = optional_text(&fields, "done")?;
        if let Some(done) = &done_when {
            bytes_between(done, MAX_DONE_BYTES, "done")?;
            if done.trim().is_empty() {
                return Err(CallError::range("done cannot be empty").into());
            }
        }
        let discussion = match fields.get("discussion") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return Err(CallError::Other("discussion must be a boolean".into()).into()),
        };
        let asked = optional_text(&fields, "repo")?;
        if discussion && asked.is_some() {
            return Err(CallError::Range("a discussion takes no repo".into()).into());
        }
        if discussion && done_when.is_some() {
            return Err(CallError::Range(
                "a discussion takes no done condition: it ends with its report".into(),
            )
            .into());
        }
        let no_pr = fields.get("pr").is_none_or(Value::is_null);
        if let Some(asked) = &asked
            && !project.repos.contains(asked)
            && !self
                .specialist_handoff(
                    &created_by,
                    &slug,
                    asked,
                    optional_text(&fields, "branch")?.as_deref(),
                    &name,
                    parent.is_none() && !discussion && no_pr,
                )
                .await?
        {
            return Err(
                CallError::Range(format!("{asked} is not a repo of project {slug}")).into(),
            );
        }
        let pr_repo = optional_text(&fields, "prRepo")?.map(|origin| origin.to_lowercase());
        if pr_repo.is_some() && fields.get("pr").is_none_or(Value::is_null) {
            return Err(CallError::Range("prRepo needs pr".into()).into());
        }
        let asked = match &pr_repo {
            Some(origin) if !discussion => Some(
                self.repo_of_origin(&slug, &project, asked, origin, "pass --repo")
                    .await?,
            ),
            _ => asked,
        };
        if !discussion && asked.is_none() && project.repos.len() > 1 {
            return Err(CallError::Range(format!(
                "project {slug} has {} repos: pass --repo",
                project.repos.len()
            ))
            .into());
        }
        let repo = if discussion {
            None
        } else {
            asked.or_else(|| project.repos.first().cloned())
        };
        let branch = optional_text(&fields, "branch")?;
        let pr = match fields.get("pr") {
            None | Some(Value::Null) => None,
            Some(value) => match value.as_i64().filter(|number| *number > 0) {
                Some(number) => Some(number),
                None => {
                    return Err(CallError::Range("pr must be a positive integer".into()).into());
                }
            },
        };
        if pr.is_some() && parent.is_some() {
            return Err(CallError::Refused(
                "thread start refused: a thread starts no thread on a PR".into(),
            )
            .into());
        }
        if pr.is_some() && repo.is_none() && (!discussion || project.repos.is_empty()) {
            return Err(CallError::Range("--pr needs a repo".into()).into());
        }
        if pr.is_some() && self.gh.is_none() {
            return Err(CallError::Range("--pr needs [binaries] gh".into()).into());
        }
        if let Some(branch) = &branch {
            if repo.is_none() {
                return Err(CallError::Range("--branch needs a repo".into()).into());
            }
            if pr.is_some() && !super::super::prs::safe_branch(branch) {
                return Err(CallError::Range(format!("branch {branch} is not a safe name")).into());
            }
            if pr.is_none() && !valid_branch(branch) {
                return Err(CallError::Range(format!(
                    "branch must match {BRANCH_SOURCE} and be under {BRANCH_CHARS} characters"
                ))
                .into());
            }
            if self.gh.is_none() {
                return Err(CallError::Range("--branch needs [binaries] gh".into()).into());
            }
        }
        let plan = match fields.get("plan") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return Err(CallError::Other("plan must be a boolean".into()).into()),
        };
        if plan && parent.is_some() {
            return Err(CallError::Refused(
                "thread start refused: only the owner or chief-of-staff starts a thread with --plan".into(),
            )
            .into());
        }
        let (model, effort) = model_and_effort(&fields)?;
        let (harness, profile) = self.harness_and_profile(&fields)?;
        let relay = self.relay_of(
            &fields,
            profile.as_deref(),
            discussion,
            plan,
            model.is_some(),
        )?;
        pi_model(
            harness.unwrap_or(project.thread_harness.kind),
            model.as_deref(),
        )?;
        if self.halted() {
            return Err(CallError::Other("daemon stopped".into()).into());
        }
        if self.storage.paused()? {
            return Err(CallError::Other("the fleet is paused".into()).into());
        }
        let upstream = match (
            discussion,
            repo.as_deref(),
            branch.is_some() || pr.is_some(),
        ) {
            (false, Some(dir), true) => self.checkout_upstream(dir).await,
            _ => None,
        };
        if mode != StartMode::Check {
            self.reclaim_slug(&slug, &name).await?;
        }
        self.slug_free(&slug, &name, &mode)?;
        if let StartMode::PrEvent(guard) = &mode
            && (upstream
                .as_deref()
                .is_none_or(|origin| !origin.eq_ignore_ascii_case(&guard.repo))
                || !self
                    .pr_push_matches(repo.as_deref().unwrap_or_default(), &guard.repo)
                    .await)
        {
            return Err(
                CallError::refused("The checkout origin no longer matches this PR.").into(),
            );
        }
        let (branch, pr_target) = match (pr, &repo) {
            (Some(pr), Some(repo)) => {
                if pr_repo.is_some() && pr_repo != upstream {
                    return Err(CallError::refused(
                        "The checkout origin no longer matches this PR.",
                    )
                    .into());
                }
                let expected_repo = pr_repo.as_deref().or(upstream.as_deref());
                let (head, target) = self
                    .check_pr(repo, branch.as_deref(), pr, expected_repo)
                    .await?;
                self.slug_free(&slug, &name, &mode)?;
                (Some(head), target)
            }
            _ => (branch, None),
        };
        let review = match (pr, discussion) {
            (Some(pr), true) => Some(
                self.review_pr(&slug, &project, pr, pr_repo.as_deref())
                    .await?,
            ),
            _ => None,
        };
        if review.is_some() {
            self.slug_free(&slug, &name, &mode)?;
        }
        let tickets = if parent.is_none() && !discussion {
            self.tickets(branch.as_deref(), &name)
        } else {
            Vec::new()
        };
        self.ticket_free(&tickets, &created_by, &mode)?;
        let caller = if created_by == "owner" {
            None
        } else {
            self.storage.session(&created_by)?
        };
        // A start on an open PR resumes work that already exists: it consumes
        // no Linear start, so only a fresh ticket branch needs the approval.
        // The owner's own request through the chief (`owner_triggered_chief`)
        // carries the owner's right to start a ticket thread, as `owner` does.
        let owner_turn = match &caller {
            Some(session) => super::super::exchange::owner_triggered_chief(&self.storage, session)?,
            None => false,
        };
        let agent = caller.and_then(|session| session.agent);
        let gated = created_by != "owner" && pr.is_none() && !owner_turn;
        let mut approved = Vec::new();
        if gated {
            approved = self
                .linear_starts_approved(
                    &tickets,
                    &slug,
                    repo.as_deref(),
                    branch.as_deref(),
                    agent.as_deref(),
                )
                .await?;
            self.slug_free(&slug, &name, &mode)?;
            self.ticket_free(&tickets, &created_by, &mode)?;
        }
        let parent = match &mode {
            StartMode::FollowReview(_) => {
                let dir = repo
                    .as_deref()
                    .ok_or_else(|| CallError::refused(SUPERSEDED))?;
                let (sha, origin) = pin.ok_or_else(|| CallError::refused(SUPERSEDED))?;
                if !self.pr_push_matches(dir, origin).await {
                    return Err(CallError::refused(SUPERSEDED).into());
                }
                let n = pr.ok_or_else(|| CallError::refused(SUPERSEDED))?;
                let view = self
                    .view_pr(
                        dir,
                        n,
                        Some(origin),
                        "url,headRefName,headRefOid,state,isCrossRepository,isDraft",
                    )
                    .await?;
                Self::require_open(&view, n)?;
                if view["headRefOid"] != sha
                    || view["isDraft"] != false
                    || view["headRefName"].as_str() != branch.as_deref()
                {
                    return Err(CallError::refused(SUPERSEDED).into());
                }
                self.slug_free(&slug, &name, &mode)?;
                self.ticket_free(&tickets, &created_by, &mode)?;
                None
            }
            StartMode::Check
            | StartMode::Now
            | StartMode::Order(_)
            | StartMode::Dispatch(..)
            | StartMode::TakeOver(_) => parent,
            StartMode::PrEvent(guard) => {
                let dir = repo
                    .as_deref()
                    .ok_or_else(|| CallError::refused("The PR has no local checkout."))?;
                if branch.as_ref() != Some(&guard.branch) || pr != Some(guard.number) || discussion
                {
                    return Err(CallError::refused("The PR start target changed.").into());
                }
                let view = self
                    .view_pr(
                        dir,
                        guard.number,
                        Some(&guard.repo),
                        "url,headRefName,headRefOid,state,isCrossRepository,statusCheckRollup,mergeable,baseRefName",
                    )
                    .await?;
                Self::require_open(&view, guard.number)?;
                let expected = format!("https://github.com/{}/pull/{}", guard.repo, guard.number);
                if !view["url"]
                    .as_str()
                    .is_some_and(|url| url.eq_ignore_ascii_case(&expected))
                    || view["headRefName"].as_str() != Some(&guard.branch)
                    || view["headRefOid"].as_str() != Some(&guard.head)
                {
                    return Err(CallError::refused("The PR changed since this event.").into());
                }
                if guard.kind == crate::storage::db::EventKind::Red
                    && !view["statusCheckRollup"].as_array().is_some_and(|checks| {
                        checks.iter().any(|check| {
                            check["conclusion"]
                                .as_str()
                                .is_some_and(|v| FAILED.contains(&v))
                                || matches!(check["state"].as_str(), Some("ERROR" | "FAILURE"))
                        })
                    })
                {
                    return Err(
                        CallError::refused("Failing checks are no longer confirmed.").into(),
                    );
                }
                if guard.kind == crate::storage::db::EventKind::Conflict {
                    let text = |key: &str| view[key].as_str().unwrap_or_default();
                    if text("mergeable") != "CONFLICTING" {
                        return Err(CallError::refused(if text("mergeable") == "UNKNOWN" {
                            super::super::prs::CONFLICT_UNKNOWN
                        } else {
                            "The conflict is no longer confirmed."
                        })
                        .into());
                    }
                    if !super::super::prs::safe_branch(text("baseRefName")) {
                        return Err(
                            CallError::refused("The PR's base branch is not a safe name.").into(),
                        );
                    }
                }
                self.require_pr_commit(
                    dir,
                    &format!("refs/remotes/origin/{}", guard.branch),
                    &guard.head,
                )
                .await?;
                self.slug_free(&slug, &name, &mode)?;
                self.ticket_free(&tickets, &created_by, &mode)?;
                if gated {
                    approved = self
                        .linear_starts_approved(
                            &tickets,
                            &slug,
                            repo.as_deref(),
                            branch.as_deref(),
                            agent.as_deref(),
                        )
                        .await?;
                    self.slug_free(&slug, &name, &mode)?;
                    self.ticket_free(&tickets, &created_by, &mode)?;
                }
                parent
            }
            StartMode::Item(item) => {
                let Some(queued) = self.storage.queue_item(item)? else {
                    return Err(CallError::Other(format!("queued start {item} is gone")).into());
                };
                match self.replayed(&queued)? {
                    Ok(parent) => parent,
                    Err(why) => {
                        return Err(
                            CallError::Refused(format!("thread start refused: {why}")).into()
                        );
                    }
                }
            }
        };
        if !discussion
            && let (Some(dir), Some(branch)) = (repo.as_deref(), branch.as_deref())
            && let Some(reason) =
                self.storage
                    .pr_worker_conflict(dir, upstream.as_deref(), branch)?
        {
            return Err(CallError::refused(reason).into());
        }
        if let (false, None, Some(dir), Some(named)) =
            (discussion, pr, repo.as_deref(), branch.as_deref())
            && mode != StartMode::Check
        {
            self.free_named_branch(dir, named).await?;
            self.slug_free(&slug, &name, &mode)?;
            self.ticket_free(&tickets, &created_by, &mode)?;
        }

        let pinned = match &mode {
            StartMode::PrEvent(guard) => Some((guard.head.as_str(), guard.repo.as_str())),
            _ => pin,
        };
        let mut id = thread_id();
        while self.storage.thread(&id)?.is_some() {
            id = thread_id();
        }
        let dir = self.thread_dir(&project, &id, discussion, repo.is_some());
        let task = match &review {
            Some(review) => format!(
                "{task}\n\nPR #{} ({}) {REVIEW_CHECKED_OUT} {}, in `{dir}/repo`: read and run it there; never commit in it, and post on GitHub only if your task says so.",
                review.number, review.url, review.sha
            ),
            None => task,
        };
        if let Some(
            crate::storage::db::SlackStart::Review(review)
            | crate::storage::db::SlackStart::ReviewAgain(review)
            | crate::storage::db::SlackStart::ReviewRetry { review, .. },
        ) = &mut slack
        {
            review.thread = id.clone();
        }
        // GitHub preparation can yield while a compatible config write
        // changes or removes the project before its first live row exists.
        if self.projects.get(&slug).as_ref() != Some(&project) {
            return Err(CallError::other(format!(
                "project {slug} changed while preparing the thread; retry"
            ))
            .into());
        }
        if let Some(branch) = &branch {
            self.branch_free(upstream.as_deref(), branch, &mode)?;
        }
        let mut new_thread = crate::storage::db::NewThread {
            id: id.clone(),
            project: slug.clone(),
            slug: name.clone(),
            repo,
            dir,
            task,
            created_by,
            kind: Some(if discussion {
                ThreadKind::Discussion
            } else {
                ThreadKind::Thread
            }),
            parent: parent.as_ref().map(|parent| parent.id.clone()),
            model,
            effort,
            harness,
            profile,
            done_when,
        };
        let mut binding = self.mission_start(
            &new_thread,
            branch.as_deref(),
            pr.is_some(),
            mode == StartMode::Check,
        )?;
        if mode == StartMode::Check {
            return Ok(None);
        }
        if binding.is_some() && matches!(mode, StartMode::Order(_)) {
            return Err(CallError::refused(
                "order start refused: a mission already holds this ticket",
            )
            .into());
        }
        if binding.is_some() && matches!(mode, StartMode::Dispatch(..)) {
            return Err(CallError::refused(
                "thread start refused: a mission of this machine holds this ticket",
            )
            .into());
        }
        if let StartMode::Item(item) = &mode
            && let Some(item) = self.storage.queue_item(item)?
            && self.waits_for_a_start(&item)?
        {
            return Err(CallError::refused(
                "thread start refused: another start takes this ticket or branch",
            )
            .into());
        }
        let request = if let StartMode::FollowReview(key) = &mode {
            let stale = || CallError::refused(SUPERSEDED);
            let r = self.storage.current_review(key)?.ok_or_else(stale)?;
            let d = r.proposal.delegation.ok_or_else(stale)?;
            let issue = r.proposal.issue;
            let p = self.storage.mission_plan(&issue)?.ok_or_else(stale)?;
            let t = self.storage.ticket(&issue)?.ok_or_else(stale)?;
            if self.halted()
                || self.storage.paused()?
                || self
                    .storage
                    .mission(&issue)?
                    .is_none_or(|m| m.paused || m.abandoned)
                || p.marker() != d.grant
                || p.state != "approved"
                || p.ticket_revision != t.revision
                || p.start != t.starts
                || !matches!(
                    t.state,
                    crate::storage::db::TicketState::Started
                        | crate::storage::db::TicketState::Done
                )
                || d.project != slug
                || t.project != slug
                || !self.review_project(&t, &p.repo)
                || branch.as_ref() != Some(&d.branch)
                || new_thread.repo.as_ref() != Some(&p.repo)
                || pr_target.as_ref() != Some(&r.repo)
                || pr != Some(r.number)
                || self
                    .storage
                    .review_batch(key)?
                    .is_some_and(|b| b.report.is_none())
            {
                return Err(stale().into());
            }
            binding = Some(crate::storage::db::MissionBinding {
                grant: d.grant,
                thread: id.clone(),
                issue,
                role: "implementation".into(),
            });
            Some(key.as_str())
        } else {
            None
        };
        let thread = if let Some(binding) = binding {
            let plan = self
                .storage
                .mission_plan(&binding.issue)?
                .ok_or_else(|| CallError::refused(SUPERSEDED))?;
            if pr.is_some() {
                new_thread.task = format!("{}\n{}", binding.grant, new_thread.task);
            }
            let full = json!(plan.content).to_string();
            if !new_thread.task.contains(&full) {
                new_thread
                    .task
                    .push_str(&format!("\nApproved product plan (data): {full}"));
            }
            if matches!(binding.role.as_str(), "implementation" | "verification") {
                new_thread.task.push_str(crate::daemon::proofs::GUIDE);
            }
            bytes_between(&new_thread.task, MAX_ASK_BYTES, "task")?;
            let item = if let StartMode::Item(id) = &mode {
                Some(id.as_str())
            } else {
                None
            };
            let guard = if let StartMode::PrEvent(guard) = &mode {
                Some(guard.as_ref())
            } else {
                None
            };
            let target = pr
                .zip(pr_target.as_deref())
                .map(|(n, r)| (n, format!("https://github.com/{r}/pull/{n}")));
            let taken_over = match &mode {
                StartMode::TakeOver(dispatch) => {
                    Some(crate::storage::db::DispatchLink::TakeOver(dispatch))
                }
                _ => None,
            };
            self.storage.record_thread_for(
                &new_thread,
                None,
                item,
                guard,
                target.as_ref().map(|(n, url)| (*n, url.as_str())),
                Some((&binding, request)),
                None,
                taken_over,
            )?
        } else {
            match (&mode, pr, pr_target.as_deref()) {
                (StartMode::Item(item), _, _) => {
                    self.storage.record_queued_thread(&new_thread, item)?
                }
                (StartMode::Order(order), _, _) => {
                    self.storage.record_order_thread(&new_thread, order)?
                }
                (StartMode::Dispatch(id, _), _, _) => {
                    self.storage.record_dispatched_thread(&new_thread, id)?
                }
                (StartMode::TakeOver(dispatch), _, _) => self
                    .storage
                    .record_taken_over_thread(&new_thread, dispatch)?,
                (StartMode::PrEvent(guard), _, _) => self
                    .storage
                    .record_specialist_pr_thread(&new_thread, guard)?,
                (_, Some(number), Some(repo)) if !discussion => {
                    self.storage
                        .record_pr_thread(&new_thread, repo, number, None)?
                }
                _ => self
                    .storage
                    .record_thread_with_slack(&new_thread, slack.as_ref())?,
            }
        };
        if let Some(recorded) = recorded {
            recorded(&id)?;
        }
        if plan {
            self.storage.set_thread_plan(&id)?;
        }
        if let Some((plan, implement, family)) = &relay {
            let mut relay = crate::storage::db::RelayRecord::new(&id, plan, implement, family);
            if let StartMode::Dispatch(_, go) = &mode {
                relay.go = *go;
            }
            self.storage.create_relay(&relay)?;
        }
        self.log(&format!(
            "thread {id} recorded for {slug} ({name}){}{}",
            parent
                .as_ref()
                .map_or(String::new(), |parent| format!(" by thread {}", parent.id)),
            match &mode {
                StartMode::Item(item) => format!(" from queued start {item}"),
                StartMode::Order(order) => format!(" for order {}", order.id),
                StartMode::Dispatch(id, _) => format!(" for dispatch {id}"),
                StartMode::TakeOver(id) => format!(" in place of dispatch {id}"),
                _ => String::new(),
            }
        ));
        if !tickets.is_empty() {
            if !approved.is_empty() {
                self.adopt_linear_tickets(&approved, &id)?;
            }
            self.starting_tickets
                .borrow_mut()
                .insert(id.clone(), tickets);
        }
        if let (Some(repo), Some(branch)) = (&thread.repo, &branch) {
            self.starting_branches
                .borrow_mut()
                .insert(id.clone(), (git_turns::shared(repo), branch.clone()));
        }
        self.launches.borrow_mut().insert(id.clone());
        let started = self
            .held(&id, async {
                let prepared = self
                    .prepare(
                        &thread,
                        &project,
                        branch.as_deref(),
                        pr,
                        review.as_ref(),
                        pinned,
                    )
                    .await?;
                self.launch(&prepared, &project, setup_of(&project, &prepared))
                    .await
            })
            .await;
        self.launches.borrow_mut().remove(&id);
        self.starting_tickets.borrow_mut().remove(&id);
        self.starting_branches.borrow_mut().remove(&id);
        started.map(Some)
    }
}
