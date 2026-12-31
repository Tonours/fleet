use super::*;
use crate::daemon::conversation::agent;
use crate::daemon::orders::drive;

impl Threads {
    pub(super) fn settle(&self, id: &str, cause: Option<&str>) -> CallResult<()> {
        let Some(thread) = self.storage.thread(id)? else {
            return Ok(());
        };
        if thread.state != ThreadState::Working && thread.state != ThreadState::Blocked {
            return Ok(());
        }
        let open = self.storage.open_thread_question(id)?;
        let next = if open.is_none() {
            ThreadState::Working
        } else {
            ThreadState::Blocked
        };
        if next == thread.state {
            return Ok(());
        }
        self.storage
            .set_thread_state(id, next, &ThreadFields::default())?;
        self.idle.borrow_mut().remove(id);
        self.forget_ask(id)?;
        self.log(&match open {
            None => format!(
                "thread {id} working: question {} answered",
                cause.unwrap_or("undefined")
            ),
            Some(open) => format!("thread {id} blocked: question {open}"),
        });
        Ok(())
    }

    pub(super) fn promote(&self, id: &str, session: &str) -> CallResult<()> {
        self.storage.set_thread_state(
            id,
            ThreadState::Working,
            &ThreadFields {
                session_id: Some(session.to_string()),
                error: None,
            },
        )?;
        self.settle(id, None)
    }

    /// Cancellation is advisory for work that was already handed to a model.
    /// It never wakes a worker or displaces a pending dialog.
    pub(crate) async fn cancel_review_assignment(&self, thread: &str, ask: &str) -> CallResult<()> {
        let Some(t) = self
            .storage
            .thread(thread)?
            .filter(|t| t.state == ThreadState::Working)
        else {
            return Ok(());
        };
        let Some(s) = self.open_session(&t)? else {
            return Ok(());
        };
        if self.is_foreign_session(&s) || self.halted() || self.storage.paused()? {
            return Ok(());
        }
        if matches!(
            self.panes.state(s.id.clone()).await,
            Ok(PaneStatus::Agent(AgentStatus::Working))
        ) && self.storage.thread(thread)?.is_some_and(|t| {
            t.session_id.as_ref() == Some(&s.id) && t.state == ThreadState::Working
        }) {
            let _=self.panes.say(s.id,format!("Delegated assignment {ask} has ended. Stop its work. Do not push or send replies for it."),HANDOFF_TIMEOUT_MS,Some(false)).await;
        }
        Ok(())
    }
    /// Whether the thread carries an order that its owner put aside.
    pub(super) fn put_aside(&self, id: &str) -> CallResult<bool> {
        Ok(drive::put_aside(&self.storage, id)?)
    }

    /// Whether Fleet starts nothing for the thread by itself: neither its session, nor a new turn.
    pub(super) fn stands(&self, id: &str) -> CallResult<bool> {
        Ok(self.mission_held(id)? || self.put_aside(id)?)
    }

    fn not_type(&self, question: &QuestionRecord, thread: &str, reason: &str) {
        self.once(
            &self.not_typed,
            &question.id,
            reason,
            &format!(
                "thread {thread}: the answer to question {} was not typed: {reason}",
                question.id
            ),
        );
    }

    pub(super) async fn type_answer(
        self: &Rc<Self>,
        question: &QuestionRecord,
        id: &str,
        start: Start,
    ) -> CallResult<()> {
        if self.mission_held(id)?
            || self.storage.review_choice_held(&question.id)?
            || self.storage.delivered(&question.id)?
        {
            return Ok(());
        }
        if self.storage.paused()? {
            self.not_type(question, id, "the fleet is paused");
            return Ok(());
        }
        if self.put_aside(id)? {
            self.not_type(question, id, "its order is put aside");
            return Ok(());
        }
        let thread = self.storage.thread(id)?;
        let Some(thread) = thread.filter(|thread| {
            matches!(
                thread.state,
                ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
            )
        }) else {
            let state = self
                .storage
                .thread(id)?
                .map_or("gone".to_string(), |thread| thread.state.to_string());
            self.not_type(question, id, &format!("the thread is {state}"));
            return Ok(());
        };
        if self
            .storage
            .pending_wakes(id)?
            .iter()
            .any(|wake| wake.question_id.as_deref() == Some(question.id.as_str()))
        {
            return Ok(());
        }
        let payload = self.storage.delivery_payload(&question.id)?;
        if payload.is_some() && thread.state == ThreadState::Blocked {
            // Recover a commit that did not reach the post-commit hook.
            self.settle(id, Some(&question.id))?;
        }
        let session = self.open_session(&thread)?;
        let Some(session) = session.filter(|_| thread.state != ThreadState::Sleeping) else {
            let Some(project) = self.projects.get(&thread.project) else {
                self.not_type(question, id, "its project is not configured");
                return Ok(());
            };
            if !wake_rule_enabled(&project, WakeRule::QuestionAnswered) {
                self.not_type(
                    question,
                    id,
                    "no open session; the question-answered wake is off",
                );
                return Ok(());
            }
            self.storage.record_wakes(
                id,
                &[NewWake {
                    head: None,
                    key: if payload.is_some() {
                        self.storage.answer_wake_key(id, &question.id)?
                    } else {
                        format!("{id}:question-answered:{}", question.id)
                    },
                    rule: WakeRuleName::QuestionAnswered,
                    event: payload.unwrap_or_else(|| answer_event(question)),
                    cause: None,
                    question_id: Some(question.id.clone()),
                    session_id: None,
                }],
            )?;
            self.not_typed.borrow_mut().remove(&question.id);
            return self.wake(id, start).await;
        };
        if self.storage.review_choice_held(&question.id)? {
            return Ok(());
        }
        let typed = match self
            .panes
            .prompt(
                session.id.clone(),
                payload.unwrap_or_else(|| answer_prompt(question)),
                HANDOFF_TIMEOUT_MS,
                Some(false),
            )
            .await
        {
            Ok(typed) => typed,
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => {
                self.not_type(question, id, &short(error.message()));
                return Ok(());
            }
        };
        match typed {
            PanePromptResult::Paused => {
                self.not_type(question, id, "the fleet is paused");
                return Ok(());
            }
            PanePromptResult::RuntimeError { code, message } => {
                self.not_type(question, id, &format!("{code}: {message}"));
                return Ok(());
            }
            PanePromptResult::Settled { .. } => {}
        }
        self.idle.borrow_mut().remove(id);
        self.storage.mark_delivered(&question.id)?;
        self.not_typed.borrow_mut().remove(&question.id);
        self.log(&format!(
            "thread {id}: the answer to question {} was typed",
            question.id
        ));
        Ok(())
    }

    fn not_yet(&self, ask: &AskRecord, id: &str, reason: &str) {
        self.once(
            &self.not_typed,
            &ask.id,
            reason,
            &format!("thread {id}: ask {} waits: {reason}", ask.id),
        );
    }

    /// Whether an ask with no answer yet reached `session` less than
    /// [`JUST_ASKED_MS`] ago. Its pane cannot tell that the agent read it, so
    /// nothing closes or clears the session before.
    pub(super) fn just_asked(&self, id: &str, session: &SessionRecord) -> CallResult<bool> {
        let typed = self.storage.last_ask_typed(id)?;
        Ok(typed
            .filter(|at| *at >= session.started_at)
            .and_then(|at| parse_ms(&at))
            .is_some_and(|at| (0..JUST_ASKED_MS).contains(&(now_ms() - at))))
    }

    /// Types an ask, unless another call typed it, or its agent answered it,
    /// after the caller listed it.
    pub(super) async fn type_ask(
        self: &Rc<Self>,
        ask: &AskRecord,
        id: &str,
        start: Start,
    ) -> CallResult<bool> {
        if self.mission_held(id)?
            || self.storage.paused()?
            || self.storage.review_ask_held(&ask.id)?
            || self
                .storage
                .ask(&ask.id)?
                .is_none_or(|now| now.typed_at.is_some() || now.status != ask.status)
        {
            return Ok(false);
        }
        let Some(thread) = self.storage.thread(id)?.filter(|thread| {
            matches!(
                thread.state,
                ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
            )
        }) else {
            return Ok(false);
        };
        let session = self.open_session(&thread)?;
        let key = format!("{id}:asked:{}", ask.id);
        // Only the inbox command can answer these wakes. Never append the
        // normal reply instructions or put the reply on the shared ask.
        let private = self.storage.private_message(&ask.id)?;
        let Some(session) = session.filter(|_| thread.state != ThreadState::Sleeping) else {
            self.storage.record_wakes(
                id,
                &[NewWake {
                    head: None,
                    key,
                    rule: WakeRuleName::Asked,
                    event: if private.is_some() {
                        ask.request.clone()
                    } else {
                        ask_wake(&ask.id, &self.asker_label(&ask.from)?)
                    },
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )?;
            self.storage
                .mark_ask_typed(&ask.id, &iso_string(now_ms()))?;
            self.wake(id, start).await?;
            return Ok(true);
        };
        if self.is_foreign_session(&session) {
            return Ok(false);
        }
        // The wakes kept for an order put aside do not hold what somebody says to its agent.
        let aside = self.put_aside(id)?;
        let waits = |wake: &WakeRecord| !aside || wake.rule == WakeRuleName::Asked;
        if self.asked.borrow().contains_key(id) || self.storage.pending_wakes(id)?.iter().any(waits)
        {
            return Ok(false);
        }
        let whole = match &private {
            Some(turn)
                if turn.message.chars().count() <= ASK_INLINE_CHARS
                    && !self.storage.message_tried(&ask.id)? =>
            {
                Some(turn)
            }
            _ => None,
        };
        let typed: CallResult<Option<Result<PanePromptResult, String>>> = async {
            let state = self.panes.state(session.id.clone()).await?;
            let steer = session.harness == "claude"
                && ask.from == "owner"
                && state == PaneStatus::Agent(AgentStatus::Working);
            if !restful(state) && !steer {
                if state == PaneStatus::Agent(AgentStatus::Working) {
                    self.type_at_rest(id, &session.id);
                }
                return Ok(None);
            }
            let busy = if reads_input(&session.harness) {
                input_guard(&*self.panes, &session.harness, &session.id, "thread").await?
            } else {
                None
            };
            if let Some(busy) = busy {
                return Ok(Some(Err(busy)));
            }
            if self.mission_held(id)?
                || self.storage.review_ask_held(&ask.id)?
                || self.storage.paused()?
                || !self.storage.thread(id)?.is_some_and(|current| {
                    current.session_id.as_deref() == Some(&session.id)
                        && matches!(current.state, ThreadState::Working | ThreadState::Blocked)
                })
                || self
                    .storage
                    .session(&session.id)?
                    .is_none_or(|current| current.ended_at.is_some())
                // Another call can type a message, or its agent read it, after
                // the pass listed it. An older message goes first.
                || (private.is_some()
                    && self
                        .storage
                        .waiting_message(id, &iso_string(now_ms()))?
                        .is_none_or(|next| next.id != ask.id))
            {
                return Ok(None);
            }
            let text = match whole {
                Some(turn) => {
                    // Only the owner's own answer opens a plan.
                    let question = match self.storage.open_thread_question(id)? {
                        Some(question) if !self.storage.is_plan_question(&question)? => {
                            Some(question)
                        }
                        _ => None,
                    };
                    agent::typed(&turn.operation, &turn.message, question.as_deref())
                }
                None if private.is_some() => ask.request.clone(),
                None => ask_prompt(&ask.id, &self.asker_label(&ask.from)?, &ask.request),
            };
            if whole.is_some() {
                self.storage
                    .mark_message_tried(&ask.id, Some(&session.id))?;
            }
            let typed = self
                .panes
                .say(session.id.clone(), text, HANDOFF_TIMEOUT_MS, Some(false))
                .await;
            // A runtime can report a failure after the write. A pause and an
            // error come before it.
            if whole.is_some() && matches!(typed, Err(_) | Ok(PanePromptResult::Paused)) {
                self.storage.mark_message_tried(&ask.id, None)?;
            }
            Ok(Some(Ok(typed?)))
        }
        .await;
        let typed = match typed {
            Ok(None) => return Ok(false),
            Ok(Some(Err(busy))) => {
                self.not_yet(ask, id, &busy);
                return Ok(false);
            }
            Ok(Some(Ok(typed))) => typed,
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => {
                self.not_yet(ask, id, &short(error.message()));
                return Ok(false);
            }
        };
        match typed {
            PanePromptResult::Paused => return Ok(false),
            PanePromptResult::RuntimeError { code, message } => {
                // A runtime can quote the text it refuses.
                let reason = if private.is_some() {
                    code
                } else {
                    format!("{code}: {message}")
                };
                self.not_yet(ask, id, &reason);
                return Ok(false);
            }
            PanePromptResult::Settled { .. } => {}
        }
        let at = now_ms();
        self.storage.snapshot(true, || -> CallResult<()> {
            if let Some(turn) = whole {
                self.storage.receive_agent_message(&turn.operation, at)?;
            }
            Ok(self.storage.mark_ask_typed(&ask.id, &iso_string(at))?)
        })?;
        self.not_typed.borrow_mut().remove(&ask.id);
        self.idle.borrow_mut().remove(id);
        self.log(&format!("thread {id}: ask {} typed", ask.id));
        Ok(true)
    }

    pub(super) async fn hand_off(
        self: &Rc<Self>,
        thread: &ThreadRecord,
        project: &ProjectSpec,
        session: &str,
        setup: Option<Setup<'_>>,
    ) -> TResult<ThreadStartResult> {
        if self.mission_held(&thread.id)? {
            return Ok(Self::result(
                thread,
                StartOutcome::Paused,
                Some(session.into()),
            ));
        }
        let typed = async {
            let text = self.handoff_with(&Placed::from(thread), project, setup)?;
            self.panes
                .prompt(session.to_string(), text, HANDOFF_TIMEOUT_MS, Some(false))
                .await
        }
        .await;
        let typed = match typed {
            Ok(typed) => typed,
            Err(error) if is_storage(&error) => return Err(error.into()),
            Err(error) => {
                return Err(self
                    .fail_closing(
                        &thread.id,
                        session,
                        &format!("cannot send the handoff: {}", short(error.message())),
                    )
                    .await);
            }
        };
        match typed {
            PanePromptResult::Paused => Ok(Self::result(
                thread,
                StartOutcome::Paused,
                Some(session.to_string()),
            )),
            PanePromptResult::RuntimeError { code, message } => Err(self
                .fail_closing(
                    &thread.id,
                    session,
                    &format!("cannot send the handoff: {code}: {message}"),
                )
                .await),
            PanePromptResult::Settled { .. } => {
                self.promote(&thread.id, session)?;
                self.last_errors.borrow_mut().remove(&thread.id);
                self.log(&format!("thread {} started in {}", thread.id, thread.dir));
                if let Some(setup) = setup {
                    self.start_setup(thread, setup);
                }
                Ok(Self::result(
                    thread,
                    StartOutcome::Started,
                    Some(session.to_string()),
                ))
            }
        }
    }
}
