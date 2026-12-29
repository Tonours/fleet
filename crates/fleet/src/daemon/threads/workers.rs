use super::*;

impl Threads {
    pub(super) async fn workers(self: &Rc<Self>) -> CallResult<()> {
        let mut changed: Vec<(String, Vec<Change>)> = Vec::new();
        let children = self.storage.child_threads()?;
        for group in children.chunks(4) {
            let mut pending = Vec::new();
            for child in group {
                if self.halted() || self.storage.paused()? {
                    return Ok(());
                }
                let Some(parent) = child.parent.clone() else {
                    continue;
                };
                let question_id = self.storage.open_thread_question(&child.id)?;
                let session = if matches!(child.state, ThreadState::Working | ThreadState::Blocked)
                {
                    self.open_session(child)?
                } else {
                    None
                };
                let mut idle = false;

                if let Some(session) = &session {
                    if child.state == ThreadState::Working {
                        match self.panes.sweep_state(session.id.clone()).await {
                            Ok(state) => idle = self.rested(&child.id, &session.id, restful(state)),
                            Err(error) if is_storage(&error) => return Err(error),
                            Err(_) => continue,
                        }
                    } else {
                        self.restful.borrow_mut().remove(&child.id);
                    }
                } else {
                    self.restful.borrow_mut().remove(&child.id);
                }
                pending.push((child, parent, question_id, idle, session));
            }
            let tokens = crate::exec::join_all(
                pending
                    .iter()
                    .map(|(child, _, _, idle, session)| async move {
                        let session = session.as_ref()?;
                        let told = format!("idle:{}:", session.id);
                        let open_pr = child
                            .pr
                            .as_ref()
                            .is_some_and(|pr| pr.state == PrState::Open);
                        if *idle && !open_pr {
                            let head = self
                                .git(&[
                                    "-C",
                                    &child.dir,
                                    "rev-parse",
                                    "--verify",
                                    "--quiet",
                                    "HEAD",
                                ])
                                .await
                                .map_or_else(
                                    |_| "-".to_string(),
                                    |head| js_trim(&head).to_string(),
                                );
                            Some(format!("{told}{head}"))
                        } else {
                            child
                                .reported
                                .as_deref()
                                .and_then(|reported| reported.split('|').nth(1))
                                .filter(|reported| reported.starts_with(&told))
                                .map(str::to_string)
                        }
                    })
                    .collect(),
            )
            .await;
            for ((child, parent, question_id, idle, _), token) in pending.into_iter().zip(tokens) {
                let question = match &question_id {
                    None => None,
                    Some(id) => self.storage.question(id)?,
                };
                let signature = worker_signature(child, token.as_deref(), question.as_ref());
                if child.reported.as_deref() == Some(signature.as_str()) {
                    continue;
                }
                let summary = worker_summary(child, idle, question.as_ref());
                if summary == "working" || signature == "working||||" {
                    self.storage.set_thread_reported(&child.id, &signature)?;
                    continue;
                }
                let foreign = self
                    .storage
                    .thread(&parent)?
                    .is_some_and(|parent| parent.project != child.project);
                let change = Change {
                    child: child.id.clone(),
                    signature,
                    line: if foreign {
                        format!("{}/{}: {summary}", child.project, child.slug)
                    } else {
                        format!("{}: {summary}", child.slug)
                    },
                };
                match changed.iter_mut().find(|(name, _)| *name == parent) {
                    Some((_, list)) => list.push(change),
                    None => changed.push((parent, vec![change])),
                }
            }
        }
        for (parent, list) in changed {
            if self.halted() || self.storage.paused()? {
                return Ok(());
            }
            if self.inflight.borrow().contains(&parent) {
                continue;
            }
            self.held(&parent, self.tell(&parent, &list)).await?;
        }
        Ok(())
    }

    async fn tell(self: &Rc<Self>, id: &str, list: &[Change]) -> CallResult<()> {
        if self.put_aside(id)? {
            return Ok(());
        }
        let Some(parent) = self.storage.thread(id)? else {
            return Ok(());
        };
        let told = || -> CallResult<()> {
            self.storage.snapshot(true, || -> CallResult<()> {
                for entry in list {
                    self.storage
                        .set_thread_reported(&entry.child, &entry.signature)?;
                }
                Ok(())
            })?;
            self.worker_logs.borrow_mut().remove(id);
            Ok(())
        };
        let session = if matches!(parent.state, ThreadState::Working | ThreadState::Blocked) {
            self.open_session(&parent)?
        } else {
            None
        };
        let Some(session) = session else {
            if parent.state != ThreadState::Sleeping {
                return Ok(());
            }
            if let Some(project) = self.projects.get(&parent.project)
                && wake_rule_enabled(&project, WakeRule::Worker)
            {
                let wakes: Vec<NewWake> = list
                    .iter()
                    .map(|entry| NewWake {
                        head: None,
                        key: format!("{id}:worker:{}", ulid(now_ms())),
                        rule: WakeRuleName::Worker,
                        event: entry.line.clone(),
                        cause: None,
                        question_id: None,
                        session_id: None,
                    })
                    .collect();
                self.storage.record_wakes(id, &wakes)?;
            }
            return told();
        };
        if self.is_foreign_session(&session) {
            return Ok(());
        }
        if self.asked.borrow().contains_key(id) || !self.storage.pending_wakes(id)?.is_empty() {
            return Ok(());
        }
        let state = match self.panes.sweep_state(session.id.clone()).await {
            Ok(state) => state,
            Err(error) if is_storage(&error) => return Err(error),
            Err(error) => {
                let reason = format!("cannot read the pane state: {}", error.message());
                self.once(
                    &self.worker_logs,
                    id,
                    &reason,
                    &format!("thread {id}: worker update waits: {reason}"),
                );
                return Ok(());
            }
        };
        if !restful(state) {
            return Ok(());
        }
        let busy = if reads_input(&session.harness) {
            input_guard(&*self.panes, &session.harness, &session.id, "thread").await?
        } else {
            None
        };
        if let Some(busy) = busy {
            self.once(
                &self.worker_logs,
                id,
                &busy,
                &format!("thread {id}: worker update waits: {busy}"),
            );
            return Ok(());
        }
        let events: Vec<String> = list.iter().map(|entry| entry.line.clone()).collect();
        let (lines, _) = wake_lines(&events);
        let mut message = vec!["fleet: worker update".to_string()];
        message.extend(lines);
        message.push(format!(
            "Read them in `fleet context {}`; do not poll their panes.",
            parent.project
        ));
        let typed = self
            .panes
            .prompt(
                session.id.clone(),
                message.join("\n"),
                HANDOFF_TIMEOUT_MS,
                Some(false),
            )
            .await?;
        match typed {
            PanePromptResult::Paused => return Ok(()),
            PanePromptResult::RuntimeError { code, message } => {
                self.once(
                    &self.worker_logs,
                    id,
                    &code,
                    &format!("thread {id}: cannot type a worker update: {code}: {message}"),
                );
                return Ok(());
            }
            PanePromptResult::Settled { .. } => {}
        }
        told()?;
        self.idle.borrow_mut().remove(id);
        self.log(&format!(
            "thread {id} told: {}",
            list.iter()
                .map(|entry| entry.child.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        Ok(())
    }

    pub(super) async fn finish(self: &Rc<Self>, thread: &ThreadRecord) -> CallResult<()> {
        if let Some(session) = self.open_session(thread)? {
            if self.is_foreign_session(&session) {
                return Ok(());
            }
            let state = self.panes.sweep_state(session.id.clone()).await?;
            if !restful(state) && state != PaneStatus::Gone {
                return Ok(());
            }
        }
        match self
            .resolve_step(&thread.id, ThreadResolution::Done, None, false, false)
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if is_storage(&error) => Err(error),
            Err(error) => {
                let line = format!(
                    "thread {}: cannot resolve: {}",
                    thread.id,
                    short(error.message())
                );
                self.once(&self.resolve_logs, &thread.id, &line, &line);
                Ok(())
            }
        }
    }
}
