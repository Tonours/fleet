use super::*;

impl Threads {
    /// `thread-handover`: the handover, or a record of it when the thread is
    /// busy or was just given an ask.
    pub async fn handover(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
    ) -> CallResult<HandoverReply> {
        if record(params)?.contains_key("cancel") {
            return self.cancel_waiting(caller, params);
        }
        let (id, next, project, by) = self.plan_handover(caller, params, true)?;
        let wait = if self.inflight.borrow().contains(&id) {
            HandoverWait::InFlight
        } else {
            let done = self
                .held(&id, self.try_hand_over(&id, next.clone(), &project))
                .await?;
            match done {
                Ok(done) => {
                    if matches!(by, Actor::Exchange(_)) {
                        let _ = self.storage.record_autonomous(
                            "thread",
                            &id,
                            &immediate_relaunch(&next.key),
                            Some(&id),
                            &format!("Relance autonome du thread {id}"),
                        );
                    }
                    return Ok(HandoverReply::Done(done));
                }
                Err(wait) => wait,
            }
        };
        self.refuse_waiting(&id)?;
        if self.halted() {
            return Err(CallError::Other("daemon stopped".into()));
        }
        if self.storage.paused()? {
            return Err(CallError::Other("the fleet is paused".into()));
        }
        let (author_kind, author_name) = match &by {
            Actor::Owner => ("owner", None),
            Actor::Exchange(_) => ("chief", None),
            Actor::Specialist { agent, .. } => ("specialist", Some(agent.clone())),
            Actor::Coordinator { thread, .. } => ("coordinator", Some(thread.clone())),
        };
        let mut item = format!("h{}", &thread_id()[1..]);
        while self.storage.deferred_handover(&item)?.is_some() {
            item = format!("h{}", &thread_id()[1..]);
        }
        let waits_on = wait.waits_on();
        self.storage.defer_handover(&NewDeferredHandover {
            id: item.clone(),
            thread: id.clone(),
            step: next.step.unwrap_or_default(),
            harness: Some(next.harness.unwrap_or(project.thread_harness.kind)),
            profile: next.profile,
            model: next.model,
            effort: next.effort,
            author_kind: author_kind.to_string(),
            author_name,
            waits_on: waits_on.to_string(),
        })?;
        self.log(&format!("thread {id} handover {item} waits on {waits_on}"));
        Ok(HandoverReply::Deferred { id: item, waits_on })
    }

    /// `thread-handover` with `cancel`: ends the handover waiting for the
    /// thread. The caller rule is a handover's, checked before the row is
    /// looked up; the state of the thread and a paused fleet do not matter,
    /// so a cancel always lands.
    fn cancel_waiting(&self, caller: &Caller, params: Option<&Value>) -> CallResult<HandoverReply> {
        let fields = record(params)?;
        if fields.get("cancel") != Some(&Value::Bool(true))
            || fields.keys().any(|key| key != "id" && key != "cancel")
        {
            return Err(CallError::Other(
                "thread-handover takes only id with cancel: true".into(),
            ));
        }
        let thread = thread_of_ref(&self.storage, &text(&fields, "id")?)?;
        let by = self.handover_author(caller, &thread)?;
        let id = thread.id;
        let label = match &by {
            Actor::Owner => "owner".to_string(),
            Actor::Exchange(_) => "chief-of-staff".to_string(),
            Actor::Specialist { agent, .. } => format!("specialist:{agent}"),
            Actor::Coordinator { thread, .. } => format!("thread:{thread}"),
        };
        let none = || CallError::Other(format!("thread {id} has no handover waiting"));
        let row = self.storage.waiting_handover(&id)?.ok_or_else(none)?;
        let why = format!("cancelled by {label}");
        if !self.storage.end_deferred_handover(
            &row.id,
            DeferredHandoverState::Cancelled,
            &row.waits_on,
            Some(&why),
        )? {
            return Err(none());
        }
        self.log(&format!("thread {id} handover {} {why}", row.id));
        Ok(HandoverReply::Cancelled { id: row.id })
    }

    /// Who the caller acts as for a handover of `thread`, or the refusal:
    /// the caller rule of a handover and of its cancel.
    fn handover_author(&self, caller: &Caller, thread: &ThreadRecord) -> CallResult<Actor> {
        let id = &thread.id;
        let by = actor(
            &self.storage,
            caller,
            "thread handover",
            "hands a thread over",
        )?;
        if let Actor::Coordinator {
            thread: coordinator,
            ..
        } = &by
        {
            if coordinator == id {
                return Err(CallError::Refused(format!(
                    "thread handover refused: thread {id} does not hand itself over"
                )));
            }
            if thread.parent.as_deref() != Some(coordinator.as_str()) {
                return Err(CallError::Refused(format!(
                    "thread handover refused: thread {} coordinates only its own workers",
                    coordinator
                )));
            }
        }
        if let Actor::Specialist { agent, .. } = &by
            && self.storage.specialist_of(thread)?.as_ref() != Some(agent)
        {
            return Err(CallError::Refused(format!(
                "thread handover refused: specialist {agent} hands over only the threads it started"
            )));
        }
        Ok(by)
    }

    /// The handover of the daemon's own callers (the relaunch, the watchdog,
    /// a source event step): the same checks as [`Self::handover`], but a busy
    /// thread refuses instead of recording a handover, and a handover waiting
    /// for the thread does not refuse it; this one cancels it.
    pub async fn handover_now(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
    ) -> CallResult<ThreadHandoverResult> {
        self.handover_now_with(caller, params, |id, next| {
            self.storage.hand_over(id, next)?;
            Ok(())
        })
        .await
    }

    pub(super) async fn handover_now_with(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
        commit: impl FnOnce(&str, &Handover) -> CallResult<()>,
    ) -> CallResult<ThreadHandoverResult> {
        let (id, next, project, _) = self.plan_handover(caller, params, false)?;
        if self.mission_held(&id)? {
            return Err(CallError::refused(MISSION_HELD));
        }
        if self.inflight.borrow().contains(&id) {
            return Err(HandoverWait::InFlight.refusal(&id));
        }
        self.held(
            &id,
            self.hand_over_with(&id, next, &project, Start::Now, |next| commit(&id, next)),
        )
        .await
    }

    /// The checks both handovers share, and the handover they would record.
    /// `defer` also refuses a thread that has one waiting.
    fn plan_handover(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
        defer: bool,
    ) -> CallResult<(String, Handover, Rc<ProjectSpec>, Actor)> {
        let fields = record(params)?;
        for key in fields.keys() {
            if key == "cancel" || !HANDOVER_PARAMS.contains(&key.as_str()) {
                return Err(CallError::Other(
                    "thread-handover takes only id, step, harness, profile, model and effort"
                        .into(),
                ));
            }
        }
        let thread = thread_of_ref(&self.storage, &text(&fields, "id")?)?;
        let id = thread.id.clone();
        let by = self.handover_author(caller, &thread)?;
        let step = text(&fields, "step")?;
        bytes_between(&step, MAX_ASK_BYTES, "step")?;
        let (model, effort) = model_and_effort(&fields)?;
        let Some(project) = self.projects.get(&thread.project) else {
            return Err(CallError::Other(format!(
                "thread {id}: project {} is gone",
                thread.project
            )));
        };
        let (given, profile) = self.harness_and_profile(&fields)?;
        // Same harness and profile: the model and effort the thread was
        // started with stay, so a step change never falls back to the project's.
        let (model, effort) = match given {
            Some(_) => (model, effort),
            None => (
                model.or_else(|| thread.model.clone()),
                effort.or_else(|| thread.effort.clone()),
            ),
        };
        let profile = match given {
            Some(_) => profile,
            None => thread.profile.clone(),
        };
        let harness = given.unwrap_or(thread.harness.unwrap_or(project.thread_harness.kind));
        pi_model(harness, model.as_deref())?;
        if fix_discussion(thread.kind, &thread.slug) && harness != HarnessKind::Claude {
            return Err(CallError::Refused(format!(
                "thread {id} drafts a ticket and runs only on Claude"
            )));
        }
        if !matches!(
            thread.state,
            ThreadState::Working
                | ThreadState::Blocked
                | ThreadState::Sleeping
                | ThreadState::Failed
        ) {
            return Err(CallError::Other(format!("thread {id} is {}", thread.state)));
        }
        if thread.state == ThreadState::Failed && thread.prepared_at.is_none() {
            return Err(CallError::Other(format!(
                "thread {id} failed before its folder was ready"
            )));
        }
        if self.halted() {
            return Err(CallError::Other("daemon stopped".into()));
        }
        if self.storage.paused()? {
            return Err(CallError::Other("the fleet is paused".into()));
        }
        if defer {
            self.refuse_waiting(&id)?;
        }
        let next = Handover {
            harness: (profile.is_some() || harness != project.thread_harness.kind)
                .then_some(harness),
            profile,
            model,
            effort,
            step: Some(step),
            from: None,
            key: format!("{id}:handover:{}", ulid(now_ms())),
            event: format!(
                "handed over to {}: this is a fresh session; do the current step above, from your handoff note and the git state",
                harness.as_str()
            ),
            primary: None,
        };
        Ok((id, next, project.into(), by))
    }

    /// Ends the waiting handovers past their bound, keeping what they last
    /// waited on. The clock runs while the fleet is paused.
    pub(super) fn expire_handovers(&self) -> CallResult<()> {
        let at = now_ms();
        for row in self.storage.waiting_handovers()? {
            if parse_ms(&row.expires_at).is_some_and(|expires| at >= expires) {
                self.expire_handover(&row)?;
            }
        }
        Ok(())
    }

    fn expire_handover(&self, row: &DeferredHandover) -> CallResult<()> {
        if self.storage.end_deferred_handover(
            &row.id,
            DeferredHandoverState::Expired,
            &row.waits_on,
            None,
        )? {
            self.log(&format!(
                "thread {} handover {} expired, waiting on {}",
                row.thread, row.id, row.waits_on
            ));
        }
        Ok(())
    }

    /// Applies each waiting handover whose thread is free again, once.
    pub(super) async fn apply_handovers(self: &Rc<Self>) -> CallResult<()> {
        for row in self.storage.waiting_handovers()? {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.engaged(&row.thread) {
                self.storage.set_deferred_waits_on(&row.id, "in-flight")?;
                continue;
            }
            match self.held(&row.thread, self.apply_handover(&row)).await {
                Ok(()) => {}
                Err(error) if is_storage(&error) => return Err(error),
                Err(error) => self.wake_log(
                    &row.thread,
                    &format!(
                        "thread {}: handover {} waits: {}",
                        row.thread,
                        row.id,
                        short(error.message())
                    ),
                ),
            }
        }
        Ok(())
    }

    fn cancel_handover(&self, row: &DeferredHandover, why: &str) -> CallResult<()> {
        if self.storage.end_deferred_handover(
            &row.id,
            DeferredHandoverState::Cancelled,
            &row.waits_on,
            Some(why),
        )? {
            self.log(&format!(
                "thread {} handover {} cancelled: {why}",
                row.thread, row.id
            ));
        }
        Ok(())
    }

    /// Why the author of a handover can no longer hand the thread over, by
    /// the identity recorded with it, not by its session.
    fn author_gone(
        &self,
        row: &DeferredHandover,
        thread: &ThreadRecord,
    ) -> CallResult<Option<String>> {
        let name = row.author_name.as_deref().unwrap_or_default();
        Ok(match row.author_kind.as_str() {
            "specialist" if self.storage.specialist_of(thread)?.as_deref() != Some(name) => {
                Some(format!("specialist {name} no longer started the thread"))
            }
            "coordinator" => match self.storage.thread(name)? {
                None => Some(format!("coordinator {name} is gone")),
                Some(lead) if matches!(lead.state, ThreadState::Resolved | ThreadState::Failed) => {
                    Some(format!("coordinator {name} is {}", lead.state))
                }
                Some(_) if thread.parent.as_deref() != Some(name) => {
                    Some(format!("thread is no longer coordinated by {name}"))
                }
                Some(_) => None,
            },
            _ => None,
        })
    }

    async fn apply_handover(self: &Rc<Self>, row: &DeferredHandover) -> CallResult<()> {
        if self.mission_held(&row.thread)? {
            return Ok(());
        }
        let id = row.thread.as_str();
        let Some(thread) = self.storage.thread(id)? else {
            return self.cancel_handover(row, "the thread is gone");
        };
        if thread.state == ThreadState::Resolved {
            return self.cancel_handover(row, THREAD_RESOLVED);
        }
        if let Some(why) = self.author_gone(row, &thread)? {
            return self.cancel_handover(row, &why);
        }
        if !matches!(
            thread.state,
            ThreadState::Working
                | ThreadState::Blocked
                | ThreadState::Sleeping
                | ThreadState::Failed
        ) {
            return Ok(());
        }
        if thread.state == ThreadState::Failed && thread.prepared_at.is_none() {
            return self.cancel_handover(row, "the thread failed before its folder was ready");
        }
        let Some(project) = self.projects.get(&thread.project) else {
            return self.cancel_handover(row, &format!("project {} is gone", thread.project));
        };
        let harness = row.harness.unwrap_or(project.thread_harness.kind);
        let next = Handover {
            harness: (row.profile.is_some() || harness != project.thread_harness.kind)
                .then_some(harness),
            profile: row.profile.clone(),
            model: row.model.clone(),
            effort: row.effort.clone(),
            step: Some(row.step.clone()),
            from: None,
            key: format!("{id}:handover:{}", ulid(now_ms())),
            event: format!(
                "handed over to {}: this is a fresh session; do the current step above, from your handoff note and the git state",
                harness.as_str()
            ),
            primary: None,
        };
        let done = self
            .try_hand_over_with(id, next, &project, Start::IfFree, |next| {
                if let Some(late) = self.storage.thread(id)?
                    && let Some(why) = self.author_gone(row, &late)?
                {
                    return Err(CallError::Other(why));
                }
                match self.storage.apply_deferred_handover(&row.id, id, next)? {
                    Some(_) => Ok(()),
                    None => {
                        if let Some(late) = self.storage.deferred_handover(&row.id)?
                            && late.state == DeferredHandoverState::Waiting
                        {
                            self.expire_handover(&late)?;
                        }
                        Err(CallError::Other(format!(
                            "handover {} is no longer waiting",
                            row.id
                        )))
                    }
                }
            })
            .await;
        match done {
            Ok(Ok(_)) => {
                self.log(&format!("thread {id} handover {} applied", row.id));
                if row.author_kind == "chief" {
                    let _ = self.storage.record_autonomous(
                        "thread",
                        id,
                        &deferred_relaunch(&row.id),
                        Some(id),
                        &format!("Relance autonome du thread {id}"),
                    );
                }
                Ok(())
            }
            Ok(Err(wait)) => {
                self.storage
                    .set_deferred_waits_on(&row.id, wait.waits_on())?;
                Ok(())
            }
            Err(CallError::Range(why)) => self.cancel_handover(row, &why),
            Err(error) => Err(error),
        }
    }

    /// Refuses a handover of a thread that has one waiting. Checked after
    /// the caller and state checks, so a caller who may not hand the thread
    /// over never learns of it, and again before recording, after the awaits.
    fn refuse_waiting(&self, id: &str) -> CallResult<()> {
        match self.storage.waiting_handover(id)? {
            Some(waiting) => Err(CallError::Other(format!(
                "thread {id} already has a handover waiting ({})",
                waiting.id
            ))),
            None => Ok(()),
        }
    }

    pub(super) async fn hand_over(
        self: &Rc<Self>,
        id: &str,
        next: Handover,
        project: &ProjectSpec,
    ) -> CallResult<ThreadHandoverResult> {
        self.hand_over_with(id, next, project, Start::IfFree, |next| {
            self.storage.hand_over(id, next)?;
            Ok(())
        })
        .await
    }

    /// `hand_over`, giving the reason back when the thread is busy.
    async fn try_hand_over(
        self: &Rc<Self>,
        id: &str,
        next: Handover,
        project: &ProjectSpec,
    ) -> CallResult<Result<ThreadHandoverResult, HandoverWait>> {
        self.try_hand_over_with(id, next, project, Start::Now, |next| {
            self.storage.hand_over(id, next)?;
            Ok(())
        })
        .await
    }

    /// `hand_over`, storing the handover through `commit`, called after the
    /// last await so its checks see the state the write lands on.
    pub(super) async fn hand_over_with(
        self: &Rc<Self>,
        id: &str,
        next: Handover,
        project: &ProjectSpec,
        start: Start,
        commit: impl FnOnce(&Handover) -> CallResult<()>,
    ) -> CallResult<ThreadHandoverResult> {
        self.try_hand_over_with(id, next, project, start, commit)
            .await?
            .map_err(|wait| wait.refusal(id))
    }

    /// The bytes of the wake `next` would type into `thread`'s pane: its
    /// handoff note with the new step, then the pending and new event lines,
    /// the note's path and the branch line.
    pub(super) fn wake_bytes(
        &self,
        thread: &ThreadRecord,
        next: &Handover,
        project: &ProjectSpec,
    ) -> CallResult<usize> {
        let mut placed = Placed::from(thread);
        placed.harness = next.harness;
        placed.step = next.step.clone();
        let handoff = self.handoff_of(&placed, project)?.len();
        let mut events: Vec<String> = self
            .storage
            .pending_wakes(&thread.id)?
            .into_iter()
            .map(|wake| wake.event)
            .collect();
        events.push(next.event.clone());
        Ok(handoff
            + wake_lines(&events)
                .0
                .iter()
                .map(|line| line.len() + 1)
                .sum::<usize>()
            + WAKE_SLACK_BYTES)
    }

    /// [`Self::hand_over_with`], answering `Err` with what the thread waits
    /// on instead of refusing when it is busy; every other refusal stays an
    /// error.
    async fn try_hand_over_with(
        self: &Rc<Self>,
        id: &str,
        mut next: Handover,
        project: &ProjectSpec,
        start: Start,
        commit: impl FnOnce(&Handover) -> CallResult<()>,
    ) -> CallResult<Result<ThreadHandoverResult, HandoverWait>> {
        let refused = |why: String| CallError::Refused(format!("thread handover refused: {why}"));
        let Some(thread) = self.storage.thread(id)? else {
            return Err(CallError::Range(format!("unknown thread {id}")));
        };
        let wake = self.wake_bytes(&thread, &next, project)?;
        if wake > MAX_PANE_PROMPT_BYTES {
            return Err(refused(format!(
                "the wake with this step would be {wake} bytes, over {MAX_PANE_PROMPT_BYTES}"
            )));
        }
        let from = match self.open_session(&thread)? {
            Some(session) => Some(session),
            None => self
                .storage
                .thread_sessions(id)?
                .into_iter()
                .find(|entry| entry.ended_at.is_none()),
        };
        let mut asked = false;
        if let Some(session) = &from {
            if self.is_foreign_session(session) {
                let owner = session.runtime.as_deref().unwrap_or("unknown");
                return Err(refused(format!(
                    "cannot hand over: session is owned by runtime {owner}"
                )));
            }
            let state = self.panes.state(session.id.clone()).await?;
            asked = self.just_asked(id, session)?;
            if state != PaneStatus::Gone {
                if !restful(state) {
                    return Ok(Err(HandoverWait::Pane(
                        match state {
                            PaneStatus::Gone => "gone",
                            PaneStatus::Agent(status) => status.as_str(),
                        }
                        .to_string(),
                    )));
                }
                if reads_input(&session.harness)
                    && let Some(block) =
                        reset_block(&*self.panes, &session.harness, &session.id, "thread").await?
                {
                    return match block {
                        ScreenBlock::Unreadable(why) => Err(refused(format!("thread {id}: {why}"))),
                        ScreenBlock::InputNotEmpty => Ok(Err(HandoverWait::Input)),
                        ScreenBlock::Background(work) => Ok(Err(HandoverWait::Background(work))),
                    };
                }
            }
        }
        // Checked after the pane reads: a question asked meanwhile still counts.
        if let Some(question) = self.storage.open_thread_question(id)? {
            return Ok(Err(HandoverWait::Question(question)));
        }
        if self.storage.waiting_answer(id)? {
            return Ok(Err(HandoverWait::Answer));
        }
        if asked {
            return Ok(Err(HandoverWait::InFlight));
        }
        if self.halted() {
            return Err(CallError::Other("daemon stopped".into()));
        }
        if self.storage.paused()? {
            return Err(CallError::Other("the fleet is paused".into()));
        }
        if self.mission_held(id)? {
            return Err(CallError::refused(MISSION_HELD));
        }
        next.from = from.map(|session| session.id);
        let harness = next.harness.unwrap_or(project.thread_harness.kind);
        commit(&next)?;
        self.start_failures.borrow_mut().remove(id);
        self.forget_ask(id)?;
        self.sized.borrow_mut().remove(id);
        self.idle.borrow_mut().remove(id);
        self.restful.borrow_mut().remove(id);
        self.log(&format!("thread {id} handed over to {}", harness.as_str()));
        let jobs = self.jobs.borrow().clone();
        if let (Some(jobs), Some(setup)) = (jobs, setup_of(project, &thread))
            && !jobs.set_up(id)
        {
            self.start_noticed_setup(&thread, setup);
        }
        self.finish_handover(id).await?;
        self.wake(id, start).await?;
        let session = match self.storage.thread(id)? {
            Some(thread) => self.open_session(&thread)?.map(|session| session.id),
            None => None,
        };
        Ok(Ok(ThreadHandoverResult {
            thread: id.to_string(),
            harness,
            profile: next.profile,
            session,
        }))
    }

    /// Ends the session a handover named, unless it ended already, then
    /// forgets it: a crash anywhere in between resumes here.
    pub(super) async fn finish_handover(self: &Rc<Self>, id: &str) -> CallResult<()> {
        let Some(from) = self
            .storage
            .thread(id)?
            .and_then(|thread| thread.handover_from)
        else {
            return Ok(());
        };
        if let Some(session) = self
            .storage
            .session(&from)?
            .filter(|session| session.ended_at.is_none())
        {
            if self.is_foreign_session(&session) {
                return Ok(());
            }
            self.panes.end(from).await?;
        }
        self.storage.clear_handover(id)?;
        Ok(())
    }
}

/// The journal transition of a relaunch applied now, keyed by its committed
/// wake so a replayed callback records once and a later relaunch records again.
pub(crate) fn immediate_relaunch(key: &str) -> String {
    format!("handover:wake:{key}")
}

/// The journal transition of a waiting handover applied, keyed by its row.
pub(crate) fn deferred_relaunch(row: &str) -> String {
    format!("handover:deferred:{row}")
}

#[cfg(test)]
mod relaunch_tests {
    use super::{deferred_relaunch, immediate_relaunch};
    use crate::database::open_storage;
    use crate::storage::db::Storage;

    fn relaunches(db: &Storage) -> i64 {
        db.changes_since(0, i64::MAX).unwrap().relaunches
    }

    #[test]
    fn each_relaunch_episode_records_once_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let first = immediate_relaunch("a:b:handover:01A");
        let db = open_storage(&path).unwrap();
        db.record_autonomous("thread", "a:b", &first, Some("a:b"), "x")
            .unwrap();
        db.record_autonomous("thread", "a:b", &first, Some("a:b"), "x")
            .unwrap();
        drop(db);
        let db = open_storage(&path).unwrap();
        db.record_autonomous("thread", "a:b", &first, Some("a:b"), "x")
            .unwrap();
        assert_eq!(relaunches(&db), 1, "a replayed callback is one episode");
        // A later relaunch of the same thread, after a failure, is a second episode.
        let second = immediate_relaunch("a:b:handover:01B");
        db.record_autonomous("thread", "a:b", &second, Some("a:b"), "x")
            .unwrap();
        db.record_autonomous("thread", "a:b", &deferred_relaunch("01B"), Some("a:b"), "x")
            .unwrap();
        assert_eq!(relaunches(&db), 3);
        assert_ne!(immediate_relaunch("01B"), deferred_relaunch("01B"));
    }
}
