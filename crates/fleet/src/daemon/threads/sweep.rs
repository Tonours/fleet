use super::feedback::{ci_checks, ci_key, waiting_after};
use super::pulls::{KnownPr, PRS_PER_READ, PrReading, same_answer};
use super::*;
use crate::storage::db::SlackReviewExecutor;
use std::time::Instant;

/// What a call shared with other threads says of one thread's PR.
struct Shared {
    known: KnownPr,
    reading: PrReading,
    /// The error is GitHub out of reach, which says the same of the whole group.
    answer: Result<Option<GhPr>, String>,
    started: i64,
    answered: Instant,
}

/// How long an answer counts. The threads settled before one can take a while.
const ANSWER_AGE: Duration = Duration::from_secs(2);

impl Shared {
    fn is_old(&self) -> bool {
        self.answered.elapsed() > ANSWER_AGE
    }
}

/// Sweeps without a failed group before the next ones get larger.
const CALM_SWEEPS: u32 = 10;

impl Threads {
    async fn pr_sweep_with(self: &Rc<Self>, gh: &str) -> CallResult<()> {
        let threads = self.storage.pr_threads()?;
        self.pr_reads
            .borrow_mut()
            .retain(|id, _| threads.iter().any(|thread| &thread.id == id));
        self.last_answer
            .borrow_mut()
            .retain(|id, _| threads.iter().any(|thread| &thread.id == id));
        let calm = self.calm_sweeps.replace(self.calm_sweeps.get() + 1);
        if calm == CALM_SWEEPS {
            self.calm_sweeps.set(0);
            let limit = self.prs_per_read.get().max(1) * 2;
            self.prs_per_read.set(PRS_PER_READ.min(limit));
        }
        let mut tried = HashSet::new();
        let mut settled = HashSet::new();
        for (index, thread) in threads.iter().enumerate() {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if settled.contains(&thread.id) || super::super::gh::paused() || !self.due(thread)? {
                continue;
            }
            let known = self.known_from(&threads[index..], &mut tried).await?;
            if self.reads_stopped()? {
                continue;
            }
            let answers = self.read_together(known, gh).await?;
            settled.extend(self.settle_shared(answers).await?);
            if settled.contains(&thread.id) || self.reads_stopped()? || !self.due(thread)? {
                continue;
            }
            if let Some(recorded) = &thread.branch {
                self.refresh_pull(thread, recorded, gh).await?;
            }
        }
        Ok(())
    }

    fn due(&self, thread: &ThreadRecord) -> CallResult<bool> {
        Ok(thread.branch.is_some() && !self.engaged(&thread.id) && !self.quiet(thread)?)
    }

    /// The threads one call can read, starting with the first one. Empty when
    /// that one needs a read of its own: it goes before the threads after it.
    /// A sweep looks at each thread once, so it makes at most one more call per
    /// group than a sweep that reads every thread alone.
    async fn known_from(
        &self,
        threads: &[ThreadRecord],
        tried: &mut HashSet<String>,
    ) -> CallResult<Vec<(ThreadRecord, KnownPr)>> {
        let mut known = Vec::new();
        if threads
            .first()
            .is_none_or(|first| tried.contains(&first.id))
        {
            return Ok(known);
        }
        for thread in threads {
            if known.len() == self.prs_per_read.get() {
                break;
            }
            if tried.contains(&thread.id) || !self.due(thread)? {
                continue;
            }
            tried.insert(thread.id.clone());
            match self.shareable(thread).await? {
                Some(pull) => known.push((thread.clone(), pull)),
                None if known.is_empty() => break,
                None => {}
            }
        }
        Ok(known)
    }

    /// The PR of a thread that only has to hear whether that PR changed, or
    /// the branch of one that has none.
    async fn shareable(&self, thread: &ThreadRecord) -> CallResult<Option<KnownPr>> {
        let Some(known) = self.known_pr(thread)? else {
            return self.bare_branch(thread).await;
        };
        let last = self.last_answer.borrow().get(&thread.id).cloned();
        if last.is_none() && self.storage.last_ci_read(&thread.id)?.is_none() {
            return Ok(None);
        }
        if self.acts_on(&self.pr_reading(thread)?, last.as_ref())? {
            return Ok(None);
        }
        Ok(self.still_followed(&known).await.then_some(known))
    }

    fn reads_stopped(&self) -> CallResult<bool> {
        Ok(self.halted() || self.storage.paused()? || super::super::gh::paused())
    }

    /// Reads the PRs of `group` with one GitHub call, and returns the answers
    /// in the same order. No thread is held during the call.
    async fn read_together(
        &self,
        group: Vec<(ThreadRecord, KnownPr)>,
        gh: &str,
    ) -> CallResult<Vec<(ThreadRecord, Shared)>> {
        if group.len() < 2 {
            return Ok(Vec::new());
        }
        let started = now_ms();
        let mut readings = Vec::new();
        for (thread, _) in &group {
            readings.push(self.pr_reading(thread)?);
        }
        let answers = match self.ask_together(&group, &readings, gh).await {
            Ok(answers) => answers.into_iter().map(|pr| pr.map(Ok)).collect::<Vec<_>>(),
            Err(error) if super::super::gh::unreachable(&error) => {
                // The first line is the command, which names the other PRs.
                let said = error.split_once('\n').map_or(&*error, |(_, said)| said);
                group.iter().map(|_| Some(Err(said.to_string()))).collect()
            }
            Err(_) => {
                self.prs_per_read.set(group.len() / 2);
                self.calm_sweeps.set(0);
                return Ok(Vec::new());
            }
        };
        let answered = Instant::now();
        let shared = group.into_iter().zip(readings).zip(answers);
        Ok(shared
            .filter_map(|(((thread, known), reading), answer)| {
                let shared = Shared {
                    known,
                    reading,
                    answer: answer?,
                    started,
                    answered,
                };
                Some((thread, shared))
            })
            .collect())
    }

    /// Settles the thread with the answer it shares with others, when it still
    /// counts: the thread is as it was asked, was not read since, and follows
    /// its branch in the same repository. The answer can only confirm the last
    /// read of the thread, from the database after a start: it is read alone
    /// again for anything else. An outage that the shared call met also counts
    /// as the read of the thread.
    async fn settle_shared(&self, answers: Vec<(ThreadRecord, Shared)>) -> CallResult<Vec<String>> {
        let mut followed = Vec::new();
        for (thread, shared) in answers {
            if self.still_followed(&shared.known).await {
                followed.push((thread, shared));
            }
        }
        if followed.is_empty() {
            return Ok(Vec::new());
        }

        let recorded = self.storage.snapshot(true, || {
            let mut recorded = Vec::new();
            if followed[0].1.is_old() {
                return Ok(recorded);
            }
            for (thread, shared) in followed {
                if self.accepts_shared(&thread, &shared)?
                    && let Some(observed) =
                        self.record_pr(&thread, &shared.reading, &shared.answer)?
                {
                    recorded.push((thread, shared, observed));
                }
            }
            Ok::<_, CallError>(recorded)
        })?;

        let mut settled = Vec::new();
        for (thread, shared, recorded) in recorded {
            self.report_pr_read(&thread, &shared.answer);
            if recorded {
                self.note_read(&thread.id, shared.started);
                if let Ok(Some(pr)) = shared.answer {
                    self.last_answer
                        .borrow_mut()
                        .entry(thread.id.clone())
                        .or_insert(pr);
                }
            }
            settled.push(thread.id);
        }
        Ok(settled)
    }

    fn accepts_shared(&self, thread: &ThreadRecord, shared: &Shared) -> CallResult<bool> {
        let Shared {
            known,
            reading,
            answer,
            started,
            ..
        } = shared;
        if let Ok(Some(pr)) = answer {
            let last = self.last_answer.borrow().get(&thread.id).cloned();
            let confirms = match last {
                Some(last) => same_answer(&last, pr),
                None => self.same_as_stored(&reading.current, pr)?,
            };
            if !confirms || self.acts_on(reading, Some(pr))? {
                return Ok(false);
            }
        }
        let read_since = self
            .pr_reads
            .borrow()
            .get(&thread.id)
            .is_some_and(|read| read > started);
        Ok(!read_since
            && !self.halted()
            && !self.storage.paused()?
            && !self.engaged(&thread.id)
            && self.still_asks(thread, known, reading)?
            && (answer.is_err() || !self.storage.ci_read_after(&thread.id, &reading.read_at)?))
    }

    /// Whether the answer says what the last daemon stored of the thread's PR.
    /// What it did not store asks for a wake, or for nothing.
    fn same_as_stored(&self, thread: &ThreadRecord, pr: &GhPr) -> CallResult<bool> {
        let (Some(known), Some(seen)) = (&thread.pr, self.storage.last_ci_read(&thread.id)?) else {
            return Ok(false);
        };
        let same_pr = known.number == pr.number
            && known.url == pr.url
            && known.state == pr.state
            && ci_key(pr).as_ref() == Some(&seen.pr);
        Ok(same_pr
            && seen.head == pr.head_ref_oid
            && seen.keeps(ci_checks(pr))
            && known.waiting == waiting_after(Some(known), pr))
    }

    /// Whether the thread has something to do with the PR even when it did not
    /// change: fall asleep, or wake. Without a PR, only what Fleet already knows
    /// counts.
    fn acts_on(&self, reading: &PrReading, pr: Option<&GhPr>) -> CallResult<bool> {
        let thread = &reading.current;
        if reading.awake_now {
            return Ok(self.idle_enough(thread).is_some());
        }
        let slept_at = thread.slept_at.as_deref();
        let project = self.project_of(thread)?;
        let wakes = pr.zip(project).is_some_and(|(pr, project)| {
            !review_wake_candidates(pr, slept_at, &project).is_empty()
                || !pr_wakes(&thread.id, slept_at, pr, &project, &HashSet::new()).is_empty()
        });
        Ok(wakes || !self.storage.pending_wakes(&thread.id)?.is_empty())
    }

    /// Whether the thread, read again now, asks for the same PR from the same place.
    fn still_asks(
        &self,
        thread: &ThreadRecord,
        known: &KnownPr,
        asked: &PrReading,
    ) -> CallResult<bool> {
        let now = self.pr_reading(thread)?;
        Ok(asked.same_as(&now)
            && known
                .checkout
                .as_ref()
                .is_none_or(|checkout| *checkout == now.cwd))
    }

    fn note_read(&self, id: &str, at: i64) {
        self.pr_reads.borrow_mut().insert(id.to_string(), at);
    }

    pub(crate) async fn refresh_proof_link(
        self: &Rc<Self>,
        thread: &ThreadRecord,
    ) -> CallResult<bool> {
        if self.halted()
            || self.storage.paused()?
            || self.mission_held(&thread.id)?
            || super::super::gh::paused()
            || self.engaged(&thread.id)
        {
            return Ok(false);
        }
        let (Some(branch), Some(gh)) = (&thread.branch, &self.gh) else {
            return Ok(false);
        };
        self.refresh_pull(thread, branch, gh).await?;
        Ok(true)
    }

    async fn refresh_pull(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        recorded: &str,
        gh: &str,
    ) -> CallResult<()> {
        self.held(&thread.id, async {
            let branch = self.follow_branch(thread, recorded, gh).await?;
            if super::super::gh::paused() {
                return Ok(());
            }
            let reading = self.pr_reading(thread)?;
            let answer = self.ask_alone(&branch, &reading, gh).await;
            let alone = answer.as_ref().ok().cloned().flatten();
            if self.settle_pr(thread, &branch, gh, reading, answer).await? {
                self.note_read(&thread.id, now_ms());
                let mut known = self.last_answer.borrow_mut();
                match alone {
                    Some(pr) => known.insert(thread.id.clone(), pr),
                    None => known.remove(&thread.id),
                };
            }
            Ok::<(), CallError>(())
        })
        .await
    }

    fn quiet(&self, thread: &ThreadRecord) -> CallResult<bool> {
        let now = now_ms();
        Ok(thread.state == ThreadState::Sleeping
            && thread
                .pr
                .as_ref()
                .is_some_and(|pr| pr.waiting.as_deref() != Some("checks running"))
            && self.storage.pending_wakes(&thread.id)?.is_empty()
            && self
                .pr_reads
                .borrow()
                .get(&thread.id)
                .is_some_and(|read| now - read < self.quiet_pr_ms))
    }

    async fn follow_branch(
        &self,
        thread: &ThreadRecord,
        recorded: &str,
        gh: &str,
    ) -> CallResult<String> {
        let kept = Ok(recorded.to_string());
        if self.storage.thread_pr_target(&thread.id)?.is_some()
            || thread.repo.is_none()
            || thread
                .pr
                .as_ref()
                .is_some_and(|pr| pr.state == PrState::Open)
            || !std::path::Path::new(&thread.dir).is_dir()
        {
            return kept;
        }
        let Some(head) = self.head_branch(&thread.dir).await else {
            return kept;
        };
        if head == recorded || !super::super::prs::safe_branch(&head) {
            return kept;
        }
        let open = self
            .gh_read(
                gh,
                &[
                    "pr", "list", "--head", &head, "--state", "open", "--json", PR_FIELDS,
                    "--limit", "100",
                ],
                &thread.dir,
            )
            .await
            .and_then(|output| thread_pr(&output));
        if !matches!(open, Ok(Some(pr)) if pr.state == PrState::Open) {
            return kept;
        }
        if self.head_branch(&thread.dir).await.as_deref() != Some(head.as_str()) {
            return kept;
        }
        if self.storage.threads_on_branch(&head)?.iter().any(|other| {
            other.id != thread.id
                && other.state != ThreadState::Resolved
                && other.repo == thread.repo
        }) {
            return kept;
        }
        self.storage.set_thread_branch(&thread.id, &head)?;
        self.log(&format!("thread {} follows branch {head}", thread.id));
        Ok(head)
    }

    pub(super) async fn head_branch(&self, dir: &str) -> Option<String> {
        let head = self
            .git(&["-C", dir, "symbolic-ref", "--quiet", "--short", "HEAD"])
            .await
            .ok()?;
        Some(js_trim(&head).to_string())
    }

    pub async fn pr_sweep(self: &Rc<Self>) -> CallResult<()> {
        match self.gh.clone() {
            None => Ok(()),
            Some(gh) => self.pr_sweep_with(&gh).await,
        }
    }

    /// One sweep, and the wakes it started to their end.
    pub async fn sweep(self: &Rc<Self>) -> CallResult<()> {
        let mut wakes = Done::finished();
        let swept = self.sweep_beside(&mut wakes).await;
        wakes.wait().await;
        swept
    }

    /// One sweep. It leaves the wakes it started to `wakes`.
    async fn sweep_beside(self: &Rc<Self>, wakes: &mut Done) -> CallResult<()> {
        let _sweep_states = self.panes.begin_sweep();
        self.expire_handovers()?;
        let paused = self.storage.paused()?;
        if !self.cache_trash_recovered.get() {
            self.recover_cache_trash()?;
            let waiting = self.storage.waking_threads()?;
            let ids = waiting.into_iter().map(|thread| thread.id);
            self.untried.borrow_mut().extend(ids);
            self.cache_trash_recovered.set(true);
        }
        if paused {
            self.idle.borrow_mut().clear();
            self.resting.borrow_mut().clear();
            return Ok(());
        }
        for thread in self.storage.starting_threads()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.inflight.borrow().contains(&thread.id) {
                continue;
            }
            let Some(current) = self
                .storage
                .thread(&thread.id)?
                .filter(|current| current.state == ThreadState::Starting)
            else {
                continue;
            };
            match self.held(&thread.id, self.tend(&current)).await {
                Ok(()) => {}
                Err(error) if error.is_storage() => return Err(error.into()),
                Err(ThreadError::Failed(_)) => continue,
                Err(error) => {
                    let text = short(error.message());
                    self.once(
                        &self.last_errors,
                        &thread.id,
                        &text,
                        &format!("thread {}: {text}", thread.id),
                    );
                }
            }
        }
        for thread in self.storage.handing_over()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.inflight.borrow().contains(&thread.id) {
                continue;
            }
            let finished = self
                .held(&thread.id, async {
                    self.finish_handover(&thread.id).await?;
                    self.wake(&thread.id, Start::IfFree).await
                })
                .await;
            match finished {
                Ok(()) => {}
                Err(error) if is_storage(&error) => return Err(error),
                Err(error) => self.wake_log(
                    &thread.id,
                    &format!(
                        "thread {}: cannot end its session for the handover: {}",
                        thread.id,
                        short(error.message())
                    ),
                ),
            }
        }
        self.asleep_panes().await?;
        for (thread, question) in self.storage.undelivered_answers()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.inflight.borrow().contains(&thread) {
                continue;
            }
            self.held(&thread, self.type_answer(&question, &thread, Start::IfFree))
                .await?;
        }
        let asks = self.storage.thread_asks(&iso_string(now_ms()))?;
        self.resting.borrow_mut().retain(|id, resting| {
            let to = format!("{THREAD_ASK}{id}");
            !resting.wanted.is_closed() && asks.iter().any(|ask| ask.to == to)
        });
        for ask in asks {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            let id = ask.to[THREAD_ASK.len()..].to_string();
            if self.inflight.borrow().contains(&id) {
                continue;
            }
            self.held(&id, self.type_ask(&ask, &id, Start::IfFree))
                .await?;
        }
        self.wake_limited_sleepers()?;
        self.apply_handovers().await?;
        self.return_primaries().await?;
        self.relay_pass().await?;
        self.lose_sessions().await?;
        *wakes = self.wake_waiting();
        if self.context_size.is_some() || self.turn.is_some() {
            for thread in self.storage.rotating_threads()? {
                if self.halted() || self.storage.paused()? {
                    return Ok(());
                }
                if self.engaged(&thread.id) {
                    continue;
                }
                if let Some(turn) = self.turn.clone() {
                    self.held(&thread.id, self.failed_turn(&thread.id, &turn))
                        .await?;
                }
                if let Some(context_size) = self.context_size.clone() {
                    self.held(&thread.id, self.rotation(&thread.id, &context_size))
                        .await?;
                }
            }
        }
        for thread in self.storage.done_threads()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.engaged(&thread.id) {
                continue;
            }
            self.held(&thread.id, self.finish(&thread)).await?;
        }
        if self.gh.is_some() {
            self.watch().await?;
            self.panes.clear_sweep();
        }
        self.clean_kept().await?;
        self.workers().await?;
        self.coordinators().await?;
        self.queue_tick();
        Ok(())
    }

    /// A `working` thread with no open session on 2 sweeps in a row is
    /// relaunched, up to `LOST_RELAUNCHES` times a day, then fails with
    /// `session lost`. A step in flight, a handover or a pending wake other
    /// than a relaunch holds it; a handover restarts it.
    async fn lose_sessions(self: &Rc<Self>) -> CallResult<()> {
        if self.halted() || self.storage.paused()? {
            return Ok(());
        }
        let mut seen = HashSet::new();
        for thread in self.storage.working_threads()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            seen.insert(thread.id.clone());
            if self.stands(&thread.id)?
                || self.inflight.borrow().contains(&thread.id)
                || thread.done_at.is_some()
                || thread.handover_from.is_some()
                || self.holding_wake(&thread.id)?
                || self.open_session(&thread)?.is_some()
            {
                self.lost.borrow_mut().remove(&thread.id);
                continue;
            }
            let count = {
                let mut lost = self.lost.borrow_mut();
                let count = lost.entry(thread.id.clone()).or_insert(0);
                *count += 1;
                *count
            };
            if count < 2 {
                continue;
            }
            self.lost.borrow_mut().remove(&thread.id);
            self.held(&thread.id, async {
                match self.storage.thread(&thread.id)? {
                    Some(now) if now.state == ThreadState::Working => {
                        // No pane starts outside a configured project.
                        if self.open_session(&now)?.is_some()
                            || self.projects.get(&now.project).is_some()
                                && self.relaunch_lost(&thread.id)?
                        {
                            return Ok(());
                        }
                        match self.fail(&thread.id, "session lost") {
                            ThreadError::Failed(_) => Ok(()),
                            other => Err(other.into()),
                        }
                    }
                    _ => CallResult::Ok(()),
                }
            })
            .await?;
        }
        self.lost.borrow_mut().retain(|id, _| seen.contains(id));
        Ok(())
    }

    /// A pending relaunch does not hold the thread, so a relaunch whose new
    /// session dies before its handoff still counts toward the cap.
    fn holding_wake(&self, id: &str) -> CallResult<bool> {
        let relaunch = format!("{id}:lost:");
        Ok(self
            .storage
            .pending_wakes(id)?
            .iter()
            .any(|wake| !wake.key.starts_with(&relaunch)))
    }

    /// Records a wake that gives a lost session's thread a new session, unless
    /// it already had `LOST_RELAUNCHES` of them in the window. A pending Slack review
    /// gets none: it starts again by itself, once GitHub was read for a verdict.
    pub(super) fn relaunch_lost(&self, id: &str) -> CallResult<bool> {
        if self.storage.slack_review(id)?.is_some_and(|review| {
            review.reaction == "pending"
                && !review.own
                && review.executor == SlackReviewExecutor::Thread
        }) {
            return Ok(false);
        }
        let since = iso_string(now_ms() - LIMIT_WINDOW_MS);
        let prefix = format!("{id}:lost:");
        // A relaunch no pane started for yet (the runtime is down, a start
        // failed) still stands: it is woken again, not charged twice.
        if self
            .storage
            .pending_wakes(id)?
            .iter()
            .any(|wake| wake.key.starts_with(&prefix) && wake.session_id.is_none())
        {
            return Ok(true);
        }
        let recent = self
            .storage
            .cause_wakes(id, WakeRuleName::Resumed, Some(&since), 50)?
            .iter()
            .filter(|wake| wake.key.starts_with(&prefix))
            .count();
        if recent >= LOST_RELAUNCHES {
            return Ok(false);
        }
        self.storage.record_wakes(
            id,
            &[NewWake {
                head: None,
                key: format!("{prefix}{}", ulid(now_ms())),
                rule: WakeRuleName::Resumed,
                event: LOST_EVENT.to_string(),
                cause: None,
                question_id: None,
                session_id: None,
            }],
        )?;
        self.log(&format!(
            "thread {id}: its session was lost; relaunching it ({} of {LOST_RELAUNCHES} in a day)",
            recent + 1
        ));
        Ok(true)
    }

    pub(super) fn tick(self: &Rc<Self>) {
        if self.sweeping.borrow().is_some() || self.stopped.get() {
            return;
        }
        let this = Rc::clone(self);
        let done = spawn_eager(async move {
            if let Err(error) = this.sweep_beside(&mut Done::finished()).await {
                this.report(&error);
            }
            *this.sweeping.borrow_mut() = None;
        });
        if !done.is_done() {
            *self.sweeping.borrow_mut() = Some(done);
        }
    }

    pub(super) fn pr_tick(self: &Rc<Self>, gh: &str) {
        if self.pr_sweeping.borrow().is_some() || self.stopped.get() {
            return;
        }
        let this = Rc::clone(self);
        let gh = gh.to_string();
        let done = spawn_eager(async move {
            if let Err(error) = this.pr_sweep_with(&gh).await {
                this.report(&error);
            }
            *this.pr_sweeping.borrow_mut() = None;
        });
        if !done.is_done() {
            *self.pr_sweeping.borrow_mut() = Some(done);
        }
    }

    async fn sleep_paused(self: &Rc<Self>, id: &str, session_id: &str) -> CallResult<()> {
        let thread = self.storage.thread(id)?;
        let Some(thread) = thread
            .filter(|thread| matches!(thread.state, ThreadState::Working | ThreadState::Blocked))
        else {
            return Ok(());
        };
        if self
            .open_session(&thread)?
            .map(|session| session.id)
            .as_deref()
            != Some(session_id)
        {
            return Ok(());
        }
        if let Err(error) = self.panes.end(session_id.to_string()).await {
            if is_storage(&error) {
                return Err(error);
            }
            if self
                .storage
                .session(session_id)?
                .is_some_and(|session| session.ended_at.is_none())
            {
                self.stay_awake(
                    id,
                    &format!(
                        "thread {id}: cannot close its session after the pause: {}",
                        short(error.message())
                    ),
                );
                return Ok(());
            }
        }
        self.awake.borrow_mut().remove(id);
        self.idle.borrow_mut().remove(id);
        let slept = self.storage.sleep_interrupted(
            id,
            &NewWake {
                head: None,
                key: format!("{id}:resumed:{session_id}"),
                rule: WakeRuleName::Resumed,
                event: RESUMED_EVENT.to_string(),
                cause: None,
                question_id: None,
                session_id: None,
            },
        )?;
        if slept {
            self.log(&format!("thread {id} sleeping: interrupted by the pause"));
        }
        Ok(())
    }

    async fn interrupted_run(
        self: &Rc<Self>,
        ids: impl std::future::Future<Output = Vec<String>>,
    ) -> CallResult<()> {
        for session_id in ids.await {
            let Some(id) = self
                .storage
                .session(&session_id)?
                .and_then(|session| session.thread)
            else {
                continue;
            };
            if self.inflight.borrow().contains(&id) {
                if !self.pausing.borrow().contains(&id) {
                    self.stay_awake(
                        &id,
                        &format!(
                            "thread {id} stays awake: busy with another step when the fleet paused"
                        ),
                    );
                }
                continue;
            }
            self.pausing.borrow_mut().insert(id.clone());
            let slept = self.held(&id, self.sleep_paused(&id, &session_id)).await;
            self.pausing.borrow_mut().remove(&id);
            slept?;
        }
        Ok(())
    }

    pub fn interrupted(
        self: &Rc<Self>,
        ids: impl std::future::Future<Output = Vec<String>> + 'static,
    ) -> Done {
        let this = Rc::clone(self);
        let done = spawn_eager(async move {
            if let Err(error) = this.interrupted_run(ids).await {
                this.report(&error);
            }
        });
        self.track(&done);
        done
    }

    pub fn set_jobs(&self, jobs: Rc<Jobs>) {
        *self.jobs.borrow_mut() = Some(jobs);
    }

    pub fn set_news(&self, news: NewsFn) {
        *self.news.borrow_mut() = Some(news);
    }

    pub fn set_setup_env(&self, env: Vec<(String, String)>) {
        *self.setup_env.borrow_mut() = env;
    }

    pub fn woken(self: &Rc<Self>, id: &str) {
        if self.halted() || self.inflight.borrow().contains(id) {
            return;
        }
        let this = Rc::clone(self);
        let id = id.to_string();
        let done = spawn_eager(async move {
            if let Err(error) = this.held(&id, this.wake(&id, Start::Now)).await {
                this.report(&error);
            }
        });
        self.track(&done);
    }

    /// Types the owner messages that wait for this thread, the oldest first,
    /// without waiting for the next pass.
    pub fn messaged(self: &Rc<Self>, id: &str) {
        let this = Rc::clone(self);
        let id = id.to_string();
        let done = spawn_eager(async move {
            let next = || -> CallResult<Option<AskRecord>> {
                Ok(this.storage.waiting_message(&id, &iso_string(now_ms()))?)
            };
            this.type_waiting(&id, next).await;
        });
        self.track(&done);
    }

    /// Types what waits for this thread after a steer, the oldest first,
    /// without waiting for the next pass nor holding the caller. An answer
    /// goes before any ask, so while one waits the pass types them all.
    pub fn steered(self: &Rc<Self>, id: &str) {
        let this = Rc::clone(self);
        let id = id.to_string();
        let done = spawn_tracked(async move {
            let to = format!("{THREAD_ASK}{id}");
            let next = || -> CallResult<Option<AskRecord>> {
                if this.storage.waiting_answer(&id)? {
                    return Ok(None);
                }
                let asks = this.storage.thread_asks(&iso_string(now_ms()))?;
                Ok(asks.into_iter().find(|ask| ask.to == to))
            };
            this.type_waiting(&id, next).await;
        });
        self.track(&done);
    }

    /// Types what waits for this thread as soon as the agent of `session`
    /// rests. The pane runtime says when: nothing looks at the pane meanwhile.
    /// If it cannot say, the next pass types it or asks again.
    pub(super) fn type_at_rest(self: &Rc<Self>, id: &str, session: &str) {
        let waits = |resting: &Resting| resting.session == session;
        if self.halted() || self.resting.borrow().get(id).is_some_and(waits) {
            return;
        }
        let (wanted, mut unwanted) = tokio::sync::oneshot::channel();
        let resting = Resting {
            session: session.to_string(),
            wanted,
        };
        self.resting.borrow_mut().insert(id.to_string(), resting);
        let began = Instant::now();
        let rest = self.panes.rest(session.to_string(), REST_WAIT_MS);
        let this = Rc::clone(self);
        let id = id.to_string();
        let done = spawn_tracked(async move {
            let rested = tokio::select! {
                biased;
                _ = &mut unwanted => return,
                rested = rest => rested,
            };
            if began.elapsed() >= Duration::from_millis(REST_AGAIN_MS) {
                this.resting.borrow_mut().remove(&id);
            }
            if matches!(rested, Ok(true)) {
                this.steered(&id);
            }
        });
        self.track(&done);
    }

    /// Types what `next` gives until nothing waits or one cannot be typed now,
    /// which the next pass tries again.
    async fn type_waiting(
        self: &Rc<Self>,
        id: &str,
        next: impl Fn() -> CallResult<Option<AskRecord>>,
    ) {
        // The pass can hold the thread after it listed its messages.
        self.free(id).await;
        if self.halted() || self.inflight.borrow().contains(id) {
            return;
        }
        // Another message can arrive while one is typed, and finds the
        // thread held.
        let typed = self.held(id, async {
            while let Some(ask) = next()? {
                if !self.type_ask(&ask, id, Start::Now).await? {
                    break;
                }
            }
            CallResult::Ok(())
        });
        if let Err(error) = typed.await {
            self.report(&error);
        }
    }

    pub fn questioned(&self, thread: &str, question: &str) -> CallResult<()> {
        self.question_changed(thread);
        self.settle(thread, Some(question))
    }

    pub fn answered(self: &Rc<Self>, id: &str, question: &QuestionRecord) -> CallResult<()> {
        self.question_changed(id);
        if self
            .storage
            .question_chain(&question.id)?
            .is_some_and(|chain| {
                chain.starts_with(BREAKER)
                    || chain.starts_with(relay::CHAIN)
                    || chain == "watchdog"
                    || chain == "failed-group"
            })
        {
            return Ok(());
        }
        self.settle(id, Some(&question.id))?;
        if self.halted() || self.inflight.borrow().contains(id) {
            return Ok(());
        }
        let this = Rc::clone(self);
        let id = id.to_string();
        let question = question.clone();
        let done = spawn_eager(async move {
            let typed = this
                .held(&id, this.type_answer(&question, &id, Start::Now))
                .await;
            if let Err(error) = typed {
                this.report(&error);
            }
        });
        self.track(&done);
        Ok(())
    }

    /// Ends a thread's session and starts the next one, in the same folder and
    /// branch, with another harness, model or effort and a new step.
    pub async fn relaunch(self: &Rc<Self>, id: &str, step: &str) -> Result<(), String> {
        self.dispatch_relaunch(id, step, None)
            .await
            .map_err(|error| error.message().into())
    }

    pub async fn dispatch_relaunch(
        self: &Rc<Self>,
        id: &str,
        step: &str,
        own: Option<&str>,
    ) -> Result<(), DispatchError> {
        let check_hold = || {
            if let Some(event) = self.storage.retry_hold(id, "retry-thread", own)? {
                return Err(CallError::refused(format!(
                    "Verify automation event {event} before relaunching."
                )));
            }
            Ok(())
        };
        check_hold().map_err(|e| DispatchError::Refused(e.message().into()))?;
        let state = self
            .storage
            .thread(id)
            .map_err(|error| DispatchError::Refused(error.message().into()))?
            .map(|thread| thread.state)
            .ok_or_else(|| DispatchError::Refused("This thread is gone.".into()))?;
        if state != ThreadState::Failed {
            return Err(DispatchError::Refused(format!(
                "Thread {id} is {} now.",
                state.as_str()
            )));
        }
        let params = json!({ "id": id, "step": step });
        let refused = |error: CallError| {
            if error.message() == MISSION_HELD {
                DispatchError::Deferred(MISSION_HELD.into())
            } else {
                DispatchError::Refused(error.message().into())
            }
        };
        let dispatched = Cell::new(false);
        self.handover_now_with(&Caller::Owner, Some(&params), |id, next| {
            self.storage.hand_over_for_retry(id, next, own)?;
            dispatched.set(true);
            Ok(())
        })
        .await
        .map(|_| ())
        .map_err(|error| {
            if dispatched.get() {
                DispatchError::Uncertain(error.message().into())
            } else {
                refused(error)
            }
        })
    }
}
