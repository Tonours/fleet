use super::*;

impl Threads {
    fn rotate_log(&self, id: &str, line: &str) {
        self.once(&self.rotate_logs, id, line, line);
    }

    fn note_time(thread: &ThreadRecord) -> Option<f64> {
        let metadata = fs::symlink_metadata(note_path(&thread.dir)).ok()?;
        if !metadata.is_file() {
            return None;
        }
        let modified = metadata.modified().ok()?;
        let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(since.as_secs_f64() * 1000.0)
    }

    async fn typing(&self, id: &str, session: &SessionRecord) -> CallResult<bool> {
        if self.just_asked(id, session)? {
            return Ok(true);
        }
        if !reads_input(&session.harness) {
            return Ok(false);
        }
        let busy = reset_guard(&*self.panes, &session.harness, &session.id, "thread").await?;
        if let Some(busy) = &busy {
            self.rotate_log(id, &format!("thread {id}: rotation waits: {busy}"));
        }
        Ok(busy.is_some())
    }

    fn rotation_stopped(&self, id: &str) -> CallResult<bool> {
        let latest = self
            .storage
            .latest_question(&QuestionFrom::Thread(id.to_string()), ROTATED)?;
        let Some(answer) = latest.and_then(|question| question.answer) else {
            return Ok(false);
        };
        if answer.key.as_deref() == Some("continue") {
            return Ok(false);
        }
        self.rotate_log(id, &format!("thread {id}: rotation stopped by the owner"));
        Ok(true)
    }

    fn rotation_held(&self, id: &str, project: &str, tokens: u64) -> CallResult<bool> {
        let last = self
            .storage
            .latest_question(&QuestionFrom::Thread(id.to_string()), ROTATED)?;
        if let Some(last) = &last
            && last.status == crate::storage::db::QuestionStatus::Open
        {
            self.rotate_log(
                id,
                &format!(
                    "thread {id}: rotation held by the breaker: question {}",
                    last.id
                ),
            );
            return Ok(true);
        }
        if self.rotation_stopped(id)? {
            return Ok(true);
        }
        let answer = last.and_then(|question| question.answer);
        let window = iso_string(now_ms() - ROTATE_WINDOW_MS);
        let since = match &answer {
            Some(answer) if answer.at > window => answer.at.clone(),
            _ => window,
        };
        let recent =
            self.storage
                .cause_wakes(id, WakeRuleName::Rotated, Some(&since), ROTATE_LIMIT)?;
        let Some(newest) = recent.first() else {
            return Ok(false);
        };
        if (recent.len() as i64) < ROTATE_LIMIT {
            return Ok(false);
        }
        let (question, _) = self.storage.record_question(&NewQuestion {
            id: ulid(now_ms()),
            from: QuestionFrom::Thread(id.to_string()),
            project: Some(project.to_string()),
            chain: ROTATED.to_string(),
            digest: newest.key.clone(),
            session_id: None,
            text: format!(
                "thread {} rotated {ROTATE_LIMIT} times in {} min (last {}k), keep rotating?",
                self.storage.thread_label(id)?,
                ROTATE_WINDOW_MS / 60_000,
                tokens.div_ceil(1000)
            ),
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
        self.rotate_log(
            id,
            &format!(
                "breaker thread {id} tripped after {ROTATE_LIMIT} rotations in {} min: question {}",
                ROTATE_WINDOW_MS / 60_000,
                question.id
            ),
        );
        Ok(true)
    }

    fn transcript_since(session: &SessionRecord, fence: Option<&String>) -> f64 {
        let started = parse_ms(&session.started_at).map_or(f64::NAN, |ms| ms as f64);
        let fenced = match fence {
            None => 0.0,
            Some(fence) => parse_ms(fence).map_or(f64::NAN, |ms| ms as f64),
        };
        if started.is_nan() || fenced.is_nan() {
            f64::NAN
        } else {
            started.max(fenced)
        }
    }

    async fn failed_step(self: &Rc<Self>, id: &str, turn: &TurnFn) -> CallResult<()> {
        if self.stands(id)? {
            return Ok(());
        }
        let Some(thread) = self.storage.thread(id)? else {
            return Ok(());
        };
        let Some(session) = self.open_session(&thread)? else {
            return Ok(());
        };
        if self.is_foreign_session(&session)
            || !matches!(session.harness.as_str(), "pi" | "claude")
            || !matches!(thread.state, ThreadState::Working | ThreadState::Blocked)
            || !self.projects.contains(&thread.project)
            || !self.storage.pending_wakes(id)?.is_empty()
            || !restful(self.panes.sweep_state(session.id.clone()).await?)
        {
            return Ok(());
        }
        let checked = self.turned.borrow().get(id).copied();
        if let Some(checked) = checked
            && now_ms() - checked < self.size_ms
        {
            return Ok(());
        }
        self.turned.borrow_mut().insert(id.to_string(), now_ms());
        let fence = self.storage.rotated_at(id, &session.id)?;
        let since = Self::transcript_since(&session, fence.as_ref());
        let read = turn(
            session.harness.clone(),
            thread.dir.clone(),
            since,
            thread_marker(&thread.id, &thread.project, &thread.slug, thread.kind),
        )
        .await;
        let failed = match read {
            Ok(Some(Turn { failed, .. })) => failed,
            Err(error) if is_storage(&error) => return Err(error),
            _ => return Ok(()),
        };
        // A turn ran past the limit (the owner went on, or the agent did).
        if thread.limited_until.is_some()
            && failed.as_ref().is_none_or(|failed| failed.until.is_none())
        {
            self.storage.set_limited_until(id, None)?;
        }
        let Some(failed) = failed else {
            return Ok(());
        };
        if let Some(until) = &failed.until {
            if self.limited_step(&thread, &session.id, &failed, until)? {
                self.fall_back(&thread, until).await?;
            }
            return Ok(());
        }
        if session.harness != "pi" {
            return Ok(());
        }
        let aged = parse_ms(&failed.at).is_some_and(|at| now_ms() - at >= FAILED_AGE_MS);
        let key = format!("{id}:failed:{}", failed.at);
        if !aged || self.storage.wake(&key)?.is_some() {
            return Ok(());
        }
        let since = iso_string(now_ms() - FAILED_WINDOW_MS);
        let recent =
            self.storage
                .cause_wakes(id, WakeRuleName::TurnFailed, Some(&since), FAILED_LIMIT)?;
        if recent.len() as i64 >= FAILED_LIMIT {
            self.once(
                &self.failed_logs,
                id,
                &failed.at,
                &format!(
                    "thread {id}: its turns keep failing on API errors ({}); the owner continues it",
                    failed.message
                ),
            );
            return Ok(());
        }
        self.storage.record_wakes(
            id,
            &[NewWake {
                head: None,
                key,
                rule: WakeRuleName::TurnFailed,
                event: format!(
                    "your last turn stopped on an API error at {} ({}); continue the task from where it stopped",
                    failed.at, failed.message
                ),
                cause: None,
                question_id: None,
                session_id: Some(session.id.clone()),
            }],
        )?;
        Ok(())
    }

    /// A turn stopped on a usage limit: shown until the limit resets, then
    /// one `resumed` wake. It is not a failed turn, so the failed-turn cap
    /// does not count it. True while it waits for the reset.
    fn limited_step(
        &self,
        thread: &ThreadRecord,
        session: &str,
        failed: &Failed,
        until: &str,
    ) -> CallResult<bool> {
        let id = thread.id.as_str();
        let key = format!("{id}:limit:{}", failed.at);
        if self.storage.wake(&key)?.is_some() {
            if thread.limited_until.is_some() {
                self.storage.set_limited_until(id, None)?;
            }
            return Ok(false);
        }
        if self.limit_capped(thread, &failed.message)? {
            return Ok(false);
        }
        if thread.limited_until.as_deref() != Some(until) {
            self.storage.set_limited_until(id, Some(until))?;
            self.log(&format!(
                "thread {id} stopped on a usage limit until {until}"
            ));
        }
        if parse_ms(until).is_some_and(|until| now_ms() < until) {
            return Ok(true);
        }
        self.resume_limited(id, key, until, Some(session))?;
        Ok(false)
    }

    /// A thread on a profile with fallbacks, waiting for a usage limit that
    /// resets at `until`: handed over to the first fallback that is free and
    /// independent ([`family`]). A thread already on a fallback picks from
    /// the fallbacks after it in its primary's list, so it never goes back to
    /// one that hit a limit. None is: it waits, and the log says so once.
    async fn fall_back(self: &Rc<Self>, thread: &ThreadRecord, until: &str) -> CallResult<()> {
        let id = thread.id.as_str();
        let Some(current) = thread.profile.as_deref() else {
            return Ok(());
        };
        let (primary, primary_until) = match &thread.primary_profile {
            Some(primary) => (
                primary.as_str(),
                thread.primary_until.as_deref().unwrap_or(until),
            ),
            None => (current, until),
        };
        let (Some(names), Some(project)) = (
            self.fallbacks.get(primary),
            self.projects.get(&thread.project),
        ) else {
            return Ok(());
        };
        let after = match thread.primary_profile {
            Some(_) => names
                .iter()
                .position(|name| name == current)
                .map_or(0, |at| at + 1),
            None => 0,
        };
        let taken = self.taken_families(id)?;
        let claude_only = fix_discussion(thread.kind, &thread.slug);
        let chosen = names[after..].iter().find_map(|name| {
            let profile = self
                .profiles
                .get(name)
                .filter(|profile| !claude_only || profile.kind == HarnessKind::Claude)?;
            let family = profile_family(profile);
            (!taken.iter().any(|other| conflicts(other, &family))).then_some((name, profile))
        });
        let Some((name, profile)) = chosen else {
            self.once(
                &self.failed_logs,
                &format!("{id}:fallback"),
                until,
                &format!(
                    "thread {id}: no fallback of {primary} is free and independent; it waits for the reset at {until}"
                ),
            );
            return Ok(());
        };
        let handed = self
            .hand_over(
                id,
                Handover {
                    harness: Some(profile.kind),
                    profile: Some(name.clone()),
                    model: None,
                    effort: None,
                    step: thread.step.clone(),
                    from: None,
                    key: format!("{id}:fallback:{}", ulid(now_ms())),
                    event: format!(
                        "your turn stopped on a usage limit of profile {current} until {until}; handed over to profile {name}: this is a fresh session; continue the task from where it stopped"
                    ),
                    primary: Some((primary.to_string(), primary_until.to_string())),
                },
                &project,
            )
            .await;
        match handed {
            Ok(_) => {
                self.storage.set_limited_until(id, None)?;
                self.log(&format!(
                    "thread {id} stopped on a usage limit of {current}; handed over to {name} until {primary} resets at {primary_until}"
                ));
                Ok(())
            }
            Err(error) if is_storage(&error) => Err(error),
            Err(error) => {
                self.once(
                    &self.failed_logs,
                    &format!("{id}:fallback"),
                    until,
                    &format!(
                        "thread {id}: cannot hand it over to fallback {name}: {}",
                        short(error.message())
                    ),
                );
                Ok(())
            }
        }
    }

    /// The families a fallback for thread `id` may not use: those of a live
    /// thread waiting on a usage limit or of a primary whose limit has not
    /// reset, and those its siblings' sessions ran.
    fn taken_families(&self, id: &str) -> CallResult<Vec<String>> {
        let now = now_ms();
        let pending = |at: Option<&str>| at.and_then(parse_ms).is_some_and(|at| now < at);
        let mut taken = Vec::new();
        for thread in self.storage.limited_threads()? {
            if pending(thread.limited_until.as_deref())
                && let Some(family) = self.thread_family(&thread)
            {
                taken.push(family);
            }
            if pending(thread.primary_until.as_deref())
                && let Some(profile) = thread
                    .primary_profile
                    .as_deref()
                    .and_then(|name| self.profiles.get(name))
            {
                taken.push(profile_family(profile));
            }
        }
        for (harness, args) in self.storage.sibling_sessions(id)? {
            taken.push(session_family(&harness, args.as_deref()));
        }
        Ok(taken)
    }

    /// Every family that worked on a thread, the one it runs now first.
    pub(crate) fn families(&self, thread: &ThreadRecord) -> CallResult<Vec<String>> {
        let mut all: Vec<String> = self.thread_family(thread).into_iter().collect();
        for (harness, args) in self.storage.thread_argv(&thread.id)? {
            let family = session_family(&harness, args.as_deref());
            if !all.contains(&family) {
                all.push(family);
            }
        }
        Ok(all)
    }

    /// The family a thread runs now: its profile's, else its project's
    /// harness, with the model it was given.
    pub(super) fn thread_family(&self, thread: &ThreadRecord) -> Option<String> {
        if let Some(profile) = thread
            .profile
            .as_deref()
            .and_then(|name| self.profiles.get(name))
        {
            return Some(match thread.model.as_deref() {
                Some(model) => family(profile.kind, Some(model)),
                None => profile_family(profile),
            });
        }
        let project = self.projects.get(&thread.project)?;
        let kind = thread.harness.unwrap_or(project.thread_harness.kind);
        let own = Some(&project.thread_harness).filter(|harness| harness.kind == kind);
        Some(match (thread.model.as_deref(), own) {
            (None, Some(harness)) => profile_family(harness),
            (model, _) => family(kind, model),
        })
    }

    /// Threads on a fallback whose primary's usage limit has reset: back on
    /// the primary. A sleeping one does not wait for its recorded wake, which
    /// then starts it on the primary.
    pub(super) async fn return_primaries(self: &Rc<Self>) -> CallResult<()> {
        for thread in self.storage.limited_threads()? {
            let Some(until) = thread.primary_until.as_deref() else {
                continue;
            };
            if parse_ms(until).is_some_and(|until| now_ms() < until) {
                continue;
            }
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            let held = match thread.state {
                ThreadState::Sleeping => self.inflight.borrow().contains(&thread.id),
                _ => self.engaged(&thread.id),
            };
            if held {
                continue;
            }
            self.held(&thread.id, self.return_primary(&thread.id))
                .await?;
        }
        Ok(())
    }

    /// A working or blocked thread at rest is handed over back to its
    /// primary; a sleeping one gets it as its profile for its next wake, and
    /// a `resumed` wake when it fell asleep on a fallback's limit. A refused
    /// handover (a busy pane) waits for the next sweep.
    async fn return_primary(self: &Rc<Self>, id: &str) -> CallResult<()> {
        if self.mission_held(id)? {
            return Ok(());
        }
        let Some(thread) = self.storage.thread(id)? else {
            return Ok(());
        };
        let (Some(primary), Some(until)) = (thread.primary_profile, thread.primary_until) else {
            return Ok(());
        };
        let Some(profile) = self.profiles.get(&primary) else {
            self.storage.end_fallback(id, None)?;
            self.log(&format!(
                "thread {id}: its primary profile {primary} is gone; it stays on {}",
                thread.profile.as_deref().unwrap_or("its harness")
            ));
            return Ok(());
        };
        match thread.state {
            ThreadState::Sleeping => {
                self.storage
                    .end_fallback(id, Some((profile.kind, &primary)))?;
                if thread.limited_until.is_some() {
                    self.storage.record_wakes(
                        id,
                        &[NewWake {
                            head: None,
                            key: format!("{id}:primary:{}", ulid(now_ms())),
                            rule: WakeRuleName::Resumed,
                            event: format!(
                                "the usage limit of profile {primary} reset at {until}; back on profile {primary}: continue the task from where it stopped"
                            ),
                            cause: None,
                            question_id: None,
                            session_id: None,
                        }],
                    )?;
                }
            }
            // It moves to its primary once its owner takes its order up.
            ThreadState::Working | ThreadState::Blocked if self.put_aside(id)? => return Ok(()),
            ThreadState::Working | ThreadState::Blocked => {
                let Some(project) = self.projects.get(&thread.project) else {
                    return Ok(());
                };
                let handed = self
                    .hand_over(
                        id,
                        Handover {
                            harness: Some(profile.kind),
                            profile: Some(primary.clone()),
                            model: None,
                            effort: None,
                            step: thread.step.clone(),
                            from: None,
                            key: format!("{id}:primary:{}", ulid(now_ms())),
                            event: format!(
                                "the usage limit of profile {primary} reset at {until}; back on profile {primary}: this is a fresh session; continue the task from where it stopped"
                            ),
                            primary: None,
                        },
                        &project,
                    )
                    .await;
                match handed {
                    Ok(_) => {}
                    Err(error) if is_storage(&error) => return Err(error),
                    Err(error) => {
                        let why = short(error.message());
                        self.once(
                            &self.failed_logs,
                            &format!("{id}:primary"),
                            &why,
                            &format!("thread {id}: cannot hand it back to {primary} yet: {why}"),
                        );
                        return Ok(());
                    }
                }
            }
            _ => return Ok(()),
        }
        if thread.limited_until.is_some() {
            self.storage.set_limited_until(id, None)?;
        }
        self.log(&format!("thread {id} back on {primary} after the reset"));
        Ok(())
    }

    /// A thread that fell asleep on a usage limit: once the limit resets,
    /// one `resumed` wake starts it again.
    pub(super) fn wake_limited_sleepers(&self) -> CallResult<()> {
        for thread in self.storage.limited_sleepers()? {
            let Some(until) = thread.limited_until.as_deref() else {
                continue;
            };
            if parse_ms(until).is_some_and(|until| now_ms() < until) {
                continue;
            }
            if self.inflight.borrow().contains(&thread.id)
                || !self.storage.pending_wakes(&thread.id)?.is_empty()
            {
                continue;
            }
            let key = format!("{}:limit:{until}", thread.id);
            if self.storage.wake(&key)?.is_some() {
                self.storage.set_limited_until(&thread.id, None)?;
                continue;
            }
            if self.limit_capped(&thread, "a usage limit")? {
                continue;
            }
            self.resume_limited(&thread.id, key, until, None)?;
        }
        Ok(())
    }

    /// The thread had `LIMIT_WAKES` usage-limit wakes in the last day: it
    /// gets no more, loses its mark, and the owner continues it.
    fn limit_capped(&self, thread: &ThreadRecord, message: &str) -> CallResult<bool> {
        let since = iso_string(now_ms() - LIMIT_WINDOW_MS);
        let prefix = format!("{}:limit:", thread.id);
        let recent = self
            .storage
            .cause_wakes(&thread.id, WakeRuleName::Resumed, Some(&since), 50)?
            .iter()
            .filter(|wake| wake.key.starts_with(&prefix))
            .count();
        if recent < LIMIT_WAKES {
            return Ok(false);
        }
        if thread.limited_until.is_some() {
            self.storage.set_limited_until(&thread.id, None)?;
        }
        self.once(
            &self.failed_logs,
            &thread.id,
            "limit",
            &format!(
                "thread {}: it keeps stopping on usage limits ({message}); the owner continues it",
                thread.id
            ),
        );
        Ok(true)
    }

    fn resume_limited(
        &self,
        id: &str,
        key: String,
        until: &str,
        session: Option<&str>,
    ) -> CallResult<()> {
        self.storage.record_wakes(
            id,
            &[NewWake {
                head: None,
                key,
                rule: WakeRuleName::Resumed,
                event: format!(
                    "your turn stopped on a usage limit that reset at {until}; continue the task from where it stopped"
                ),
                cause: None,
                question_id: None,
                session_id: session.map(str::to_string),
            }],
        )?;
        self.storage.set_limited_until(id, None)?;
        Ok(())
    }

    /// Whether the thread's relay is judging or asking, when a fresh
    /// session would edit the plan under review; logs the wait.
    fn relay_holds_rotation(&self, id: &str) -> CallResult<bool> {
        let Some(relay) = self.storage.relay(id)? else {
            return Ok(false);
        };
        if !matches!(relay.phase, RelayPhase::Judging | RelayPhase::Asking) {
            return Ok(false);
        }
        self.rotate_log(
            id,
            &format!(
                "thread {id}: rotation waits: its relay is {}",
                relay.phase.as_str()
            ),
        );
        Ok(true)
    }

    async fn rotate_step(
        self: &Rc<Self>,
        id: &str,
        context_size: &ContextSizeFn,
    ) -> CallResult<()> {
        if self.mission_held(id)? {
            return Ok(());
        }
        // What somebody says to the agent waits for the note of a rotation: it is asked again later.
        if self.put_aside(id)? {
            return self.forget_ask(id);
        }
        let thread = self.storage.thread(id)?;
        let session = match &thread {
            Some(thread) => self.open_session(thread)?,
            None => None,
        };
        let ready =
            match (&thread, &session) {
                (Some(thread), Some(session))
                    if !self.is_foreign_session(session)
                        && matches!(thread.state, ThreadState::Working | ThreadState::Blocked)
                        && self.projects.contains(&thread.project)
                        && !self.storage.pending_wakes(id)?.iter().any(|wake| {
                            wake.session_id.as_deref() == Some(session.id.as_str())
                        }) =>
                {
                    Some((thread.clone(), session.clone()))
                }
                _ => None,
            };
        let Some((thread, session)) = ready else {
            self.forget_ask(id)?;
            self.sized.borrow_mut().remove(id);
            return Ok(());
        };
        let stale = self
            .asked
            .borrow()
            .get(id)
            .is_some_and(|ask| ask.session != session.id);
        if stale {
            self.forget_ask(id)?;
        }
        // Read before the pane state; `rotate` checks it is still the same
        // ask, so an answer that lands meanwhile cancels the reset.
        let ask = self
            .asked
            .borrow()
            .get(id)
            .map(|ask| (ask.session.clone(), ask.asked_at, ask.tokens));
        let generation = self.question_generation(id);
        let state = self.panes.sweep_state(session.id.clone()).await?;
        if !restful(state) {
            return Ok(());
        }
        let fence = self.storage.rotated_at(id, &session.id)?;
        let since = Self::transcript_since(&session, fence.as_ref());
        if let Some((ask_session, asked_at, tokens)) = ask
            && ask_session == session.id
        {
            let now = now_ms();
            let noted = Self::note_time(&thread);
            let ready = noted.is_some_and(|noted| {
                noted >= asked_at as f64 || (noted >= since && now - asked_at >= NOTE_SETTLE_MS)
            });
            // An ask restored from an older daemon may predate the relay hold.
            if self.rotation_stopped(id)? || self.relay_holds_rotation(id)? {
                self.forget_ask(id)?;
                return Ok(());
            }
            if !ready && now - asked_at < NOTE_WAIT_MS {
                return Ok(());
            }
            if self.typing(id, &session).await? {
                return Ok(());
            }
            return self
                .rotate(
                    id,
                    &session.harness,
                    Asked {
                        session: session.id.clone(),
                        asked_at,
                        tokens,
                    },
                    generation,
                    !ready,
                )
                .await;
        }
        let checked = self.sized.borrow().get(id).copied();
        if let Some(checked) = checked
            && now_ms() - checked < self.size_ms
        {
            return Ok(());
        }
        self.sized.borrow_mut().insert(id.to_string(), now_ms());
        let size = match context_size(
            session.harness.clone(),
            thread.dir.clone(),
            since,
            thread_marker(&thread.id, &thread.project, &thread.slug, thread.kind),
        )
        .await
        {
            Ok(size) => size,
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => {
                if !self.halted() {
                    let message = short(error.message());
                    let cause = without_task_ids(&message);
                    self.once(
                        &self.rotate_logs,
                        id,
                        &format!("{UNREADABLE_SIZE_KEY}{cause}"),
                        &format!("thread {id}: context size unreadable: {message}"),
                    );
                }
                return Ok(());
            }
        };
        self.forget_unreadable_size(id);
        let Some(size) = size else {
            return Ok(());
        };
        let limit_tokens = self.thread_limit(&thread);
        if size.tokens <= limit_tokens && size.compactions < COMPACTION_LIMIT {
            return Ok(());
        }
        if self.relay_holds_rotation(id)? {
            return Ok(());
        }
        if let Some(fence) = &fence
            && parse_ms(&size.at).map_or(f64::NAN, |ms| ms as f64)
                <= parse_ms(fence).map_or(f64::NAN, |ms| ms as f64)
        {
            return Ok(());
        }
        if parse_ms(&size.at).is_some_and(|at| now_ms() - at < QUIET_MS) {
            self.rotate_log(
                id,
                &format!(
                    "thread {id}: rotation waits: its transcript moved in the last {} min",
                    QUIET_MS / 60_000
                ),
            );
            return Ok(());
        }
        if self.rotation_held(id, &thread.project, size.tokens)? {
            return Ok(());
        }
        if self.typing(id, &session).await? {
            return Ok(());
        }
        let over = if size.tokens > limit_tokens {
            format_token_limit_exceeded(size.tokens, limit_tokens)
        } else {
            format!("compacted {} times", size.compactions)
        };
        let asked_at = now_ms();
        let wrote = parse_ms(&size.at).map_or(f64::NAN, |ms| ms as f64);
        if Self::note_time(&thread)
            .is_some_and(|noted| noted >= since && noted >= wrote - NOTE_FRESH_MS as f64)
        {
            return self
                .rotate_noted(id, &session, &size, asked_at, generation, &over)
                .await;
        }
        let typed = self
            .panes
            .prompt(
                session.id.clone(),
                format!(
                    "Your context is past its limit ({over}). Write your handoff note to {} now: what is done, what you tried and dropped, what is left to do. {} Once you are idle, a fresh context of this thread takes over from that note. {PLAN_HANDOFF}",
                    note_path(&thread.dir),
                    handoff::CONCISE_HANDOFF
                ),
                HANDOFF_TIMEOUT_MS,
                Some(false),
            )
            .await?;
        match typed {
            PanePromptResult::Paused => return Ok(()),
            PanePromptResult::RuntimeError { code, message } => {
                self.rotate_log(
                    id,
                    &format!("thread {id}: cannot rotate: {code}: {message}"),
                );
                return Ok(());
            }
            PanePromptResult::Settled { .. } => {}
        }
        self.rotate_logs.borrow_mut().remove(id);
        self.remember_ask(
            id,
            Asked {
                session: session.id.clone(),
                asked_at,
                tokens: size.tokens,
            },
        )?;
        self.idle.borrow_mut().remove(id);
        self.log(&format!(
            "thread {id} rotates: over the limit ({over}); its handoff note is asked"
        ));
        Ok(())
    }

    fn thread_limit(&self, thread: &ThreadRecord) -> u64 {
        let Some(project) = self.projects.get(&thread.project) else {
            return DEFAULT_LIMIT_TOKENS;
        };
        let base = thread
            .profile
            .as_ref()
            .and_then(|name| self.profiles.get(name))
            .unwrap_or(&project.thread_harness);
        let effective = session_harness(base, &SessionThread::from(thread));
        effective_context_limit(&effective)
    }

    async fn rotate_noted(
        self: &Rc<Self>,
        id: &str,
        session: &SessionRecord,
        size: &ContextSize,
        asked_at: i64,
        generation: u64,
        over: &str,
    ) -> CallResult<()> {
        let ask = || Asked {
            session: session.id.clone(),
            asked_at,
            tokens: size.tokens,
        };
        self.asked.borrow_mut().insert(id.to_string(), ask());
        self.idle.borrow_mut().remove(id);
        self.once(
            &self.rotate_logs,
            &fresh_key(id),
            &size.at,
            &format!("thread {id} rotates: over the limit ({over}); its handoff note is fresh"),
        );
        let rotated = self
            .rotate(id, &session.harness, ask(), generation, false)
            .await;
        let kept = self
            .asked
            .borrow()
            .get(id)
            .is_some_and(|kept| kept.session == session.id && kept.asked_at == asked_at);
        if kept {
            self.forget_ask(id)?;
        }
        rotated
    }

    async fn rotate(
        self: &Rc<Self>,
        id: &str,
        harness: &str,
        ask: Asked,
        generation: u64,
        late: bool,
    ) -> CallResult<()> {
        if self.mission_held(id)? {
            return Ok(());
        }
        let Asked {
            session,
            asked_at,
            tokens,
        } = ask;
        let session = session.as_str();
        // An answer or a withdraw that settled the thread while this step
        // awaited forgot the ask: the next sweep asks again if still needed.
        let still = self
            .asked
            .borrow()
            .get(id)
            .is_some_and(|ask| ask.session == session && ask.asked_at == asked_at);
        if !still {
            return Ok(());
        }
        // A question asked, answered or withdrawn meanwhile voids the rotation
        // even when the thread's state did not move; its note may be stale, so
        // the next sweep asks for it again.
        self.forget_ask(id)?;
        if self.question_generation(id) != generation {
            return Ok(());
        }
        if late {
            self.log(&format!(
                "thread {id}: no handoff note in 10 min; rotating with the note as it is"
            ));
        }
        let limit_tokens = self
            .storage
            .thread(id)?
            .map_or(DEFAULT_LIMIT_TOKENS, |thread| self.thread_limit(&thread));
        let size = format!("{}k", tokens.div_ceil(1000));
        let over = if tokens > limit_tokens {
            format_token_limit_exceeded(tokens, limit_tokens)
        } else {
            format!("{size} after repeated compactions")
        };
        let key = format!("{id}:rotated:{session}:{asked_at}");
        let mut event = format!(
            "your context passed its limit ({over}); this is a fresh context, and your handoff note follows if you wrote one"
        );
        if let Some(open) = self.storage.open_thread_question(id)?
            && let Some(question) = self.storage.question(&open)?
        {
            event.push_str(&format!(
                "; your question {open} is still open: \"{}\"; withdraw it if it is stale (fleet withdraw-question {open})",
                slice_units(&clean(&question.text), CHECK_CHARS)
            ));
        }
        self.storage.record_wakes(
            id,
            &[NewWake {
                head: None,
                key: key.clone(),
                rule: WakeRuleName::Rotated,
                event,
                cause: None,
                question_id: None,
                session_id: Some(session.to_string()),
            }],
        )?;
        if self.stands(id)? {
            self.storage.drop_wake(&key)?;
            return Ok(());
        }
        let reset = self
            .panes
            .prompt(
                session.to_string(),
                reset_of(harness).to_string(),
                RESET_TIMEOUT_MS,
                None,
            )
            .await;
        if matches!(
            &reset,
            Ok(PanePromptResult::RuntimeError { code, .. }) if code == runtime_code::AGENT_BLOCKED
        ) {
            self.storage.drop_wake(&key)?;
            // Keep the asked note, unless a question moved during the prompt:
            // then the next sweep asks for the note again.
            if self.question_generation(id) == generation {
                self.remember_ask(
                    id,
                    Asked {
                        session: session.to_string(),
                        asked_at,
                        tokens,
                    },
                )?;
            }
            self.rotate_log(
                id,
                &format!("thread {id}: its pane shows a dialog; the rotation waits"),
            );
            return Ok(());
        }
        if matches!(reset, Ok(PanePromptResult::Paused)) && self.stands(id)? {
            self.storage.drop_wake(&key)?;
            return Ok(());
        }
        let failure = match reset {
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => Some(short(error.message())),
            Ok(PanePromptResult::Paused) => Some("the fleet paused".to_string()),
            Ok(PanePromptResult::RuntimeError { code, message }) => {
                if code == runtime_code::PROMPT_STALLED {
                    None
                } else {
                    Some(format!("{code}: {message}"))
                }
            }
            Ok(PanePromptResult::Settled { status }) => {
                if matches!(status, AgentStatus::Idle | AgentStatus::Done) {
                    None
                } else {
                    Some(format!("it is {}", status.as_str()))
                }
            }
        };
        let mut start = Start::IfFree;
        match failure {
            None => {
                if let Some(failure) =
                    rename_after_reset(&*self.panes, &self.storage, session, harness).await?
                {
                    self.log(&format!(
                        "thread {id}: cannot rename its pane after the reset: {failure}"
                    ));
                }
                self.log(&format!("thread {id} rotated ({size})"));
                let current = self.storage.session(session)?;
                if current.is_some_and(|session| session.ended_at.is_none()) {
                    start = Start::Now;
                }
            }
            Some(failure) => {
                self.log(&format!(
                    "thread {id}: cannot reset its context: {failure}; starting a fresh pane"
                ));
                match self.panes.end(session.to_string()).await {
                    Ok(_) => {}
                    Err(error) if is_storage(&error) => return Err(error),
                    Err(error) => {
                        self.rotate_log(
                            id,
                            &format!("thread {id}: cannot rotate: {}", short(error.message())),
                        );
                        return Ok(());
                    }
                }
            }
        }
        self.rotate_logs.borrow_mut().remove(id);
        self.wake(id, start).await
    }

    pub(super) async fn failed_turn(self: &Rc<Self>, id: &str, turn: &TurnFn) -> CallResult<()> {
        match self.failed_step(id, turn).await {
            Err(error) if is_storage(&error) => Err(error),
            _ => Ok(()),
        }
    }

    pub(super) async fn rotation(
        self: &Rc<Self>,
        id: &str,
        context_size: &ContextSizeFn,
    ) -> CallResult<()> {
        match self.rotate_step(id, context_size).await {
            Ok(()) => Ok(()),
            Err(error) if is_storage(&error) => Err(error),
            Err(error) => {
                if self.halted() {
                    return Ok(());
                }
                self.rotate_log(
                    id,
                    &format!("thread {id}: cannot rotate: {}", short(error.message())),
                );
                Ok(())
            }
        }
    }
}
