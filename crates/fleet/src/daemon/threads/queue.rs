use super::*;

impl Threads {
    pub async fn start_routed(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
    ) -> CallResult<Value> {
        if let Some(routed) = self.with_project_queue(params) {
            return self.enqueue(caller, Some(&routed)).await;
        }
        if params.is_some_and(|params| params.get("queue").is_some()) {
            return self.enqueue(caller, params).await;
        }
        match self.start(caller, params).await {
            Ok(result) => Ok(result.to_value()),
            Err(e) if e.message() == MISSION_HELD => {
                // A pause may land during direct admission. Only a managed
                // coordinator has a child request to retain for resume.
                let (_, parent) = self.starter(caller, &StartMode::Check)?;
                let Some(parent) = parent else {
                    return Err(e.into());
                };
                let Some(link) = self.storage.mission_binding(&parent.id)? else {
                    return Err(e.into());
                };
                let mut routed = record(params)?;
                let plan = self
                    .storage
                    .mission_plan(&link.issue)?
                    .ok_or_else(|| CallError::refused(SUPERSEDED))?;
                let role = if routed
                    .get("branch")
                    .and_then(Value::as_str)
                    .is_some_and(|b| b == plan.verification_branch())
                {
                    "verify"
                } else {
                    "work"
                };
                routed.insert(
                    "queue".into(),
                    json!(format!("mission-{}-{role}", link.issue)),
                );
                self.enqueue(caller, Some(&Value::Object(routed))).await
            }
            Err(e) => Err(e.into()),
        }
    }

    fn with_project_queue(&self, params: Option<&Value>) -> Option<Value> {
        let fields = params?.as_object()?;
        let on_pr = ["queue", "pr", "prRepo"]
            .iter()
            .any(|key| fields.get(*key).is_some_and(|value| !value.is_null()));
        if on_pr {
            return None;
        }
        let project = fields.get("project")?.as_str()?;
        let queue = self.projects.get(project)?.queue?;
        let mut routed = fields.clone();
        routed.insert("queue".into(), Value::from(queue));
        Some(Value::Object(routed))
    }

    /// Records a queued start (`queue` param) for whoever may start it, after
    /// every check of a direct start but the coordinator's open-worker cap.
    /// Replies `{ queued, queue, ahead }`.
    pub async fn enqueue(
        self: &Rc<Self>,
        caller: &Caller,
        params: Option<&Value>,
    ) -> CallResult<Value> {
        let (created_by, parent) = self.starter(caller, &StartMode::Check)?;
        let mut fields = record(params)?;
        let queue = match fields.remove("queue") {
            Some(Value::String(queue)) if valid_resource(&queue) => queue,
            _ => return Err(CallError::Range(QUEUE_NAME.into())),
        };
        if ["pr", "prRepo"]
            .iter()
            .any(|key| fields.get(*key).is_some_and(|value| !value.is_null()))
        {
            return Err(CallError::Range(
                "--queue takes no --pr: a PR's thread starts now".into(),
            ));
        }
        self.start_as(
            created_by.clone(),
            parent.clone(),
            fields.clone(),
            None,
            StartMode::Check,
            None,
            None,
        )
        .await?;
        let project = text(&fields, "project")?;
        let slug = text(&fields, "slug")?;
        let waiting = self.storage.queue_waiting()?;
        if let Some(parent) = &parent
            && let Some(link) = self.storage.mission_binding(&parent.id)?
            && let Some(item) = waiting.iter().find(|q| {
                q.parent.as_ref() == Some(&parent.id)
                    && q.params["task"].as_str().and_then(|s| s.lines().next()) == Some(&link.grant)
                    && q.params.get("branch") == fields.get("branch")
            })
        {
            let ahead = waiting
                .iter()
                .take_while(|q| q.id != item.id)
                .filter(|q| q.queue == item.queue)
                .count();
            return Ok(json!({"queued":item.id,"queue":item.queue,"ahead":ahead}));
        }
        if let Some(queued) = self.storage.queued_slug(&project, &slug)? {
            return Err(CallError::Refused(format!(
                "thread start refused: {project}/{slug} is already queued ({queued})"
            )));
        }
        if waiting.len() >= MAX_QUEUED {
            return Err(CallError::Refused(format!(
                "thread start refused: {MAX_QUEUED} starts are already queued; `fleet queue remove <id>` frees a place"
            )));
        }
        let mut id = format!("q{}", &thread_id()[1..]);
        while self.storage.queue_item(&id)?.is_some() {
            id = format!("q{}", &thread_id()[1..]);
        }
        let ahead = self.storage.queue_add(&NewQueuedStart {
            id: id.clone(),
            queue: queue.clone(),
            project: project.clone(),
            slug: slug.clone(),
            params: Value::Object(fields),
            created_by,
            parent: parent.map(|parent| parent.id),
        })?;
        self.log(&format!(
            "queue {queue}: queued start {id} recorded for {project} ({slug}), {ahead} ahead"
        ));
        Ok(json!({ "queued": id, "queue": queue, "ahead": ahead }))
    }

    /// Whether the starter recorded with `item` may still start it: the
    /// coordinator to record with it (`Ok`), or why the item is cancelled
    /// (`Err`). Only what can be revoked after admission is asked again.
    pub(super) fn replayed(
        &self,
        item: &QueuedStart,
    ) -> CallResult<Result<Option<ThreadRecord>, String>> {
        if let Some(id) = &item.parent {
            let Some(parent) = self.storage.thread(id)? else {
                return Ok(Err(format!("coordinator {id} is gone")));
            };
            if !matches!(
                parent.state,
                ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
            ) {
                return Ok(Err(format!("coordinator {id} is {}", parent.state)));
            }
            if parent.parent.is_some() || self.storage.specialist_of(&parent)?.is_some() {
                return Ok(Err(format!("thread {id} no longer coordinates")));
            }
            return Ok(Ok(Some(parent)));
        }
        if item.created_by == "owner" {
            return Ok(Ok(None));
        }
        let Some(session) = self.storage.session(&item.created_by)? else {
            return Ok(Err("its starter's session is gone".into()));
        };
        Ok(match session.agent {
            Some(agent) if agent == INTERLOCUTOR || self.storage.is_specialist(&agent) => Ok(None),
            Some(agent) => Err(format!("specialist {agent} is no longer in the fleet")),
            None => Err("its starter can no longer start a thread".into()),
        })
    }

    fn end_item(&self, item: &QueuedStart, state: QueuedStartState, why: &str) -> CallResult<()> {
        if self.storage.queue_end(&item.id, state, why)? {
            self.log(&format!(
                "queue {}: queued start {} ({}/{}) {state}: {why}",
                item.queue, item.id, item.project, item.slug
            ));
        }
        Ok(())
    }

    /// Starts the queued starts whose queue has a free slot, oldest first,
    /// queue by queue in name order. One pass at a time, none while halted
    /// or paused; an item stays `queued` until its thread row is written.
    pub async fn queue_pass(self: &Rc<Self>) -> CallResult<()> {
        if self.queue_running.get() || self.halted() || self.storage.paused()? {
            return Ok(());
        }
        let _pass = QueuePass::new(self);
        for item in self.storage.queue_waiting()? {
            if let Err(why) = self.replayed(&item)? {
                self.end_item(&item, QueuedStartState::Cancelled, &why)?;
            }
        }
        let mut queues: Vec<String> = self
            .storage
            .queue_waiting()?
            .into_iter()
            .map(|item| item.queue)
            .collect();
        queues.dedup();
        for queue in queues {
            let mut held = std::collections::HashSet::new();
            loop {
                if self.halted() || self.storage.paused()? {
                    return Ok(());
                }
                if self.storage.queue_busy(&queue)? >= self.storage.queue_cap(&queue)? {
                    break;
                }
                let Some(item) = (if held.is_empty() {
                    self.storage.queue_next(&queue)?
                } else {
                    self.storage
                        .queue_waiting()?
                        .into_iter()
                        .find(|i| i.queue == queue && !held.contains(&i.id))
                }) else {
                    break;
                };
                let parent = match self.replayed(&item)? {
                    Ok(parent) => parent,
                    Err(why) => {
                        self.end_item(&item, QueuedStartState::Cancelled, &why)?;
                        continue;
                    }
                };
                if let Some(parent) = &parent
                    && self.storage.open_children(&parent.id)? >= MAX_CHILDREN
                {
                    self.once(
                        &self.queue_logs,
                        &queue,
                        &item.id,
                        &format!(
                            "queue {queue}: queued start {} waits: thread {} already has {MAX_CHILDREN} open threads",
                            item.id, parent.id
                        ),
                    );
                    break;
                }
                self.queue_logs.borrow_mut().remove(&queue);
                let fields = match record(Some(&item.params)) {
                    Ok(fields) => fields,
                    Err(error) => {
                        self.end_item(&item, QueuedStartState::Failed, error.message())?;
                        continue;
                    }
                };
                let error = match self
                    .start_as(
                        item.created_by.clone(),
                        parent,
                        fields,
                        None,
                        StartMode::Item(item.id.clone()),
                        None,
                        None,
                    )
                    .await
                {
                    Ok(_) => continue,
                    Err(error) if error.is_storage() => return Err(error.into()),
                    Err(error) => error,
                };
                if error.message() == MISSION_HELD {
                    held.insert(item.id);
                    continue;
                }
                if error.message() == SUPERSEDED {
                    self.end_item(&item, QueuedStartState::Cancelled, SUPERSEDED)?;
                    continue;
                }

                match self.replayed(&item)? {
                    Err(why) => self.end_item(&item, QueuedStartState::Cancelled, &why)?,
                    Ok(_) => self.end_item(&item, QueuedStartState::Failed, error.message())?,
                }
            }
        }
        Ok(())
    }

    /// Runs a queue pass beside the sweep, so a start waiting on its pane
    /// never holds it; a daemon stop waits for it.
    pub(super) fn queue_tick(self: &Rc<Self>) {
        if self.queue_running.get() || self.halted() {
            return;
        }
        let this = Rc::clone(self);
        let done = spawn_eager(async move {
            if let Err(error) = this.queue_pass().await {
                this.report(&error);
            }
        });
        self.track(&done);
    }

    /// The queue listing, open to every caller: no task text.
    pub fn queue_list(&self) -> CallResult<Value> {
        Ok(json!({ "items": to_json(&self.storage.queue_items()?) }))
    }

    /// Cancels a `queued` item: the owner and the chief any, a coordinator
    /// the items it queued, a specialist the items its sessions queued.
    pub fn queue_remove(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        if fields.keys().any(|key| key != "id") {
            return Err(CallError::Other("queue-remove takes only id".into()));
        }
        let id = text(&fields, "id")?;
        let by = actor(
            &self.storage,
            caller,
            "queue remove",
            "removes a queued start",
        )?;
        let Some(item) = self.storage.queue_item(&id)? else {
            return Err(CallError::Range(format!("unknown queued start {id}")));
        };
        let allowed = match &by {
            Actor::Owner | Actor::Exchange(_) => true,
            Actor::Coordinator { thread, .. } => item.parent.as_deref() == Some(thread.as_str()),
            Actor::Specialist { agent, .. } => {
                item.parent.is_none()
                    && self
                        .storage
                        .session(&item.created_by)?
                        .and_then(|session| session.agent)
                        .as_ref()
                        == Some(agent)
            }
        };
        if !allowed {
            return Err(CallError::Refused(format!(
                "queue remove refused: only the owner, {INTERLOCUTOR}, its coordinator or its specialist removes queued start {id}"
            )));
        }
        let label = actor_label(&by);
        if !self.storage.queue_end(
            &id,
            QueuedStartState::Cancelled,
            &format!("removed by {label}"),
        )? {
            let state = self
                .storage
                .queue_item(&id)?
                .map_or(item.state, |now| now.state);
            return Err(CallError::Refused(format!(
                "queue remove refused: queued start {id} is {state}"
            )));
        }
        self.log(&format!(
            "queue {}: queued start {id} ({}/{}) removed by {label}",
            item.queue, item.project, item.slug
        ));
        Ok(json!({ "removed": id }))
    }

    /// Sets a queue's cap, 1 to 8, for whoever may start a thread.
    pub fn queue_max(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        let (set_by, _) = self.starter(caller, &StartMode::Check)?;
        let fields = record(params)?;
        if fields
            .keys()
            .any(|key| !["queue", "max"].contains(&key.as_str()))
        {
            return Err(CallError::Other(
                "queue-max takes only queue and max".into(),
            ));
        }
        let queue = match fields.get("queue") {
            Some(Value::String(queue)) if valid_resource(queue) => queue.clone(),
            _ => return Err(CallError::Range(QUEUE_NAME.into())),
        };
        let Some(max) = fields
            .get("max")
            .and_then(Value::as_i64)
            .filter(|max| (1..=8).contains(max))
        else {
            return Err(CallError::Range(
                "max must be an integer from 1 to 8".into(),
            ));
        };
        self.storage.set_queue_cap(&queue, max, &set_by)?;
        self.log(&format!("queue {queue}: max {max}, set by {set_by}"));
        Ok(json!({ "queue": queue, "max": max }))
    }

    pub fn queue_hold(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        let (set_by, _) = self.starter(caller, &StartMode::Check)?;
        let fields = record(params)?;
        if fields
            .keys()
            .any(|key| !["queue", "hold"].contains(&key.as_str()))
        {
            return Err(CallError::Other(
                "queue-hold takes only queue and hold".into(),
            ));
        }
        let queue = match fields.get("queue") {
            Some(Value::String(queue)) if valid_resource(queue) => queue.clone(),
            _ => return Err(CallError::Range(QUEUE_NAME.into())),
        };
        let Some(hold) = fields.get("hold").and_then(Value::as_bool) else {
            return Err(CallError::Range("hold must be true or false".into()));
        };
        self.storage.set_queue_hold(&queue, hold, &set_by)?;
        let state = if hold { "on" } else { "off" };
        self.log(&format!("queue {queue}: hold {state}, set by {set_by}"));
        Ok(json!({ "queue": queue, "hold": hold }))
    }
}
