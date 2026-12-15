use super::*;

enum BreakerEvent {
    Clear(String),
    Hold(String),
    Trip(String),
}

impl Threads {
    pub(super) fn forget(&self, id: &str) -> CallResult<()> {
        self.idle.borrow_mut().remove(id);
        self.forget_ask(id)?;
        self.sized.borrow_mut().remove(id);
        self.turned.borrow_mut().remove(id);
        self.failed_logs.borrow_mut().remove(id);
        self.relay_failures.borrow_mut().remove(id);
        for seen in [
            &self.awake,
            &self.rotate_logs,
            &self.resolve_logs,
            &self.pr_errors,
            &self.last_errors,
            &self.wake_logs,
        ] {
            seen.borrow_mut().remove(id);
        }
        self.rotate_logs.borrow_mut().remove(&fresh_key(id));
        self.breaker_logs.borrow_mut().remove(id);
        self.restful.borrow_mut().remove(id);
        self.question_changes.borrow_mut().remove(id);
        Ok(())
    }

    /// The asked-note map and the session row move together.
    pub(super) fn remember_ask(&self, id: &str, ask: Asked) -> CallResult<()> {
        self.storage
            .set_handoff_ask(&ask.session, &iso_string(ask.asked_at), ask.tokens)?;
        self.asked.borrow_mut().insert(id.to_string(), ask);
        Ok(())
    }

    pub(super) fn question_changed(&self, id: &str) {
        *self
            .question_changes
            .borrow_mut()
            .entry(id.to_string())
            .or_default() += 1;
    }

    pub(super) fn question_generation(&self, id: &str) -> u64 {
        self.question_changes.borrow().get(id).copied().unwrap_or(0)
    }

    pub(super) fn forget_ask(&self, id: &str) -> CallResult<()> {
        let removed = self.asked.borrow_mut().remove(id);
        if let Some(ask) = removed {
            self.storage.clear_handoff_ask(&ask.session)?;
        }
        Ok(())
    }

    pub(super) fn report_of(&self, thread: &ThreadRecord) -> String {
        let project_dir = self.projects.get(&thread.project).map_or_else(
            || discussion_project(&thread.dir),
            |project| project.dir.clone(),
        );
        report_path(&project_dir, &thread.id, &thread.slug)
    }

    fn lessons_of(
        &self,
        thread: &ThreadRecord,
        open: bool,
        no_report: bool,
    ) -> CallResult<Lessons> {
        let sessions = self.storage.thread_sessions(&thread.id)?;
        let Some(last) = sessions.last() else {
            return Ok(Lessons {
                part: "no session".into(),
                items: Vec::new(),
                session: None,
            });
        };
        let path = self.report_of(thread);
        let report = match read_report(&path) {
            Ok(report) => report,
            Err(error) => {
                return Ok(Lessons {
                    part: format!("report unreadable: {}", short(&error)),
                    items: Vec::new(),
                    session: None,
                });
            }
        };
        let Some(report) = report else {
            if open && !no_report {
                return Err(CallError::Other(format!(
                    "thread {} has no report at {path}; write it, or pass --no-report",
                    thread.id
                )));
            }
            return Ok(Lessons {
                part: "no report".into(),
                items: Vec::new(),
                session: None,
            });
        };
        Ok(Lessons {
            part: format!("report reports/{}", basename(&path)),
            items: remember_items(&report),
            session: Some(last.id.clone()),
        })
    }

    fn propose(&self, thread: &ThreadRecord, lessons: &Lessons) -> CallResult<String> {
        let Some(session) = &lessons.session else {
            return Ok(lessons.part.clone());
        };
        let mut proposed = 0;
        let mut skipped = lessons.items.len().saturating_sub(REMEMBER_ITEMS);
        for item in lessons.items.iter().take(REMEMBER_ITEMS) {
            match (self.remember)(session, &thread.id, &thread.project, item) {
                Ok(()) => proposed += 1,
                Err(CallError::Range(_)) => skipped += 1,
                Err(error) => return Err(error),
            }
        }
        let left = if skipped > 0 {
            format!("; {skipped} skipped")
        } else {
            String::new()
        };
        Ok(format!(
            "{}; {proposed} memory changes proposed{left}",
            lessons.part
        ))
    }

    pub(super) async fn resolve_step(
        self: &Rc<Self>,
        id: &str,
        resolution: ThreadResolution,
        head: Option<&str>,
        no_report: bool,
        discard: bool,
    ) -> CallResult<Option<(ThreadRecord, Option<String>)>> {
        if self.halted() {
            return Err(CallError::Other("daemon stopped".into()));
        }
        let Some(thread) = self.storage.thread(id)? else {
            return Ok(None);
        };
        if (thread.state == ThreadState::Starting && !self.storage.mission_draining(id)?)
            || (thread.state == ThreadState::Resolved && thread.kept.is_none())
        {
            return Ok(None);
        }
        let retry = thread.state == ThreadState::Resolved;
        let session = self.open_session(&thread)?;
        let lessons = if thread.kind == ThreadKind::Discussion {
            Some(self.lessons_of(&thread, session.is_some(), no_report)?)
        } else {
            None
        };
        let mut pane_stopped = true;
        if let Some(session) = &session {
            if self.is_foreign_session(session) {
                let owner = session.runtime.as_deref().unwrap_or("unknown");
                let reason = format!("cannot close its session: owned by runtime {owner}");
                let line = format!("thread {id}: cannot resolve: {reason}");
                self.once(&self.resolve_logs, id, &line, &line);
                return Err(CallError::Other(reason));
            }
            let result = if thread.repo.is_some() {
                self.panes.end_for_cleanup(session.id.clone()).await
            } else {
                self.panes.end(session.id.clone()).await.map(|_| true)
            };
            match result {
                Ok(stopped) => pane_stopped = stopped,
                Err(error) if is_storage(&error) => return Err(error),
                Err(error) => {
                    let reason = format!("cannot close its session: {}", short(error.message()));
                    let line = format!("thread {id}: cannot resolve: {reason}");
                    self.once(&self.resolve_logs, id, &line, &line);
                    return Err(CallError::Other(reason));
                }
            }
        }
        if thread.state == ThreadState::Starting && !self.storage.cancel_mission_launch(id)? {
            return Ok(None);
        }
        let jobs = self.jobs.borrow().clone();
        if let Some(jobs) = jobs {
            jobs.kill_thread(id).await;
        }
        let cause = if retry {
            thread.resolution.unwrap_or(resolution)
        } else {
            resolution
        };
        let merged = if retry {
            thread.resolved_head.clone()
        } else {
            head.map(str::to_string)
        };
        let mut kept: Vec<String> = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        let report = match &lessons {
            Some(lessons) => Some(self.propose(&thread, lessons)?),
            None => None,
        };
        match &thread.repo {
            None => {
                if thread.kind == ThreadKind::Discussion
                    && let Some(part) = self.remove_review(&thread).await
                {
                    if part.starts_with(REVIEW_KEPT) {
                        kept.push(part.clone());
                    }
                    parts.push(part);
                }
                parts.push("folder kept".into());
                if let Some(report) = &report {
                    parts.push(report.clone());
                }
            }
            Some(repo) => {
                let left = if pane_stopped {
                    self.remove_worktree(repo, &thread, false, discard).await
                } else {
                    Some("worktree kept: cannot confirm the pane stopped".into())
                };
                if let Some(left) = left {
                    kept.push(left.clone());
                    parts.push(left);
                } else {
                    parts.push("worktree removed".into());
                    if let (Some(branch), ThreadResolution::Merged) = (&thread.branch, cause) {
                        let (part, left) =
                            self.remove_branch(repo, branch, merged.as_deref()).await;
                        parts.push(part);
                        if let Some(left) = left {
                            kept.push(left);
                        }
                    } else if thread.branch.is_some() {
                        parts.push("branch kept".into());
                    }
                }
            }
        }
        let left = if kept.is_empty() {
            None
        } else {
            Some(kept.join("; "))
        };
        let done = if retry {
            self.storage.set_thread_kept(id, left.as_deref())?
        } else {
            self.storage.resolve_thread(
                id,
                &Resolved {
                    resolution: cause,
                    head: if cause == ThreadResolution::Merged {
                        merged
                    } else {
                        None
                    },
                    kept: left,
                },
            )?
        };
        let Some(done) = done else {
            return Ok(None);
        };
        self.forget(id)?;
        let by = match cause {
            ThreadResolution::Owner => "by the owner".to_string(),
            ThreadResolution::Done => "by itself".to_string(),
            other => format!(
                "PR #{} {other}",
                thread
                    .pr
                    .as_ref()
                    .map_or("?".to_string(), |pr| pr.number.to_string())
            ),
        };
        self.log(&format!(
            "thread {id} {}: {by}; {}",
            if retry { "cleaned" } else { "resolved" },
            parts.join("; ")
        ));
        Ok(Some((done, report)))
    }

    pub(super) async fn read_pr(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        branch: &str,
        gh: &str,
    ) -> CallResult<()> {
        let current = self
            .storage
            .thread(&thread.id)?
            .unwrap_or_else(|| thread.clone());
        let open = self.open_session(&current)?;
        let awake_now = match &open {
            None => false,
            Some(_) if current.state == ThreadState::Sleeping => false,
            Some(open) => !self
                .storage
                .pending_wakes(&thread.id)?
                .iter()
                .any(|wake| wake.session_id.as_deref() == Some(open.id.as_str())),
        };
        let cwd = if thread.repo.is_some() && !std::path::Path::new(&thread.dir).exists() {
            thread.repo.clone().unwrap_or_default()
        } else {
            thread.dir.clone()
        };
        let read_at = iso_string(now_ms());
        let target = self.storage.thread_pr_target(&thread.id)?;
        let fields = if awake_now { PR_FIELDS } else { WAKE_FIELDS };
        let answer = match target {
            Some(url) => self
                .gh_read(
                    gh,
                    &[
                        "pr",
                        "view",
                        &url,
                        "--json",
                        &format!("{fields},headRefName"),
                    ],
                    &cwd,
                )
                .await
                .and_then(|output| {
                    let value: Value = serde_json::from_str(&output).map_err(|e| e.to_string())?;
                    let mut issues = Issues(Vec::new());
                    let pr = parse_pr(&mut issues, "", &value);
                    if !issues.0.is_empty() {
                        return Err(format!("unexpected gh output: {}", prettify(&issues)));
                    }
                    let pr = pr.ok_or_else(|| "missing assigned PR".to_string())?;
                    if pr
                        .status_check_rollup
                        .iter()
                        .flatten()
                        .any(|check| !check.has_observation())
                    {
                        return Err("assigned PR contains a check without an observed state".into());
                    }
                    if !pr.is_cross_repository
                        && pr.url.eq_ignore_ascii_case(&url)
                        && pr_ref(&url).is_some_and(|(number, _)| number == pr.number)
                        && value["headRefName"].as_str() == Some(branch)
                    {
                        Ok(Some(pr))
                    } else {
                        Err("assigned PR identity or branch changed".into())
                    }
                }),
            None => self
                .gh_read(
                    gh,
                    &[
                        "pr", "list", "--head", branch, "--state", "all", "--json", fields,
                        "--limit", "100",
                    ],
                    &cwd,
                )
                .await
                .and_then(|output| thread_pr(&output)),
        };
        let found = match answer {
            Ok(found) => found,
            Err(error) => {
                self.storage.mark_ci_unobserved(&thread.id, &read_at)?;
                let text = short(&error);
                self.once(
                    &self.pr_errors,
                    &thread.id,
                    &text,
                    &format!("thread {}: cannot read its PR: {text}", thread.id),
                );
                return Ok(());
            }
        };
        self.pr_errors.borrow_mut().remove(&thread.id);
        if self.storage.thread(&thread.id)?.is_some_and(|stored| {
            stored.state == ThreadState::Resolved
                || stored.state != current.state
                || stored.session_id != current.session_id
        }) {
            return Ok(());
        }
        use crate::storage::db::CiChecks;
        let observed = found.as_ref().and_then(|pr| {
            let (number, repo) = pr_ref(&pr.url)?;
            let repo = repo?;
            if number != pr.number
                || !matches!(pr.head_ref_oid.len(), 40 | 64)
                || !pr.head_ref_oid.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return None;
            }
            let checks = if !failed_where(pr, |why| why != "CANCELLED").is_empty() {
                CiChecks::Failed
            } else if waiting_of(pr).as_deref() == Some("checks running") {
                CiChecks::Running
            } else if pr.status_check_rollup.as_ref().is_some_and(|checks| {
                !checks.is_empty()
                    && checks.iter().all(|c| {
                        c.state.as_deref() == Some("SUCCESS")
                            || matches!(
                                c.conclusion.as_deref(),
                                Some("SUCCESS" | "NEUTRAL" | "SKIPPED")
                            )
                    })
            }) {
                CiChecks::Passed
            } else {
                CiChecks::Unknown
            };
            let successes: Vec<_> = pr
                .status_check_rollup
                .iter()
                .flatten()
                .filter(|check| {
                    check.state.as_deref() == Some("SUCCESS")
                        || check.conclusion.as_deref() == Some("SUCCESS")
                })
                .filter_map(|check| {
                    let name = check.name.as_ref().or(check.context.as_ref())?;
                    if name.trim().is_empty() || name.len() > 256 {
                        return None;
                    }
                    let completed = match &check.completed_at {
                        Some(value) => Some(parse_ms(value)?),
                        None => None,
                    };
                    Some((crate::board::render::clean(name), completed))
                })
                .collect();
            Some((
                format!("{repo}#{number}"),
                pr.head_ref_oid.as_str(),
                checks,
                crate::storage::db::CiResults {
                    terminal: pr.state != PrState::Open,
                    checks: successes,
                },
            ))
        });
        let pr = self.storage.snapshot(true, || -> CallResult<_> {
            match observed {
                Some((key, head, checks, successes)) => self
                    .storage
                    .observe_ci_results(&thread.id, &key, head, checks, &read_at, &successes)?,
                None if found.as_ref().is_some_and(|pr| pr.state != PrState::Open) => self
                    .storage
                    .observe_ci(&thread.id, "", "", CiChecks::Unknown, &read_at)?,
                None => self.storage.mark_ci_unobserved(&thread.id, &read_at)?,
            }
            let pr = found.as_ref().map(|found| ThreadPr {
                number: found.number,
                url: found.url.clone(),
                state: found.state,
                waiting: if found.is_draft.is_none()
                    && thread.pr.as_ref().map(|pr| pr.number) == Some(found.number)
                    && thread
                        .pr
                        .as_ref()
                        .is_some_and(|pr| pr.waiting.as_deref() == Some("draft"))
                    && waiting_of(found).as_deref() == Some("awaiting review")
                {
                    Some("draft".to_string())
                } else {
                    waiting_of(found)
                },
            });
            if thread.pr != pr {
                self.storage.set_thread_pr(&thread.id, pr.as_ref())?;
            }
            let same_pr =
                thread.pr.as_ref().map(|pr| pr.number) == found.as_ref().map(|f| f.number);
            self.storage.set_thread_ready(
                &thread.id,
                ready_head(
                    found.as_ref(),
                    if same_pr {
                        current.pr_ready.as_deref()
                    } else {
                        None
                    },
                )
                .as_deref(),
            )?;
            Ok(pr)
        })?;
        if let Some(pr) = &pr
            && (thread.pr.as_ref().map(|old| old.number) != Some(pr.number)
                || thread.pr.as_ref().map(|old| old.state) != Some(pr.state))
        {
            self.log(&format!(
                "thread {}: PR #{} {}",
                thread.id, pr.number, pr.state
            ));
        }
        let Some(found) = found else {
            return Ok(());
        };
        if found.state != PrState::Open {
            let cause = if found.state == PrState::Merged {
                ThreadResolution::Merged
            } else {
                ThreadResolution::Closed
            };
            if let Err(error) = self
                .resolve_step(&thread.id, cause, Some(&found.head_ref_oid), false, false)
                .await
                && is_storage(&error)
            {
                return Err(error);
            }
            return Ok(());
        }
        if awake_now {
            return self.fall_asleep(thread, branch, &found).await;
        }
        let head = format!(":{}", found.head_ref_oid);
        self.storage.snapshot(true, || -> CallResult<()> {
            for stale in self.storage.pending_wakes(&thread.id)? {
                if matches!(
                    stale.rule,
                    WakeRuleName::ChecksFailed | WakeRuleName::ChecksPassed
                ) && !stale.key.ends_with(&head)
                {
                    self.storage.drop_wake(&stale.key)?;
                }
            }
            Ok(())
        })?;
        if let Some(project) = self.projects.get(&current.project) {
            let mut trusted_reviews = HashSet::new();
            if !review_wake_candidates(&found, current.slept_at.as_deref(), &project).is_empty() {
                trusted_reviews = self.review_trust(gh, &cwd, &found, &thread.id).await;
            }
            let mut events = Vec::new();
            self.storage.snapshot(true, || -> CallResult<()> {
                for mut next in pr_wakes(
                    &current.id,
                    current.slept_at.as_deref(),
                    &found,
                    &project,
                    &trusted_reviews,
                ) {
                    if next.rule == WakeRuleName::ReviewCommented
                        && self.delegated_url(&found.url)?
                    {
                        continue;
                    }
                    let head = &found.head_ref_oid;
                    if self.admit(&current, &next, Some(head), &mut events)? {
                        if next.rule == WakeRuleName::ReviewCommented {
                            next.head = Some(head.clone());
                        }
                        self.storage
                            .record_wakes(&thread.id, std::slice::from_ref(&next))?;
                    }
                }
                Ok(())
            })?;
            self.publish_breaker(&current, events);
        }
        self.wake(&thread.id).await
    }

    pub(super) fn delegated_url(&self, url: &str) -> CallResult<bool> {
        let Some((n, Some(repo))) = pr_ref(url) else {
            return Ok(false);
        };
        Ok(self.storage.owns_review(&repo, n)?)
    }
    /// Queue PR repair through the same policy and breaker as sleeping workers.
    /// Busy/blocked workers consume the queue at their normal idle boundary.
    pub fn admit_pr_feedback(&self, event: &crate::storage::db::OwnerEvent) -> CallResult<bool> {
        if self.storage.delegated_event(event)? {
            return Ok(true);
        }
        if self.halted() || self.storage.paused()? {
            return Ok(false);
        }
        let Some(id) = &event.thread else {
            return Ok(true);
        };
        let Some(thread) = self.storage.thread(id)? else {
            return Ok(true);
        };
        if thread.kind != ThreadKind::Thread
            || !matches!(
                thread.state,
                ThreadState::Starting
                    | ThreadState::Working
                    | ThreadState::Blocked
                    | ThreadState::Sleeping
            )
            || thread.branch.as_deref() != Some(event.text("branch"))
        {
            return Ok(true);
        }
        let Some(project) = self.projects.get(&thread.project) else {
            return Ok(true);
        };
        if !wake_rule_enabled(&project, WakeRule::ReviewCommented) {
            return Ok(true);
        }
        if thread.pr.is_none() || thread.state == ThreadState::Starting {
            return Ok(false);
        }
        if !tracks_pr(
            &thread,
            event.body["number"].as_i64().unwrap_or_default(),
            event.text("url"),
        ) {
            return Ok(true);
        }
        let session_id = if matches!(thread.state, ThreadState::Working | ThreadState::Blocked) {
            let Some(session) = self.open_session(&thread)? else {
                return Ok(false);
            };
            Some(session.id)
        } else {
            None
        };
        let mut complete = true;
        for item in event.body["wakes"].as_array().into_iter().flatten() {
            // Feedback events persisted before author trust was recorded must not gain
            // code-writing authority when they are bridged after an upgrade or restart.
            if item["trusted"].as_bool() != Some(true) {
                let skipped = item["id"].as_str().unwrap_or_default().to_string();
                self.log(&format!(
                    "event {} bridged without trusted wakes; dropped wake {skipped}",
                    event.id
                ));
                continue;
            }
            let Some(source) = item["id"].as_str().filter(|id| !id.is_empty()) else {
                continue;
            };
            let who = clean(item["who"].as_str().unwrap_or("ghost"));
            let mut wake = NewWake {
                head: None,
                key: format!("{id}:review-commented:{source}"),
                rule: WakeRuleName::ReviewCommented,
                event: match event.text("note") {
                    "" => format!("New feedback on {}. {REPAIR_FEEDBACK}", event.text("url")),
                    note => format!("{note} {REPAIR_FEEDBACK}"),
                },
                cause: Some(format!("by {who}")),
                question_id: None,
                session_id: session_id.clone(),
            };
            let head = event.text("head");
            let head = Some(head).filter(|head| !head.is_empty());
            let mut events = Vec::new();
            let admitted = self.admit(&thread, &wake, head, &mut events)?;
            self.publish_breaker(&thread, events);
            if admitted {
                wake.head = head.map(str::to_owned);
                self.storage.record_wakes(id, std::slice::from_ref(&wake))?;
            } else {
                complete = false;
            }
        }
        Ok(complete)
    }

    fn publish_breaker(&self, thread: &ThreadRecord, events: Vec<BreakerEvent>) {
        for event in events {
            match event {
                BreakerEvent::Clear(label) => {
                    if let Some(logged) = self.breaker_logs.borrow_mut().get_mut(&thread.id) {
                        logged.remove(&label);
                    }
                }
                BreakerEvent::Hold(label) => {
                    let fresh = self
                        .breaker_logs
                        .borrow_mut()
                        .entry(thread.id.clone())
                        .or_default()
                        .insert(label.clone());
                    if fresh {
                        self.log(&format!(
                            "thread {}: wake held by the breaker: {label}",
                            thread.id
                        ));
                    }
                }
                BreakerEvent::Trip(line) => self.log(&line),
            }
        }
    }

    fn admit(
        &self,
        thread: &ThreadRecord,
        wake: &NewWake,
        head: Option<&str>,
        events: &mut Vec<BreakerEvent>,
    ) -> CallResult<bool> {
        let Some(cause) = &wake.cause else {
            return Ok(true);
        };
        if self.storage.wake(&wake.key)?.is_some() {
            return Ok(true);
        }
        let label = format!(
            "{} {cause}",
            if wake.rule == WakeRuleName::ChecksFailed {
                "checks"
            } else {
                "reviews"
            }
        );
        let chain = format!("{BREAKER}{}:{cause}", wake.rule);
        let last = self
            .storage
            .latest_question(&QuestionFrom::Thread(thread.id.clone()), &chain)?;
        if last
            .as_ref()
            .is_some_and(|last| last.status == crate::storage::db::QuestionStatus::Open)
        {
            events.push(BreakerEvent::Hold(label));
            return Ok(false);
        }
        let passed = if wake.rule == WakeRuleName::ChecksFailed {
            thread.checks_passed_at.clone()
        } else {
            None
        };
        let answer = last.as_ref().and_then(|last| last.answer.as_ref());
        let answered = answer.map(|answer| answer.at.clone());
        if answer.is_some_and(|answer| answer.key.as_deref() != Some("continue")) {
            events.push(BreakerEvent::Hold(label));
            return Ok(false);
        }
        let since = match (&passed, &answered) {
            (Some(passed), None) => Some(passed.clone()),
            (Some(passed), Some(answered)) if passed > answered => Some(passed.clone()),
            _ => answered,
        };
        // One attempt is one handoff: a wake joining a pending one costs nothing.
        let recent = self.storage.cause_deliveries(
            &thread.id,
            wake.rule,
            since.as_deref(),
            BREAKER_LIMIT,
        )?;
        let tripped = recent
            .first()
            .is_some_and(|newest| newest.started_at.is_some())
            && recent.len() as i64 >= BREAKER_LIMIT
            && recent
                .iter()
                .all(|entry| entry.cause.as_deref() == Some(cause.as_str()));
        let relaunched = wake.rule == WakeRuleName::ReviewCommented
            && thread.state != ThreadState::Working
            && head.is_some()
            && recent.first().is_some_and(|newest| {
                newest.started_at.is_some()
                    && newest.cause.as_deref() == Some(cause.as_str())
                    && newest.head.as_deref() == head
            });
        let Some(newest) = recent.first().filter(|_| tripped || relaunched) else {
            events.push(BreakerEvent::Clear(label));
            return Ok(true);
        };
        let pr = thread
            .pr
            .as_ref()
            .map_or_else(|| "its PR".to_string(), |pr| format!("PR #{}", pr.number));
        let (text, reason) = if tripped {
            (
                format!(
                    "{BREAKER_LIMIT} attempts on {label} without progress (thread {}), continue?",
                    thread.id
                ),
                format!("after {BREAKER_LIMIT} handoffs"),
            )
        } else {
            (
                format!(
                    "{} relaunched on {pr} with no new commit since the last answer (thread {}), continue?",
                    cause.strip_prefix("by ").unwrap_or(cause),
                    thread.id
                ),
                "on a relaunch with no new commit".to_string(),
            )
        };
        let (question, _) = self.storage.record_question(&NewQuestion {
            id: ulid(now_ms()),
            from: QuestionFrom::Thread(thread.id.clone()),
            project: Some(thread.project.clone()),
            chain,
            digest: newest.key.clone(),
            session_id: None,
            text,
            options: vec![
                QuestionOption {
                    key: "continue".into(),
                    label: "Continue".into(),
                },
                QuestionOption {
                    key: "stop".into(),
                    label: "Stop".into(),
                },
            ],
            created_at: iso_string(now_ms()),
        })?;
        events.push(BreakerEvent::Trip(format!(
            "breaker thread {} tripped {reason} on {label}: question {}",
            thread.id, question.id
        )));
        events.push(BreakerEvent::Hold(label));
        Ok(false)
    }

    // A worker counts as idle once its pane has been restful for `sleep_after_ms`;
    // activity or a new session restarts the clock.
    pub(super) fn rested(&self, child: &str, session: &str, restful: bool) -> bool {
        let mut clocks = self.restful.borrow_mut();
        if !restful {
            clocks.remove(child);
            return false;
        }
        let now = now_ms();
        let entry = clocks
            .entry(child.to_string())
            .and_modify(|(id, since)| {
                if id != session {
                    *id = session.to_string();
                    *since = now;
                }
            })
            .or_insert_with(|| (session.to_string(), now));
        now - entry.1 >= self.sleep_after_ms
    }
}
