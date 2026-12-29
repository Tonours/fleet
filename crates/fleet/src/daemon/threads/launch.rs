use super::*;

impl Threads {
    pub(super) fn harness(&self, project: &ProjectSpec, thread: &SessionThread) -> HarnessProfile {
        let base = thread
            .profile
            .as_ref()
            .and_then(|name| self.profiles.get(name))
            .unwrap_or(&project.thread_harness);
        let mut harness = session_harness(base, thread);
        if let Some(guard) = &self.pi_guard {
            harness = with_pi_guard(harness, guard);
        }
        if harness.kind == HarnessKind::Claude
            && let Some(settings) = &self.settings
            && let Err(error) = with_settings(
                harness.args.get_or_insert_with(Vec::new),
                settings,
                Path::new(&thread.dir),
                Path::new(&format!("{}.settings.json", thread.dir)),
            )
        {
            self.once(
                &self.settings_errors,
                &project.slug,
                &error,
                &format!(
                    "thread {}: {error}; its project settings do not apply",
                    thread.slug
                ),
            );
        }
        harness
    }

    pub(super) fn start_noticed_setup(self: &Rc<Self>, thread: &ThreadRecord, setup: Setup<'_>) {
        self.record_run_wake(
            thread,
            "setup-notice",
            format!(
                "Fleet runs the project's setup (`{}`) in this worktree as a job and wakes you when it ends: do not install dependencies or git hooks yourself, and wait for that wake before you run tests or commit.",
                setup.command
            ),
        );
        self.start_setup(thread, setup);
    }

    pub(super) fn start_setup(self: &Rc<Self>, thread: &ThreadRecord, setup: Setup<'_>) {
        let Some(jobs) = self.jobs.borrow().clone() else {
            return;
        };
        jobs.mark_setup(&thread.id);
        let mut env: Vec<(String, String)> = std::env::vars()
            .filter(|(key, _)| !self.setup_env.borrow().iter().any(|(set, _)| set == key))
            .collect();
        env.extend(self.setup_env.borrow().iter().cloned());
        env.push(("FLEET_THREAD".into(), thread.id.clone()));
        env.push(("FLEET_REPO".into(), setup.repo.to_string()));
        let command = vec![
            "sh".to_string(),
            "-c".to_string(),
            setup.command.to_string(),
        ];
        let error = match jobs.start(&thread.id, command, Path::new(&thread.dir), env) {
            Ok(result) => {
                let cache = self
                    .worktree_policy(thread)
                    .yarn_classic_cache
                    .map(std::path::PathBuf::from);
                jobs.setup_started(&thread.id, &result, cache);
                return;
            }
            Err(error) => error,
        };
        let text = format!("setup cannot start: {}", error.message());
        self.log(&format!("thread {}: {text}", thread.id));
        self.record_run_wake(
            thread,
            "setup",
            format!(
                "The project's {text}: run it yourself with `{}`.",
                setup.rerun()
            ),
        );
    }

    /// Wakes a thread for the end of something Fleet ran for it, once per `name`.
    pub(crate) fn record_run_wake(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        name: &str,
        event: String,
    ) {
        let session = self
            .storage
            .thread(&thread.id)
            .ok()
            .flatten()
            .and_then(|record| record.session_id);
        let wake = NewWake {
            head: None,
            key: format!("{}:{name}", thread.id),
            rule: WakeRuleName::JobDone,
            event,
            cause: None,
            question_id: None,
            session_id: session,
        };
        match self.storage.record_wakes(&thread.id, &[wake]) {
            Ok(_) => self.woken(&thread.id),
            Err(error) => (self.on_fatal)(&error),
        }
    }

    /// Records in `label` the launch its session resolves to under the
    /// active mode, the started side of the move rule.
    pub(super) fn record_launch(
        &self,
        project: &str,
        thread: &ThreadRecord,
        label: &mut crate::storage::db::SessionLabel,
    ) {
        label.launch = self.moves.as_ref().and_then(|moves| {
            moves.thread_record(
                project,
                label.profile.as_deref(),
                label.follow_up,
                &SessionThread::from(thread),
            )
        });
    }

    /// Fails another attempt of a review that is still starting: its next one reads
    /// GitHub again, where a verdict may have come since.
    pub(super) fn refuse_late_attempt(&self, id: &str) -> TResult<()> {
        if self.storage.slack_review_retry(id)?.is_some() {
            return Err(self.fail(id, "fleet stopped or paused before its session opened"));
        }
        Ok(())
    }

    pub(super) async fn launch(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        project: &ProjectSpec,
        setup: Option<Setup<'_>>,
    ) -> TResult<ThreadStartResult> {
        if self.mission_held(&thread.id)? {
            return Ok(Self::result(thread, StartOutcome::Paused, None));
        }
        self.note_author(thread)?;
        let harness = self.harness(project, &SessionThread::from(thread));
        let mut label = self.session_label(thread)?;
        self.record_launch(&project.slug, thread, &mut label);
        // `start` answers `Paused` for an order put aside, and so does `prompt` in `hand_off`.
        let started = self
            .panes
            .start(PaneRequest {
                label,
                name: thread.id.clone(),
                timeout_ms: start_timeout_ms(&harness),
                harness,
                cwd: thread.dir.clone(),
                agent: None,
                thread: Some(thread.id.clone()),
            })
            .await?;
        let (session, blocked) = match started {
            PaneStartResult::Failed { error } => {
                if self.halted() {
                    return Err(CallError::Other("daemon stopped".into()).into());
                }
                return Err(self.fail(
                    &thread.id,
                    &format!("cannot start the thread's session: {error}"),
                ));
            }
            PaneStartResult::Paused => {
                self.refuse_late_attempt(&thread.id)?;
                return Ok(Self::result(thread, StartOutcome::Paused, None));
            }
            PaneStartResult::Started { session_id } => (session_id, false),
            PaneStartResult::Blocked { session_id } => (session_id, true),
        };
        self.storage.set_thread_state(
            &thread.id,
            ThreadState::Starting,
            &ThreadFields {
                session_id: Some(session.clone()),
                error: None,
            },
        )?;
        if blocked {
            self.log(&format!(
                "thread {}: the agent shows a dialog; answer it, then the daemon types the handoff",
                thread.id
            ));
            return Ok(Self::result(thread, StartOutcome::Blocked, Some(session)));
        }
        self.hand_off(thread, project, &session, setup).await
    }

    pub(super) fn start_failed(&self, id: &str) -> Option<i64> {
        let now = now_ms();
        let mut failures = self.start_failures.borrow_mut();
        let (since, last, attempts) = failures.entry(id.to_string()).or_insert((now, now, 0));
        if now - *last > START_GAP_MS {
            (*since, *attempts) = (now, 0);
        }
        *last = now;
        *attempts += 1;
        let attempts = *attempts;
        if attempts < START_ATTEMPTS || now - *since < self.start_grace_ms {
            return None;
        }
        failures.remove(id);
        Some(attempts)
    }
}
