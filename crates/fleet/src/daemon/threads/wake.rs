use super::*;
use crate::daemon::orders::{self, drive, pending};
use crate::storage::db::Order;
use futures_util::stream::{FuturesUnordered, StreamExt};

/// What becomes of a wake that says what an order lacks.
enum OrderWake {
    Due,
    /// Its agent waits for an answer of the owner.
    Held,
    /// The order no longer lacks it.
    Over,
}

impl Threads {
    pub(super) fn wake_log(&self, id: &str, line: &str) {
        self.once(&self.wake_logs, id, line, line);
    }

    async fn git_section(&self, thread: &ThreadRecord, args: &[&str]) -> Vec<String> {
        let mut full: Vec<&str> = vec!["-C", &thread.dir];
        full.extend_from_slice(args);
        let output = match self.git(&full).await {
            Ok(output) => truncate_git_output(&output),
            Err(error) => format!("(cannot read: {})", clean(&short(&error))),
        };
        vec![
            format!("$ git {}", args.join(" ")),
            if output.is_empty() {
                "(nothing)".to_string()
            } else {
                output
            },
        ]
    }

    /// The text of a wake, and how many entries of `news` it names. They take the room
    /// that the wake leaves, and never keep it from its agent.
    async fn wake_handoff(
        &self,
        thread: &ThreadRecord,
        project: &ProjectSpec,
        lines: &[String],
        news: Option<&News>,
    ) -> CallResult<(String, usize)> {
        let (memory, older) = served_memory(&self.storage, MemoryScope::Project, &project.slug)?;
        let handoff = thread_handoff_with(
            &self.gated(&Placed::from(thread))?,
            &project.instructions,
            &self.handoff_state(&Placed::from(thread))?,
            &memory,
            older,
            &self.coordinator_label(&thread.id, thread.parent.as_deref())?,
            None,
        );
        let path = note_path(&thread.dir);
        let base = thread.base.as_deref();
        let note = read_note(&path);
        let branch = if let Some(base) = base {
            let mut git = self
                .git_section(thread, &["log", "--oneline", &format!("{base}..HEAD")])
                .await;
            git.extend(
                self.git_section(thread, &["diff", "--stat", &format!("{base}...HEAD")])
                    .await,
            );
            git.extend(self.git_section(thread, &["status", "--short"]).await);
            Some((base, git))
        } else {
            None
        };
        let compose = |lines: &[String]| {
            let head = handoff::wake_head(handoff.clone(), lines);
            let full = handoff::with_note(&head, &path, note.clone(), branch.clone());
            if full.len() <= MAX_PANE_PROMPT_BYTES {
                full
            } else {
                handoff::with_pointer(head, &path, base)
            }
        };
        let text = compose(lines);
        bounded(&text)?;
        let room = MAX_PANE_PROMPT_BYTES - text.len();
        for named in (1..=news.map_or(0, |news| news.most)).rev() {
            let said = news.map(|news| format!("- {}", (news.said)(named)));
            if let Some(line) = said.filter(|line| line.len() < room) {
                return Ok((compose(&[lines, &[line]].concat()), named));
            }
        }
        Ok((text, 0))
    }

    fn review_wake_held(&self, wakes: &[WakeRecord]) -> CallResult<bool> {
        for wake in wakes {
            if let Some(q) = &wake.question_id
                && self.storage.review_choice_held(q)?
            {
                return Ok(true);
            }
            if wake.rule == WakeRuleName::ReviewCommented
                && let Some(pr) = self.storage.thread(&wake.thread)?.and_then(|t| t.pr)
                && self.delegated_url(&pr.url)?
            {
                return Ok(true);
            }
            if let Some((_, ask)) = wake.key.split_once(":asked:")
                && self.storage.review_ask_held(ask)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What becomes of a wake that says what an order lacks, or that its submission was given
    /// back. None for any other.
    fn order_wake(&self, wake: &WakeRecord) -> CallResult<Option<OrderWake>> {
        if let Some((_, order)) = wake.key.split_once(":order-submit:")
            && let Some((order, at)) = order.rsplit_once(':')
        {
            // It is no matter once the order closed or another submission followed it.
            let open = self.storage.open_order_of(&wake.thread)?;
            let facts = self.storage.order_facts(order)?;
            let given_back = at.parse().is_ok_and(|at| pending::given_back(&facts, at));
            let due = given_back && open.is_some_and(|open| open.id == order);
            return Ok(Some(if due { OrderWake::Due } else { OrderWake::Over }));
        }
        let Some((order, at)) = wake
            .key
            .split_once(":order:")
            .and_then(|(_, order)| order.rsplit_once(':'))
        else {
            return Ok(None);
        };
        // It is no matter once the order closed or its agent gave it.
        let facts = self.storage.order_facts(order)?;
        let at = at.parse().unwrap_or(0);
        let due = |open: &Order| open.id == order && drive::still_due(open, &facts, at);
        let Some(open) = self.storage.open_order_of(&wake.thread)?.filter(due) else {
            return Ok(Some(OrderWake::Over));
        };
        // Its owner answers first, as `next` says.
        let state = self
            .storage
            .thread(&wake.thread)?
            .map(|thread| thread.state);
        let asked = orders::question(&self.storage, &open, state)?.is_some();
        Ok(Some(if asked {
            OrderWake::Held
        } else {
            OrderWake::Due
        }))
    }

    /// Whether these wakes, once due, are left to the next sweep: what they tell of can
    /// change while a pane starts or a handoff is read. Those that are over are dropped,
    /// so the text made for all of them is made again without them.
    fn wakes_held(&self, id: &str, wakes: &[WakeRecord]) -> CallResult<bool> {
        if self.mission_held(id)? || self.review_wake_held(wakes)? {
            return Ok(true);
        }
        let mut held = false;
        for wake in wakes {
            match self.order_wake(wake)? {
                Some(OrderWake::Over) => {
                    self.storage.drop_wake(&wake.key)?;
                    held = true;
                }
                Some(OrderWake::Held) => held = true,
                Some(OrderWake::Due) | None => {}
            }
        }
        Ok(held)
    }

    async fn wake_step(self: &Rc<Self>, id: &str) -> CallResult<()> {
        if self.halted() || self.storage.paused()? || self.mission_held(id)? {
            return Ok(());
        }
        self.finish_handover(id).await?;
        let thread = self.storage.thread(id)?;
        let aside = self.put_aside(id)?;
        let mut wakes = Vec::new();
        for wake in self.storage.pending_wakes(id)? {
            if let Some(q) = &wake.question_id {
                if self.storage.retired_review_choice(q, id)? {
                    // Inherited choices are still undelivered. The active batch
                    // will schedule them for its worker on the next sweep.
                    self.storage.drop_wake(&wake.key)?;
                    continue;
                }
                if self.storage.review_choice_held(q)? {
                    continue;
                }
            }
            if wake.rule == WakeRuleName::ReviewCommented
                && let Some(pr) = thread.as_ref().and_then(|t| t.pr.as_ref())
                && self.delegated_url(&pr.url)?
            {
                self.storage.drop_wake(&wake.key)?;
                continue;
            }
            if let Some((_, ask)) = wake.key.split_once(":asked:")
                && self.storage.review_ask_held(ask)?
            {
                if self
                    .storage
                    .review_assignment(ask)?
                    .is_none_or(|b| b.finished.is_some() || b.report.is_some())
                {
                    self.storage.drop_wake(&wake.key)?;
                }
                continue;
            }
            match self.order_wake(&wake)? {
                Some(OrderWake::Over) => {
                    self.storage.drop_wake(&wake.key)?;
                    continue;
                }
                Some(OrderWake::Held) => continue,
                Some(OrderWake::Due) | None => {}
            }
            // Orders drive their own PR checks and reviews via `orders/drive.rs`:
            // PR review comments, passed checks, and failed checks (including optional
            // external bots) never wake an order thread directly.
            let of_order = match wake.rule {
                WakeRuleName::ReviewCommented
                | WakeRuleName::ChecksPassed
                | WakeRuleName::ChecksFailed => self.storage.open_order_of(id)?,
                _ => None,
            };
            if of_order.is_some() {
                self.storage.drop_wake(&wake.key)?;
                continue;
            }
            // Whatever else would give a new turn to an order put aside waits for its
            // owner to take it up, unless somebody speaks to its agent.
            if aside && wake.rule != WakeRuleName::Asked {
                continue;
            }
            // Drop any pending dry-run autofix wakes left over from retired pr-review-watch.
            if wake.key.contains(":autofix:") {
                self.storage.drop_wake(&wake.key)?;
                continue;
            }
            wakes.push(wake);
        }
        let project = thread
            .as_ref()
            .and_then(|thread| self.projects.get(&thread.project));
        let (Some(thread), Some(project)) = (thread, project) else {
            return Ok(());
        };
        if wakes.is_empty() {
            return Ok(());
        }
        if thread.state == ThreadState::Sleeping {
            for session in self.storage.thread_sessions(id)? {
                if session.ended_at.is_none()
                    && !self.is_foreign_session(&session)
                    && !claimed(&wakes, &session.id)
                {
                    self.panes.end(session.id).await?;
                }
            }
        }
        let open = self.open_session(&thread)?;
        let named = match &open {
            None => true,
            Some(open) => wakes
                .iter()
                .any(|wake| wake.session_id.as_deref() == Some(open.id.as_str())),
        };
        let wakes: Vec<_> = if named || thread.state == ThreadState::Sleeping {
            wakes
        } else {
            wakes
                .into_iter()
                .filter(|wake| {
                    matches!(wake.rule, WakeRuleName::JobDone | WakeRuleName::TurnFailed)
                })
                .collect()
        };
        let ours = named || !wakes.is_empty();
        let spoken = wakes.iter().any(|wake| wake.rule == WakeRuleName::Asked);
        if thread.state != ThreadState::Sleeping
            && !(matches!(thread.state, ThreadState::Working | ThreadState::Blocked) && ours)
        {
            return Ok(());
        }
        let dialog = format!(
            "thread {id}: the agent shows a dialog; answer it, then the daemon types the wake"
        );
        let existing_record: Option<SessionRecord> = match &open {
            Some(open) => Some(open.clone()),
            None => self
                .storage
                .thread_sessions(id)?
                .into_iter()
                .find(|entry| entry.ended_at.is_none()),
        };
        if let Some(foreign) = existing_record
            .as_ref()
            .filter(|entry| self.is_foreign_session(entry))
        {
            let owner = foreign.runtime.as_deref().unwrap_or("unknown");
            self.wake_log(
                id,
                &format!(
                    "thread {id}: wake waits while foreign runtime {owner} session {} is still open",
                    foreign.id
                ),
            );
            return Ok(());
        }
        // Every relaunch whose session already started and died before its
        // handoff spent its attempt: a new pane takes a new one, under the cap,
        // whatever wake (a sweep, a job result) asks for it.
        let relaunch = format!("{id}:lost:");
        let mut relaunches = wakes
            .iter()
            .filter(|wake| wake.key.starts_with(&relaunch))
            .peekable();
        if existing_record.is_none()
            && thread.state == ThreadState::Working
            && relaunches.peek().is_some()
            && relaunches.all(|wake| wake.session_id.is_some())
        {
            if self.relaunch_lost(id)? {
                return Ok(());
            }
            return match self.fail(id, "session lost") {
                ThreadError::Failed(_) => Ok(()),
                other => Err(other.into()),
            };
        }
        if existing_record.is_none() && thread.state == ThreadState::Working {
            // A relaunch held through an outage counts from its pane start.
            for wake in wakes
                .iter()
                .filter(|wake| wake.key.starts_with(&relaunch) && wake.session_id.is_none())
            {
                self.storage.touch_wake(&wake.key)?;
            }
        }
        let existing_record = match existing_record {
            Some(entry) if self.moved(&project.slug, &thread, &entry) => {
                self.move_idle(id, entry).await?
            }
            other => other,
        };
        let existing: Option<String> = existing_record.map(|entry| entry.id);
        if let (Some(session), None) = (&existing, &open) {
            self.storage.wake_session(id, session)?;
        }
        let reused = existing.is_some();
        let mut follow_up = None;
        let session = match existing {
            Some(session) => session,
            None => {
                if self.wakes_held(id, &wakes)? {
                    return Ok(());
                }
                self.note_author(&thread)?;
                follow_up = self.follow_up(&project, &thread, &wakes);
                let session_thread = match &follow_up {
                    Some(name) => SessionThread {
                        profile: Some(name.clone()),
                        model: None,
                        effort: None,
                        ..SessionThread::from(&thread)
                    },
                    None => SessionThread::from(&thread),
                };
                let mut label = self.session_label(&thread)?;
                if follow_up.is_some() {
                    label.profile.clone_from(&follow_up);
                    label.follow_up = true;
                }
                self.record_launch(&project.slug, &thread, &mut label);
                let harness = self.harness(&project, &session_thread);
                let request = PaneRequest {
                    label,
                    name: id.to_string(),
                    timeout_ms: start_timeout_ms(&harness),
                    harness,
                    cwd: thread.dir.clone(),
                    agent: None,
                    thread: Some(id.to_string()),
                };
                let started = if spoken {
                    self.panes.start_for(request).await?
                } else {
                    self.panes.start(request).await?
                };
                let (started, blocked) = match started {
                    PaneStartResult::Paused => return Ok(()),
                    PaneStartResult::Failed { error } => {
                        if self.halted() {
                            return Ok(());
                        }
                        let counted = error != RUNTIME_DOWN;
                        let Some(attempts) = counted.then(|| self.start_failed(id)).flatten()
                        else {
                            self.wake_log(id, &format!("thread {id}: cannot wake: {error}"));
                            return Ok(());
                        };
                        let live = self.storage.thread(id)?.is_some_and(|thread| {
                            matches!(
                                thread.state,
                                ThreadState::Sleeping | ThreadState::Working | ThreadState::Blocked
                            )
                        });
                        if live
                            && let ThreadError::Call(error) = self.fail(
                                id,
                                &format!(
                                    "cannot start its session after {attempts} attempts: {error}"
                                ),
                            )
                        {
                            return Err(error);
                        }
                        return Ok(());
                    }
                    PaneStartResult::Started { session_id } => (session_id, false),
                    PaneStartResult::Blocked { session_id } => (session_id, true),
                };
                self.storage.wake_session(id, &started)?;
                if blocked {
                    self.wake_log(id, &dialog);
                    return Ok(());
                }
                started
            }
        };
        let state = self.panes.state(session.clone()).await?;
        if state == PaneStatus::Agent(AgentStatus::Blocked) {
            self.wake_log(id, &dialog);
            return Ok(());
        }
        if state == PaneStatus::Gone {
            self.wake_logs.borrow_mut().remove(id);
            self.panes.end(session).await?;
            return Ok(());
        }
        if !restful(state) {
            return Ok(());
        }
        let news = self.news.borrow().clone();
        let news = match news {
            Some(news) => news(id.to_string()).await,
            None => None,
        };
        let harness = self
            .storage
            .session(&session)?
            .map_or(String::new(), |session| session.harness);
        if reused && reads_input(&harness) {
            let busy = input_guard(&*self.panes, &harness, &session, "thread").await?;
            if let Some(busy) = busy {
                self.wake_log(id, &format!("thread {id}: the wake waits: {busy}"));
                return Ok(());
            }
        }
        let events: Vec<String> = wakes.iter().map(|wake| wake.event.clone()).collect();
        let (mut lines, shown) = wake_lines(&events);
        let purged = self
            .jobs
            .borrow()
            .as_ref()
            .is_some_and(|jobs| jobs.needs_cache_setup(id) && !jobs.cache_setup_running(id));
        let setup = setup_of(&project, &thread).filter(|_| purged);
        if setup.is_some() {
            self.seed_env(&thread, &project.worktree).await;
            lines.insert(0, "Fleet removed regenerable caches while this thread slept. Fleet runs the project setup now. Wait for its job result before using the dependencies.".into());
        } else if purged {
            lines.insert(0, "Fleet removed regenerable caches while this thread slept, and the project no longer has a setup to rebuild them. Reinstall the dependencies before using them.".into());
        }
        let (text, named) = self
            .wake_handoff(&thread, &project, &lines, news.as_ref())
            .await?;
        if self.wakes_held(id, &wakes)? {
            return Ok(());
        }
        // `prompt` looks again whether the order was put aside, `say` does not.
        let typed = if spoken {
            self.panes
                .say(session.clone(), text, HANDOFF_TIMEOUT_MS, Some(false))
                .await?
        } else {
            self.panes
                .prompt(session.clone(), text, HANDOFF_TIMEOUT_MS, Some(false))
                .await?
        };
        match typed {
            PanePromptResult::Paused => return Ok(()),
            PanePromptResult::RuntimeError { code, message } => {
                self.wake_log(id, &format!("thread {id}: cannot wake: {code}: {message}"));
                return Ok(());
            }
            PanePromptResult::Settled { .. } => {}
        }
        if let Some(news) = news.filter(|_| named > 0) {
            (news.typed)(named);
        }
        let ids: Vec<i64> = wakes.iter().map(|wake| wake.id).collect();
        let delivered: Vec<i64> = wakes.iter().take(shown).map(|wake| wake.id).collect();
        let next = if self.storage.open_thread_question(id)?.is_none() {
            ThreadState::Working
        } else {
            ThreadState::Blocked
        };
        if let Some(setup) = setup {
            self.start_setup(&thread, setup);
        } else if purged && let Some(jobs) = self.jobs.borrow().as_ref() {
            jobs.clear_cache_purge(id);
        }
        self.storage
            .finish_wake(id, &ids, &delivered, &session, next)?;
        self.wake_logs.borrow_mut().remove(id);
        self.start_failures.borrow_mut().remove(id);
        self.idle.borrow_mut().remove(id);
        for wake in &wakes {
            if let Some(question) = &wake.question_id {
                self.not_typed.borrow_mut().remove(question);
            }
        }
        let rules: BTreeSet<&str> = wakes.iter().map(|wake| wake.rule.as_str()).collect();
        let on = follow_up.map_or(String::new(), |name| format!(" on profile {name}"));
        self.log(&format!(
            "thread {id} woken: {}{on}",
            rules.into_iter().collect::<Vec<_>>().join(", ")
        ));
        Ok(())
    }

    /// Whether the mode switch changes the launch of `session` of `thread`.
    fn moved(&self, project: &str, thread: &ThreadRecord, session: &SessionRecord) -> bool {
        self.moves
            .as_ref()
            .is_some_and(|moves| moves.thread(session, project, &SessionThread::from(thread)))
    }

    /// Ends the affected `session` when its pane is idle, so the wake starts
    /// a fresh one under the active mode; a busy pane, or one with typed
    /// input or background work, is kept for now.
    async fn move_idle(
        &self,
        id: &str,
        session: SessionRecord,
    ) -> CallResult<Option<SessionRecord>> {
        match self.panes.state(session.id.clone()).await? {
            PaneStatus::Agent(AgentStatus::Idle | AgentStatus::Done)
                if !self.just_asked(id, &session)? =>
            {
                if reads_input(&session.harness)
                    && let Some(block) =
                        reset_block(&*self.panes, &session.harness, &session.id, "thread").await?
                {
                    let why = match block {
                        ScreenBlock::Unreadable(why) => why,
                        ScreenBlock::InputNotEmpty => "its input is not empty".to_string(),
                        ScreenBlock::Background(work) => format!("it runs {work}"),
                    };
                    self.log(&format!(
                        "thread {id}: session {} kept until the next wake: {why}",
                        session.id
                    ));
                    return Ok(Some(session));
                }
                self.panes.end(session.id.clone()).await?;
                self.log(&format!(
                    "thread {id}: session {} ends: the mode switch changes its launch",
                    session.id
                ));
                Ok(None)
            }
            _ => Ok(Some(session)),
        }
    }

    /// The project's follow-up profile, for a new session whose wakes all
    /// come from its PR, on a thread that runs that profile's kind and
    /// usage-limit family (a named one, not `pi`) and is not on a
    /// usage-limit fallback: a limit hit on the follow-up then marks the
    /// family the thread runs.
    fn follow_up(
        &self,
        project: &ProjectSpec,
        thread: &ThreadRecord,
        wakes: &[WakeRecord],
    ) -> Option<String> {
        let name = project.follow_up_profile.as_ref()?;
        let base = thread
            .profile
            .as_ref()
            .and_then(|name| self.profiles.get(name))
            .unwrap_or(&project.thread_harness);
        let from_pr = wakes.iter().all(|wake| {
            matches!(
                wake.rule,
                WakeRuleName::ReviewCommented
                    | WakeRuleName::ChecksFailed
                    | WakeRuleName::ChecksPassed
            )
        });
        let follow = self.profiles.get(name)?;
        let own = self.thread_family(thread)?;
        (from_pr
            && thread.primary_profile.is_none()
            && follow.kind == thread.harness.unwrap_or(base.kind)
            && own != "pi"
            && profile_family(follow) == own)
            .then(|| name.clone())
    }

    /// Wakes the threads that wait for it beside the sweep, so an agent that is
    /// slow to start holds neither the sweep nor the other threads. A daemon
    /// stop waits for the wakes that began.
    pub(super) fn wake_waiting(self: &Rc<Self>) -> Done {
        let this = Rc::clone(self);
        let done = spawn_eager(async move {
            let (mut wakes, mut tried) = (FuturesUnordered::new(), HashSet::new());
            loop {
                match this.next_wakes(&mut tried) {
                    Ok(next) => wakes.extend(next),
                    Err(error) => this.report(&error),
                }
                if wakes.next().await.is_none() {
                    return;
                }
            }
        });
        self.track(&done);
        done
    }

    /// The wakes that fit in the free slots, in the order of the sweep, except
    /// that a thread whose last start failed goes after the others. A thread
    /// is held from here on, and one that finds no slot is not.
    fn next_wakes<'a>(
        self: &'a Rc<Self>,
        tried: &mut HashSet<String>,
    ) -> CallResult<Vec<impl Future<Output = ()> + use<'a>>> {
        let mut next = Vec::new();
        if self.halted() || self.storage.paused()? {
            return Ok(next);
        }
        let mut waiting = self.storage.waking_threads()?;
        self.untried
            .borrow_mut()
            .retain(|id| waiting.iter().any(|thread| thread.id == *id));
        waiting.sort_by_key(|thread| self.start_failures.borrow().contains_key(&thread.id));
        for thread in waiting {
            if tried.contains(&thread.id) || self.inflight.borrow().contains(&thread.id) {
                continue;
            }
            let Ok(slot) = self.wake_slots.try_acquire() else {
                self.untried.borrow_mut().insert(thread.id);
                continue;
            };
            let hold = self.hold(&thread.id);
            tried.insert(thread.id);
            next.push(async move {
                let mut woken = self.wake_in_slot(&hold.id).await;
                if woken.is_ok() {
                    woken = self.finish_unwoken(&hold.id).await;
                }
                drop(hold);
                drop(slot);
                if let Err(error) = woken {
                    self.report(&error);
                }
            });
        }
        Ok(next)
    }

    /// Ends a held thread that is done and whose agent did not start. The sweep
    /// cannot: it finds the thread held by its next try each time.
    async fn finish_unwoken(self: &Rc<Self>, id: &str) -> CallResult<()> {
        if self.halted() || self.storage.paused()? || self.storage.pending_wakes(id)?.is_empty() {
            return Ok(());
        }
        let done = self.storage.done_threads()?;
        match done.iter().find(|thread| thread.id == id) {
            Some(thread) => self.finish(thread).await,
            None => Ok(()),
        }
    }

    /// Runs the recorded wakes of a held thread, or leaves them to the sweep
    /// when `start` finds no free slot.
    pub(super) async fn wake(self: &Rc<Self>, id: &str, start: Start) -> CallResult<()> {
        let slot = self.wake_slots.try_acquire();
        if slot.is_err() && start == Start::IfFree {
            self.untried.borrow_mut().insert(id.to_string());
            return Ok(());
        }
        self.wake_in_slot(id).await
    }

    /// A wake that a pause of Fleet stopped, before its start or during it, was
    /// not tried. One held for its own thread only, by its mission or its order,
    /// was: such a hold can last, and nothing else waits for it.
    async fn wake_in_slot(self: &Rc<Self>, id: &str) -> CallResult<()> {
        self.untried.borrow_mut().remove(id);
        let woken = self.wake_step(id).await;
        if self.storage.paused()? && !self.storage.pending_wakes(id)?.is_empty() {
            self.untried.borrow_mut().insert(id.to_string());
        }
        match woken {
            Ok(()) => Ok(()),
            Err(error) if is_storage(&error) => Err(error),
            Err(error) => {
                if self.halted() {
                    return Ok(());
                }
                self.wake_log(
                    id,
                    &format!("thread {id}: cannot wake: {}", short(error.message())),
                );
                Ok(())
            }
        }
    }

    /// A successful size read ends an unreadable-size streak, so the same
    /// cause logs again if it returns. Other rotation lines keep their dedup.
    pub(super) fn forget_unreadable_size(&self, id: &str) {
        let mut logs = self.rotate_logs.borrow_mut();
        if logs
            .get(id)
            .is_some_and(|seen| seen.starts_with(UNREADABLE_SIZE_KEY))
        {
            logs.remove(id);
        }
    }
}
