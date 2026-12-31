use super::*;

impl Threads {
    pub(super) async fn tend(self: &Rc<Self>, thread: &ThreadRecord) -> TResult<()> {
        if self.mission_held(&thread.id)? {
            return Ok(());
        }
        let Some(project) = self.projects.get(&thread.project) else {
            return Err(self.fail(
                &thread.id,
                &format!("project {} is not configured", thread.project),
            ));
        };
        if thread.prepared_at.is_none() {
            return Err(self.fail(&thread.id, "the daemon stopped while the thread started"));
        }
        let sessions = self.storage.thread_sessions(&thread.id)?;
        let Some(open) = sessions.iter().find(|session| session.ended_at.is_none()) else {
            if sessions.iter().any(|session| {
                session.outcome != Some(crate::storage::db::SessionOutcome::Interrupted)
            }) {
                return Err(self.fail(&thread.id, "the session ended before the handoff"));
            }
            self.refuse_late_attempt(&thread.id)?;
            self.launch(thread, &project, setup_of(&project, thread))
                .await?;
            return Ok(());
        };
        if self.is_foreign_session(open) {
            return Ok(());
        }
        let state = self.panes.state(open.id.clone()).await?;
        if self.mission_held(&thread.id)? {
            return Ok(());
        }
        match state {
            PaneStatus::Agent(AgentStatus::Working) => {
                self.promote(&thread.id, &open.id)?;
                self.last_errors.borrow_mut().remove(&thread.id);
                self.log(&format!(
                    "thread {}: its session already works; handoff delivered",
                    thread.id
                ));
                if let Some(setup) = setup_of(&project, thread) {
                    self.start_noticed_setup(thread, setup);
                }
            }
            PaneStatus::Agent(AgentStatus::Idle | AgentStatus::Done) => {
                self.hand_off(thread, &project, &open.id, setup_of(&project, thread))
                    .await?;
            }
            PaneStatus::Gone => {
                self.panes.end(open.id.clone()).await?;
                return Err(self.fail(&thread.id, "the thread's pane is gone"));
            }
            PaneStatus::Agent(_) => {}
        }
        Ok(())
    }

    pub(super) async fn watch(self: &Rc<Self>) -> CallResult<()> {
        for thread in self.storage.pr_threads()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.inflight.borrow().contains(&thread.id) {
                continue;
            }
            let session = if thread.state == ThreadState::Working {
                self.open_session(&thread)?
            } else {
                None
            };
            let Some(session) = session else {
                self.idle.borrow_mut().remove(&thread.id);
                continue;
            };
            let state = match self.panes.sweep_state(session.id.clone()).await {
                Ok(state) => state,
                Err(error) if is_storage(&error) => return Err(error),
                Err(_) => {
                    self.idle.borrow_mut().remove(&thread.id);
                    continue;
                }
            };
            if !restful(state) {
                self.idle.borrow_mut().remove(&thread.id);
            } else if !self.idle.borrow().contains_key(&thread.id) {
                self.idle.borrow_mut().insert(thread.id.clone(), now_ms());
            }
        }
        Ok(())
    }

    pub(super) fn stay_awake(&self, id: &str, line: &str) {
        self.once(&self.awake, id, line, line);
    }

    /// For how long the agent has rested, in milliseconds, with nothing on its
    /// way to it: no question, answer, wake or job. It rested before it slept.
    pub(crate) fn rests(&self, id: &str) -> CallResult<Option<i64>> {
        let Some(thread) = self.storage.thread(id)? else {
            return Ok(None);
        };
        let rested = match thread.state {
            ThreadState::Sleeping => {
                let slept = thread.slept_at.as_deref().and_then(parse_ms);
                Some(slept.map_or(i64::MAX, |slept| now_ms() - slept + self.sleep_after_ms))
            }
            ThreadState::Working => {
                let since = self.idle.borrow().get(id).copied();
                since.map(|since| now_ms() - since)
            }
            _ => None,
        };
        let jobs = self.jobs.borrow();
        let awaited = self.inflight.borrow().contains(id)
            || jobs
                .as_ref()
                .is_some_and(|jobs| !jobs.listed(id).is_empty())
            || self.storage.open_thread_question(id)?.is_some()
            || self.storage.waiting_answer(id)?
            || self.storage.workers_question(id)?
            || !self.storage.pending_wakes(id)?.is_empty();
        Ok(rested.filter(|_| !awaited))
    }

    /// Whether the pane of a resting agent still runs something in its background,
    /// for all its screen says.
    pub(crate) async fn works_aside(&self, id: &str) -> CallResult<bool> {
        let session = match self.storage.thread(id)? {
            Some(thread) if thread.state == ThreadState::Working => self.open_session(&thread)?,
            _ => None,
        };
        let Some(session) = session.filter(|session| reads_input(&session.harness)) else {
            return Ok(false);
        };
        let block = reset_block(&*self.panes, &session.harness, &session.id, "thread").await?;
        Ok(matches!(
            block,
            Some(ScreenBlock::Background(_) | ScreenBlock::Unreadable(_))
        ))
    }

    /// Since when the agent rests, once that is long enough to end its session.
    pub(super) fn idle_enough(&self, thread: &ThreadRecord) -> Option<i64> {
        let since = self.idle.borrow().get(&thread.id).copied()?;
        let long = now_ms() - since >= self.sleep_after_ms;
        (long && thread.state == ThreadState::Working).then_some(since)
    }

    pub(super) async fn fall_asleep(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        branch: &str,
        gh: &GhPr,
    ) -> CallResult<()> {
        let Some(since) = self.idle_enough(thread) else {
            return Ok(());
        };
        let head = match self
            .git(&[
                "-C",
                &thread.dir,
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .await
        {
            Ok(head) => js_trim(&head).to_string(),
            Err(error) => {
                self.stay_awake(
                    &thread.id,
                    &format!(
                        "thread {}: cannot read its branch head: {}",
                        thread.id,
                        short(&error)
                    ),
                );
                return Ok(());
            }
        };
        if head != gh.head_ref_oid {
            self.stay_awake(
                &thread.id,
                &format!(
                    "thread {} stays awake: the PR head {} is not the branch head {}",
                    thread.id,
                    slice_units(&gh.head_ref_oid, 8),
                    slice_units(&head, 8)
                ),
            );
            return Ok(());
        }
        let current = self.storage.thread(&thread.id)?;
        let session = match &current {
            Some(current) => self.open_session(current)?,
            None => None,
        };
        let (Some(current), Some(session)) = (&current, session) else {
            return Ok(());
        };
        if current.state != ThreadState::Working
            || thread.session_id.as_deref() != Some(session.id.as_str())
        {
            return Ok(());
        }
        let line = format!(
            "thread {} sleeping: PR #{} {}",
            thread.id,
            gh.number,
            waiting_of(gh).unwrap_or_else(|| "null".to_string())
        );
        self.sleep_in(thread, &session, since, &line).await
    }

    /// Records `Sleeping`, then ends the session, once the pane is still
    /// restful since `since` and nothing waits on the thread.
    async fn sleep_in(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        session: &SessionRecord,
        since: i64,
        line: &str,
    ) -> CallResult<()> {
        let state = match self.panes.sweep_state(session.id.clone()).await {
            Ok(state) => state,
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => {
                self.stay_awake(
                    &thread.id,
                    &format!(
                        "thread {}: cannot read its pane: {}",
                        thread.id,
                        short(error.message())
                    ),
                );
                return Ok(());
            }
        };
        if self.halted()
            || self.storage.paused()?
            || !restful(state)
            || (thread.branch.is_none() && !self.coordinator_wakes(&thread.project))
            || self.idle.borrow().get(&thread.id).copied() != Some(since)
            || self.storage.open_thread_question(&thread.id)?.is_some()
            || self.storage.waiting_answer(&thread.id)?
            || self.storage.workers_question(&thread.id)?
            || !self.storage.pending_wakes(&thread.id)?.is_empty()
        {
            return Ok(());
        }
        self.doze(thread, session, line).await?;
        Ok(())
    }

    /// Records `Sleeping` for a thread still `Working`, then ends its session,
    /// purging the sleep caches when its worktree policy names some. Answers
    /// false and does nothing when an ask was just typed into that session.
    pub(super) async fn doze(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        session: &SessionRecord,
        line: &str,
    ) -> CallResult<bool> {
        if self.just_asked(&thread.id, session)? {
            return Ok(false);
        }
        self.awake.borrow_mut().remove(&thread.id);
        self.idle.borrow_mut().remove(&thread.id);
        let still = self.storage.thread(&thread.id)?;
        if still.is_none_or(|thread| thread.state != ThreadState::Working) {
            return Ok(true);
        }
        self.storage.set_thread_state(
            &thread.id,
            ThreadState::Sleeping,
            &ThreadFields::default(),
        )?;
        self.queue_wake.notify_one();
        self.log(line);
        if thread.repo.is_none() || self.worktree_policy(thread).sleep_caches.is_empty() {
            self.end_asleep(&thread.id, &session.id).await?;
            return Ok(true);
        }
        match self.panes.end_for_cleanup(session.id.clone()).await {
            Ok(true) => self.purge_sleep_cache(thread).await?,
            Ok(false) => {}
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => self.stay_awake(
                &thread.id,
                &format!(
                    "thread {}: cannot close its session: {}; the sweep tries again",
                    thread.id,
                    short(error.message())
                ),
            ),
        }
        Ok(true)
    }

    fn coordinator_wakes(&self, project: &str) -> bool {
        self.projects.get(project).is_some_and(|project| {
            wake_rule_enabled(&project, WakeRule::Worker)
                && wake_rule_enabled(&project, WakeRule::QuestionAnswered)
        })
    }

    /// A top-level thread with no branch and live workers sleeps once idle:
    /// a worker change, an ask or an answer wakes it. Another call can hold it
    /// while its pane is read.
    pub(super) async fn coordinators(self: &Rc<Self>) -> CallResult<()> {
        let children = self.storage.child_threads()?;
        for thread in self.storage.working_threads()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if thread.branch.is_some() {
                continue;
            }
            let workers = children
                .iter()
                .filter(|child| {
                    child.parent.as_deref() == Some(thread.id.as_str())
                        && !matches!(child.state, ThreadState::Resolved | ThreadState::Failed)
                })
                .count();
            let session = if thread.parent.is_none()
                && thread.kind == ThreadKind::Thread
                && workers > 0
                && self.coordinator_wakes(&thread.project)
                && !self.inflight.borrow().contains(&thread.id)
            {
                self.open_session(&thread)?
            } else {
                None
            };
            let Some(session) = session else {
                self.idle.borrow_mut().remove(&thread.id);
                continue;
            };
            let state = match self.panes.sweep_state(session.id.clone()).await {
                Ok(state) => state,
                Err(error) if is_storage(&error) => return Err(error),
                Err(_) => continue,
            };
            if !restful(state) {
                self.idle.borrow_mut().remove(&thread.id);
                continue;
            }
            let since = *self
                .idle
                .borrow_mut()
                .entry(thread.id.clone())
                .or_insert_with(now_ms);
            if now_ms() - since < self.sleep_after_ms || self.inflight.borrow().contains(&thread.id)
            {
                continue;
            }
            let line = format!("thread {} sleeping: waits on its workers", thread.id);
            self.held(&thread.id, self.sleep_in(&thread, &session, since, &line))
                .await?;
        }
        Ok(())
    }
}
