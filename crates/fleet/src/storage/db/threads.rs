//! Threads: records, state, branches, handovers, specialists and the prune pass.
use super::*;

/// What a thread has to do with a start sent between machines.
#[derive(Clone, Copy)]
pub(crate) enum DispatchLink<'a> {
    /// Another machine asked for it.
    Receipt(&'a str),
    /// It replaces the start this hub had sent.
    TakeOver(&'a str),
}

impl Storage {
    pub(crate) fn watchdog_ids(&self) -> Result<Vec<String>, StorageError> {
        self.with("read watchdog candidates",|conn|query_all(conn,"SELECT id FROM threads WHERE state IN ('working','failed') ORDER BY created_at,rowid",[],|row|row.get(0)))
    }

    pub fn record_thread(&self, thread: &NewThread) -> Result<ThreadRecord, StorageError> {
        self.record_thread_with_slack_review(thread, None)
    }

    pub fn record_thread_with_slack_review(
        &self,
        thread: &NewThread,
        review: Option<&SlackReview>,
    ) -> Result<ThreadRecord, StorageError> {
        let review = review.map(|review| SlackStart::Review(Box::new(review.clone())));
        self.record_thread_with_slack(thread, review.as_ref())
    }

    /// Records `thread` with what its Slack start owes in one transaction: when that
    /// fails, nothing is written, thread included.
    pub fn record_thread_with_slack(
        &self,
        thread: &NewThread,
        slack: Option<&SlackStart>,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(thread, slack, None, None, None, None, None, None)
    }

    /// Records the thread queued start `item` becomes and sets the item
    /// `started` with it, in one transaction; writes nothing, thread
    /// included, when the item is not `queued`.
    pub fn record_queued_thread(
        &self,
        thread: &NewThread,
        item: &str,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(thread, None, Some(item), None, None, None, None, None)
    }

    /// Records the thread of `order` and admits the order with it, in one transaction.
    pub fn record_order_thread(
        &self,
        thread: &NewThread,
        order: &NewOrder,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(
            thread,
            None,
            None,
            None,
            None,
            None,
            Some(&FactoryWork {
                order: Some(order.clone()),
                launch: None,
                provenance: None,
            }),
            None,
        )
    }

    /// Records the thread that this hub starts itself in place of its own
    /// unconfirmed `dispatch`, which it closes in the same transaction.
    pub fn record_taken_over_thread(
        &self,
        thread: &NewThread,
        dispatch: &str,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(
            thread,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(DispatchLink::TakeOver(dispatch)),
        )
    }

    /// Records the thread that another machine's `dispatch` asked for, with
    /// its receipt, in one transaction. Refused once the dispatch is settled.
    pub fn record_dispatched_thread(
        &self,
        thread: &NewThread,
        dispatch: &str,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_thread_for(
            thread,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(DispatchLink::Receipt(dispatch)),
        )
    }

    /// Recheck the original specialist event and bind its worker in the admission transaction.
    pub fn record_specialist_pr_thread(
        &self,
        thread: &NewThread,
        guard: &SpecialistStart,
    ) -> Result<ThreadRecord, StorageError> {
        self.record_pr_thread(thread, &guard.repo, guard.number, Some(guard))
    }

    pub(crate) fn record_pr_thread(
        &self,
        thread: &NewThread,
        repo: &str,
        number: i64,
        guard: Option<&SpecialistStart>,
    ) -> Result<ThreadRecord, StorageError> {
        let url = format!("https://github.com/{repo}/pull/{number}");
        self.record_thread_for(
            thread,
            None,
            None,
            guard,
            Some((number, &url)),
            None,
            None,
            None,
        )
    }

    pub fn thread_pr_target(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read assigned PR", |conn| {
            query_value(
                conn,
                "SELECT url FROM thread_pr_targets WHERE thread=?",
                [thread],
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_thread_for(
        &self,
        thread: &NewThread,
        slack: Option<&SlackStart>,
        item: Option<&str>,
        guard: Option<&SpecialistStart>,
        target: Option<(i64, &str)>,
        mission: Option<(&MissionBinding, Option<&str>)>,
        work: Option<&FactoryWork>,
        dispatch: Option<DispatchLink>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("record thread", |conn| transaction(conn, true, || {
            if let Some(guard) = guard {
                let status = guard.status_on(conn, true)?;
                if status == Followup::Busy {
                    // Not a storage fault: the start waits for the branch holder.
                    return Err(Failure::Refused(status.fact().into()));
                }
                if status != Followup::Missing {
                    return Err(Failure::Message(status.fact().into()));
                }
            }
            if matches!(slack, Some(SlackStart::Review(review) | SlackStart::ReviewAgain(review) | SlackStart::ReviewRetry { review, .. }) if review.thread != thread.id || thread.kind != Some(ThreadKind::Discussion)) {
                return Err(Failure::Message("a Slack review must bind its admitted discussion".into()));
            }
            if let Some(DispatchLink::TakeOver(dispatch)) = dispatch {
                dispatches::take_over_on(conn, dispatch, thread)?;
            }
            dispatches::slug_free_on(conn, &thread.project, &thread.slug)?;
            dispatches::replace_failed_on(conn, &thread.project, &thread.slug)?;
            if dispatch.is_some() {
                dispatches::no_thread_on(conn, &thread.project, &thread.slug)?;
            }
            let at = now();
            execute(
                conn,
                "INSERT INTO threads (id, project, slug, repo, dir, task, kind, state, created_by, created_at, updated_at, parent, model, effort, harness, profile, done_when) VALUES (?, ?, ?, ?, ?, ?, ?, 'starting', ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    thread.id,
                    thread.project,
                    thread.slug,
                    thread.repo,
                    thread.dir,
                    thread.task,
                    thread.kind.unwrap_or(ThreadKind::Thread),
                    thread.created_by,
                    at,
                    at,
                    thread.parent,
                    thread.model,
                    thread.effort,
                    thread.harness.map(HarnessKind::as_str),
                    thread.profile,
                    thread.done_when,
                ],
            )?;
            if let Some(DispatchLink::Receipt(dispatch)) = dispatch {
                dispatches::insert_receipt_on(conn, dispatch, &thread.id, &at)?;
            }
            if let Some((link, request)) = mission {
                if let Some(key) = request
                    && execute(conn,
                        "UPDATE review_tracking SET worker=? WHERE request=? AND stopped IS NULL
                         AND (worker IS NULL OR NOT EXISTS(
                           SELECT 1 FROM threads WHERE id=review_tracking.worker
                             AND state NOT IN ('failed','resolved')))",
                        params![thread.id, key])? != 1
                {
                    return Err(Failure::Refused("review assignment changed".into()));
                }
                execute(conn,
                    "INSERT INTO mission_threads(thread,issue,grant_id,role) VALUES(?,?,?,?)",
                    params![thread.id, link.issue, link.grant, link.role])?;
            }
            if let Some(guard) = guard {
                guard.bind(conn, &thread.id)?;
            }
            if let Some(work) = work {
                work.admit_on(conn, thread, &at)?;
            }
            if let Some((number,url))=target {
                execute(conn,"INSERT INTO thread_pr_targets(thread,url) VALUES(?,?)",params![thread.id,url])?;
                execute(conn,"UPDATE threads SET pr_number=?,pr_url=?,pr_state=? WHERE id=?",params![number,url,PrState::Open,thread.id])?;
            }
            match slack {
                Some(SlackStart::Review(review)) => insert_slack_review_on(conn, review, false)?,
                Some(SlackStart::ReviewAgain(review)) => {
                    insert_slack_review_on(conn, review, true)?;
                }
                Some(SlackStart::ReviewRetry { from, review }) => {
                    slack_review_retries::take_over_on(conn, from, review)?;
                }
                Some(SlackStart::Origin) => {
                    execute(
                        conn,
                        "INSERT INTO slack_origins (thread, created_at) VALUES (?, ?)",
                        params![thread.id, at],
                    )?;
                }
                Some(SlackStart::Ticket(ticket)) => {
                    execute(
                        conn,
                        "INSERT INTO slack_origins (thread, created_at) VALUES (?, ?)",
                        params![thread.id, at],
                    )?;
                    slack_tickets::insert_slack_ticket_on(conn, &thread.id, ticket, &at)?;
                }
                None => {}
            }
            if let Some(item) = item
                && execute(
                    conn,
                    "UPDATE queued_starts SET state = 'started', thread = ?, updated_at = ? WHERE id = ? AND state = 'queued'",
                    params![thread.id, at, item],
                )? != 1
            {
                return Err(Failure::Message(format!("queued start {item} is not queued")));
            }
            thread_by_id(conn, &thread.id)
        }))
    }

    /// Threads whose agent is at work or waits for an answer, workers
    /// included.
    pub fn running_threads(&self) -> Result<u64, StorageError> {
        self.with("count running threads", |conn| {
            Ok(query_value::<i64>(
                conn,
                "SELECT count(*) FROM threads WHERE state IN ('starting', 'working', 'blocked')",
                [],
            )?
            .map_or(0, i64::unsigned_abs))
        })
    }

    pub fn set_thread_plan(&self, id: &str) -> Result<(), StorageError> {
        self.with("set thread plan", |conn| {
            execute(
                conn,
                "UPDATE threads SET plan = 1 WHERE id = ?",
                params![id],
            )?;
            Ok(())
        })
    }

    pub fn set_budget_from(&self, id: &str, at: &str) -> Result<(), StorageError> {
        self.with("set thread budget start", |conn| {
            execute(
                conn,
                "UPDATE threads SET budget_from = ? WHERE id = ?",
                params![at, id],
            )?;
            Ok(())
        })
    }

    pub fn thread(&self, id: &str) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM threads WHERE id = ?",
                params![id],
                thread_row,
            )
        })
    }

    /// Top-level threads (an orphan worker included) of any kind but `discussion`, not resolved, created at or after `since`.
    pub fn progress_threads(&self, since: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read progress threads", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM threads WHERE (parent IS NULL OR ",
                    orphan!("threads"),
                    ") AND kind <> 'discussion' AND state <> 'resolved' AND created_at >= ? ORDER BY created_at, rowid"
                ),
                params![since],
                thread_row,
            )
        })
    }

    pub fn thread_label(&self, id: &str) -> Result<String, StorageError> {
        Ok(self.thread(id)?.map_or_else(
            || id.to_string(),
            |thread| format!("{}/{}", thread.project, thread.slug),
        ))
    }

    pub fn asker_label(&self, from: &QuestionFrom) -> Result<String, StorageError> {
        match from {
            QuestionFrom::Agent(name) => Ok(name.clone()),
            QuestionFrom::Thread(id) => self.thread_label(id),
        }
    }

    pub fn thread_by_ref(&self, reference: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        if let Some(thread) = self.thread(reference)? {
            return Ok(vec![thread]);
        }
        let (project, slug) = match reference.split_once('/') {
            Some((project, slug)) => (Some(project), slug),
            None => (None, reference),
        };
        self.with("read threads by slug", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE (state <> 'resolved' OR kept IS NOT NULL) AND slug = ? AND (? IS NULL OR project = ?) ORDER BY created_at, rowid",
                params![slug, project, project],
                thread_row,
            )
        })
    }

    pub fn resolved_threads_by_ref(
        &self,
        reference: &str,
    ) -> Result<Vec<ThreadRecord>, StorageError> {
        let (project, slug) = match reference.split_once('/') {
            Some((project, slug)) => (Some(project), slug),
            None => (None, reference),
        };
        self.with("read resolved thread by slug", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'resolved' AND slug = ? AND (? IS NULL OR project = ?) ORDER BY resolved_at DESC, rowid DESC",
                params![slug, project, project],
                thread_row,
            )
        })
    }

    /// `prepareThread(id, git)`: `git` is `(branch, base)` or none.
    pub fn prepare_thread(
        &self,
        id: &str,
        git: Option<(&str, &str)>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("prepare thread", |conn| {
            let at = now();
            execute(
                conn,
                "UPDATE threads SET branch = ?, base = ?, prepared_at = ?, updated_at = ? WHERE id = ?",
                params![git.map(|(branch, _)| branch), git.map(|(_, base)| base), at, at, id],
            )?;
            thread_by_id(conn, id)
        })
    }

    /// `setThreadState`: `state` is anything but `Resolved`
    /// (`resolve_thread` resolves).
    pub fn set_thread_state(
        &self,
        id: &str,
        state: ThreadState,
        fields: &ThreadFields,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("set thread state", |conn| {
            let at = now();
            execute(
                conn,
                // Another session drops the last one's note.
                "UPDATE threads SET state = ?1, session_id = coalesce(?2, session_id), note = CASE WHEN ?2 IS NULL OR session_id IS ?2 THEN note END, note_at = CASE WHEN ?2 IS NULL OR session_id IS ?2 THEN note_at END, error = ?3, updated_at = ?4, slept_at = CASE WHEN ?1 = 'sleeping' AND state <> 'sleeping' THEN ?4 ELSE slept_at END WHERE id = ?5",
                params![state, fields.session_id, fields.error, at, id],
            )?;
            thread_by_id(conn, id)
        })
    }

    /// Every project with a live Claude thread, kept ones included, sorted.
    pub fn live_claude_projects(&self) -> Result<Vec<String>, StorageError> {
        self.with("read live Claude projects", |conn| {
            query_all(
                conn,
                "SELECT DISTINCT project FROM threads WHERE (state <> 'resolved' OR kept IS NOT NULL) AND harness = 'claude' ORDER BY project",
                [],
                |row| row.get(0),
            )
        })
    }

    pub fn live_threads(
        &self,
        project: Option<&str>,
        limit: i64,
    ) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read live threads", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM threads WHERE (state <> 'resolved' OR kept IS NOT NULL) AND (? IS NULL OR project = ?) ORDER BY state = 'resolved', created_at, rowid LIMIT ?",
                params![project, project, limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    pub fn recent_families(
        &self,
        since: &str,
        limit: i64,
    ) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read recent threads", |conn| {
            let rows = query_all(
                conn,
                "WITH recent AS (SELECT id, parent FROM threads WHERE state = 'resolved' AND resolved_at >= ?1) SELECT *, count(*) OVER () AS total FROM threads WHERE id IN (SELECT id FROM recent) OR id IN (SELECT parent FROM recent WHERE parent IS NOT NULL) OR parent IN (SELECT id FROM recent) OR parent IN (SELECT parent FROM recent WHERE parent IS NOT NULL) ORDER BY created_at, rowid LIMIT ?2",
                params![since, limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    pub fn resolved_threads(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read resolved threads", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM threads WHERE state = 'resolved' AND resolved_at > ? AND resolved_at <= ? ORDER BY resolved_at, rowid LIMIT ?",
                params![since, until, limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    pub(crate) fn cache_cleanup_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read cache cleanup threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE repo IS NOT NULL AND state IN ('sleeping', 'resolved', 'working', 'blocked', 'failed')",
                [],
                thread_row,
            )
        })
    }

    pub fn kept_threads(&self, limit: i64) -> Result<Page<ThreadRecord>, StorageError> {
        self.with("read kept threads", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM threads WHERE state = 'resolved' AND kept IS NOT NULL ORDER BY resolved_at, rowid LIMIT ?",
                params![limit],
                thread_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(thread, _)| thread).collect(),
                total,
            })
        })
    }

    /// `resolveThread`: `None` when the thread is unknown, starting or
    /// already resolved.
    pub fn resolve_thread(
        &self,
        id: &str,
        resolved: &Resolved,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("resolve thread", |conn| {
            transaction(conn, false, || {
                let at = now();
                let done = execute(
                    conn,
                    "UPDATE threads SET state = 'resolved', session_id = NULL, error = NULL, resolution = ?, resolved_at = ?, resolved_head = ?, kept = ?, updated_at = ? WHERE id = ? AND state NOT IN ('starting', 'resolved')",
                    params![resolved.resolution, at, resolved.head, resolved.kept, at, id],
                )?;
                if done == 0 {
                    return Ok(None);
                }
                execute(
                    conn,
                    "UPDATE questions SET status = 'withdrawn' WHERE from_thread = ? AND status = 'open'",
                    params![id],
                )?;
                execute(
                    conn,
                    "UPDATE asks SET status = 'expired' WHERE to_agent = ? AND status = 'open'",
                    params![format!("{THREAD_ASK}{id}")],
                )?;
                execute(
                    conn,
                    "UPDATE deferred_handovers SET state = 'cancelled', error = ?, updated_at = ? WHERE thread = ? AND state = 'waiting'",
                    params![THREAD_RESOLVED, at, id],
                )?;
                Ok(Some(thread_by_id(conn, id)?))
            })
        })
    }

    pub fn set_thread_branch(&self, id: &str, branch: &str) -> Result<(), StorageError> {
        self.with("set thread branch", |conn| {
            execute(
                conn,
                "UPDATE threads SET branch = ?, updated_at = ? WHERE id = ?",
                params![branch, now(), id],
            )?;
            Ok(())
        })
    }

    pub fn set_thread_kept(
        &self,
        id: &str,
        kept: Option<&str>,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("set thread kept", |conn| {
            let done = execute(
                conn,
                "UPDATE threads SET kept = ?, updated_at = ? WHERE id = ? AND state = 'resolved'",
                params![kept, now(), id],
            )?;
            if done == 0 {
                Ok(None)
            } else {
                Ok(Some(thread_by_id(conn, id)?))
            }
        })
    }

    /// Records a failed cleanup of a kept worktree: the attempts so far and
    /// when to try again, `None` once it is given up.
    pub fn kept_retry(
        &self,
        id: &str,
        attempts: i64,
        retry_at: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("set kept retry", |conn| {
            execute(
                conn,
                "UPDATE threads SET kept_attempts = ?, kept_retry_at = ? WHERE id = ? AND state = 'resolved'",
                params![attempts, retry_at, id],
            )?;
            Ok(())
        })
    }

    pub fn kept_to_clean(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read kept threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'resolved' AND kept IS NOT NULL AND decider_at IS NULL ORDER BY resolved_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Unresolved `failed` threads that have no open question and no handled
    /// `decider_incidents` row for their current `(id, updated_at)` failure
    /// generation. Never reads or mutates `threads.decider_at`. A pending review starts
    /// again by itself, so it is left out.
    pub fn failed_threads_for_decider(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read failed threads for decider", |conn| {
            query_all(
                conn,
                &format!(
                    "SELECT t.* FROM threads t
                 WHERE t.state = 'failed'
                   AND {NOT_A_PENDING_REVIEW}
                   AND NOT EXISTS (
                       SELECT 1 FROM questions q
                       WHERE q.from_thread = t.id AND q.status = 'open'
                   )
                   AND NOT EXISTS (
                       SELECT 1 FROM decider_incidents d
                       WHERE d.kind = 'failed-thread'
                         AND d.item_key = t.id
                         AND d.generation = t.updated_at
                         AND d.handled_at IS NOT NULL
                   )
                 ORDER BY t.updated_at, t.rowid"
                ),
                [],
                thread_row,
            )
        })
    }

    pub fn starting_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read starting threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'starting' ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// The live threads that work in a repository.
    pub fn live_repo_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read live threads of a repository", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE repo IS NOT NULL AND state IN ('starting', 'working', 'blocked', 'sleeping') ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// `prThreads`: live threads with a branch.
    pub fn pr_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read PR threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE branch IS NOT NULL AND state IN ('working', 'blocked', 'sleeping') ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn set_thread_pr(
        &self,
        id: &str,
        pr: Option<&ThreadPr>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("set thread PR", |conn| {
            let at = now();
            let passed = pr.is_some_and(|pr| {
                pr.state == PrState::Open
                    && pr.waiting.as_deref() != Some("checks running")
                    && pr.waiting.as_deref() != Some("checks failed")
            });
            execute(
                conn,
                "UPDATE threads SET pr_number = ?, pr_url = ?, pr_state = ?, pr_waiting = ?, updated_at = ?, checks_passed_at = CASE WHEN ? THEN ? ELSE checks_passed_at END WHERE id = ?",
                params![
                    pr.map(|pr| pr.number),
                    pr.map(|pr| pr.url.as_str()),
                    pr.map(|pr| pr.state),
                    pr.and_then(|pr| pr.waiting.as_deref()),
                    at,
                    i64::from(passed),
                    at,
                    id,
                ],
            )?;
            thread_by_id(conn, id)
        })
    }

    pub fn set_thread_ready(&self, id: &str, head: Option<&str>) -> Result<(), StorageError> {
        self.with("set thread ready", |conn| {
            execute(
                conn,
                "UPDATE threads SET pr_ready = ? WHERE id = ? AND pr_ready IS NOT ?",
                params![head, id, head],
            )?;
            Ok(())
        })
    }

    pub fn open_children(&self, parent: &str) -> Result<i64, StorageError> {
        self.with("count open children", |conn| {
            let open: Option<i64> = query_value(
                conn,
                "SELECT count(*) AS open FROM threads t WHERE t.parent = ? AND (t.state NOT IN ('resolved', 'failed') OR (t.state = 'failed' AND EXISTS (SELECT 1 FROM sessions s WHERE s.thread = t.id AND s.ended_at IS NULL)))",
                params![parent],
            )?;
            Ok(open.unwrap_or(0))
        })
    }

    /// Each specialist with the repos it lists, lowercased.
    pub fn set_specialists(&self, roster: impl IntoIterator<Item = (String, Vec<String>)>) {
        *self.specialists.borrow_mut() = roster.into_iter().collect();
    }

    /// The live rules that start a worker on a PR event.
    pub fn set_live_starts(&self, rules: impl IntoIterator<Item = LiveStart>) {
        *self.live_starts.borrow_mut() = rules.into_iter().collect();
    }

    /// A live start rule takes this PR event: same kind and repo, a trusted
    /// wake for feedback, raised after the rule began, and the rule has not
    /// failed on it. A failed start leaves the event to the specialist.
    fn live_start_covers(&self, event: &OwnerEvent) -> Result<bool, StorageError> {
        let repo = event.text("repo").to_lowercase();
        let rules: Vec<String> = self
            .live_starts
            .borrow()
            .iter()
            .filter(|rule| {
                rule.kind == event.kind
                    && (rule.repos.is_empty() || rule.repos.contains(&repo))
                    && (event.kind != EventKind::Feedback || event.has_trusted_wake())
            })
            .map(|rule| rule.name.clone())
            .collect();
        for name in rules {
            let covered = self.with("read live start rule", |conn| {
                let since: Option<String> = query_value(
                    conn,
                    "SELECT since FROM automation_rules WHERE name = ?",
                    params![name],
                )?;
                Ok(since.is_some_and(|since| event.created_at >= since)
                    && !exists(
                        conn,
                        "SELECT 1 FROM automation_runs WHERE automation = ? AND event = ? AND outcome = 'failed'",
                        params![name, event.id],
                    )?)
            })?;
            if covered {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A source the daemon polls, expected from `since` (ms).
    pub fn expect_source(&self, name: &str, since: i64) {
        self.reads
            .borrow_mut()
            .entry(name.to_string())
            .or_insert((since, None));
    }

    /// A source was read at `at` (ms).
    pub fn note_read(&self, name: &str, at: i64) {
        let mut reads = self.reads.borrow_mut();
        let entry = reads.entry(name.to_string()).or_insert((at, None));
        entry.1 = Some(at);
    }

    /// A source with nothing to poll: no freshness to show until it reads again.
    pub fn forget_source(&self, name: &str) {
        self.reads.borrow_mut().remove(name);
    }

    /// Each expected source with when it was expected and last read, by name.
    pub fn source_reads(&self) -> Vec<(String, i64, Option<i64>)> {
        self.reads
            .borrow()
            .iter()
            .map(|(name, (since, read))| (name.clone(), *since, *read))
            .collect()
    }

    pub fn is_specialist(&self, agent: &str) -> bool {
        self.specialists.borrow().contains_key(agent)
    }

    /// The specialist that lists `repo` (`owner/name`, any case), the first
    /// by name.
    pub fn repo_specialist(&self, repo: &str) -> Option<String> {
        let repo = repo.to_lowercase();
        self.specialists
            .borrow()
            .iter()
            .find(|(_, repos)| repos.contains(&repo))
            .map(|(agent, _)| agent.clone())
    }

    /// The specialist an open event wakes: a PR event with no thread on a
    /// repo it lists (the first by name) that no live start rule takes, or a
    /// failed thread one of its sessions started.
    pub fn event_specialist(&self, event: &OwnerEvent) -> Result<Option<String>, StorageError> {
        match event.kind {
            EventKind::Feedback | EventKind::Red | EventKind::Conflict
                if event.thread.is_none() =>
            {
                let Some(owner) = self.specialist_pr_owner(event)? else {
                    return Ok(None);
                };
                if owner.covered_by_live_sibling() {
                    Ok(None)
                } else if owner.tick.is_some() {
                    Ok(owner.agent)
                } else if self.live_start_covers(event)? {
                    Ok(None)
                } else {
                    Ok(self.repo_specialist(event.text("repo")))
                }
            }
            EventKind::Thread => match self.thread(&event.subject)? {
                Some(thread) => self.specialist_of(&thread),
                None => Ok(None),
            },
            _ => Ok(None),
        }
    }

    /// The specialist whose session started `thread`, if one did.
    pub fn specialist_of(&self, thread: &ThreadRecord) -> Result<Option<String>, StorageError> {
        Ok(self
            .session(&thread.created_by)?
            .and_then(|session| session.agent)
            .filter(|agent| self.is_specialist(agent)))
    }

    /// The newest `limit` threads the sessions of `agent` started after
    /// `since`, oldest first.
    pub fn threads_started_by(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read threads started by agent", |conn| {
            let mut threads = query_all(
                conn,
                "SELECT * FROM threads WHERE created_by IN (SELECT id FROM sessions WHERE agent = ?) AND created_at > ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, since, limit],
                thread_row,
            )?;
            threads.reverse();
            Ok(threads)
        })
    }

    pub fn thread_children(&self, parent: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read thread children", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE parent = ? ORDER BY created_at, rowid",
                params![parent],
                thread_row,
            )
        })
    }

    pub fn newest_thread(
        &self,
        project: &str,
        slug: &str,
        since: &str,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read newest thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM threads WHERE project = ? AND slug = ? AND created_at >= ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![project, slug, since],
                thread_row,
            )
        })
    }

    /// The newest top-level, non-discussion thread of `slug` in any project
    /// since `since`.
    pub fn newest_thread_anywhere(
        &self,
        slug: &str,
        since: &str,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("read newest thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM threads WHERE slug = ? AND parent IS NULL AND COALESCE(kind, '') <> 'discussion' AND created_at >= ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![slug, since],
                thread_row,
            )
        })
    }

    /// Whether `thread` has a coordinator that is neither resolved nor failed.
    pub fn has_open_coordinator(&self, thread: &ThreadRecord) -> Result<bool, StorageError> {
        Ok(match thread.parent.as_deref() {
            Some(parent) => self.thread(parent)?.is_some_and(|parent| {
                !matches!(parent.state, ThreadState::Resolved | ThreadState::Failed)
            }),
            None => false,
        })
    }

    /// An open worker whose coordinator is resolved, failed or gone: it is
    /// treated as a top-level thread.
    pub fn is_orphan(&self, thread: &ThreadRecord) -> Result<bool, StorageError> {
        Ok(thread.parent.is_some()
            && !matches!(thread.state, ThreadState::Resolved | ThreadState::Failed)
            && !self.has_open_coordinator(thread)?)
    }

    pub fn child_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read child threads", |conn| {
            query_all(
                conn,
                "SELECT t.* FROM threads t JOIN threads p ON p.id = t.parent WHERE p.state NOT IN ('resolved', 'failed') ORDER BY t.created_at, t.rowid",
                [],
                thread_row,
            )
        })
    }

    /// One transaction: the thread's next harness, model, effort and step,
    /// the session still to end, and the wake that starts the next session.
    pub fn hand_over(&self, id: &str, next: &Handover) -> Result<ThreadRecord, StorageError> {
        self.hand_over_for_retry(id, next, None)
    }

    pub(crate) fn hand_over_for_retry(
        &self,
        id: &str,
        next: &Handover,
        own_event: Option<&str>,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("hand over thread", |conn| {
            transaction(conn, true, || hand_over_in(conn, id, next, own_event))
        })
    }

    /// A thread's kind and profile after `fleet.toml` changed under it;
    /// `reset` drops the model and effort chosen for another kind.
    pub fn set_thread_profile(
        &self,
        id: &str,
        harness: Option<HarnessKind>,
        profile: Option<&str>,
        reset: bool,
    ) -> Result<(), StorageError> {
        self.with("set thread profile", |conn| {
            execute(
                conn,
                "UPDATE threads SET model = CASE WHEN ?4 THEN NULL ELSE model END, effort = CASE WHEN ?4 THEN NULL ELSE effort END, harness = ?1, profile = ?2 WHERE id = ?3",
                params![harness.map(HarnessKind::as_str), profile, id, reset],
            )?;
            Ok(())
        })
    }

    /// When the usage limit a thread's last turn stopped on resets; none
    /// once its resume wake is recorded.
    pub fn set_limited_until(&self, id: &str, until: Option<&str>) -> Result<(), StorageError> {
        self.with("set limited until", |conn| {
            execute(
                conn,
                "UPDATE threads SET limited_until = ? WHERE id = ?",
                params![until, id],
            )?;
            Ok(())
        })
    }

    /// The progress line of a thread and when it was written; none clears both.
    pub fn set_thread_note(
        &self,
        id: &str,
        note: Option<(&str, &str)>,
    ) -> Result<(), StorageError> {
        self.with("set thread note", |conn| {
            execute(
                conn,
                "UPDATE threads SET note = ?, note_at = ? WHERE id = ?",
                params![note.map(|(text, _)| text), note.map(|(_, at)| at), id],
            )?;
            Ok(())
        })
    }

    pub fn clear_handover(&self, id: &str) -> Result<(), StorageError> {
        self.with("clear handover", |conn| {
            execute(
                conn,
                "UPDATE threads SET handover_from = NULL WHERE id = ?",
                params![id],
            )?;
            Ok(())
        })
    }

    /// Threads whose handover has a session still to end.
    pub fn handing_over(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read handovers", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE handover_from IS NOT NULL ORDER BY updated_at",
                [],
                thread_row,
            )
        })
    }

    pub fn set_thread_reported(&self, id: &str, reported: &str) -> Result<(), StorageError> {
        self.with("set thread reported", |conn| {
            execute(
                conn,
                "UPDATE threads SET reported = ? WHERE id = ?",
                params![reported, id],
            )?;
            Ok(())
        })
    }

    /// Records why a thread is resolved; `None` drops the reason of an earlier resolve.
    pub fn set_resolve_reason(&self, id: &str, reason: Option<&str>) -> Result<(), StorageError> {
        self.with("set resolve reason", |conn| {
            execute(
                conn,
                "UPDATE threads SET resolve_reason = ? WHERE id = ?",
                params![reason, id],
            )?;
            Ok(())
        })
    }

    /// Records what a thread says proves it is done.
    pub fn set_done_evidence(&self, id: &str, evidence: &str) -> Result<(), StorageError> {
        self.with("set done evidence", |conn| {
            execute(
                conn,
                "UPDATE threads SET done_evidence = ? WHERE id = ?",
                params![evidence, id],
            )?;
            Ok(())
        })
    }

    pub fn mark_thread_done(&self, id: &str, at: &str) -> Result<bool, StorageError> {
        self.with("mark thread done", |conn| {
            Ok(execute(
                conn,
                "UPDATE threads SET done_at = ?, updated_at = ? WHERE id = ? AND kind = 'discussion' AND state IN ('working', 'blocked') AND done_at IS NULL",
                params![at, at, id],
            )? == 1)
        })
    }

    pub fn done_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read done threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE done_at IS NOT NULL AND state IN ('working', 'blocked') ORDER BY done_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// `prune(before)`: deletes what finished before the cut, in one
    /// immediate transaction, and counts it.
    pub fn prune(&self, before: &str) -> Result<PruneCounts, StorageError> {
        self.with("prune", |conn| {
            transaction(conn, true, || {
                let run = |sql: &str| -> Res<i64> {
                    Ok(i64::try_from(execute(conn, sql, params![before])?).unwrap_or(i64::MAX))
                };
                let undelivered_local_diag = "SELECT thread FROM slack_reviews WHERE channel = '' AND reaction = 'unavailable' AND json_valid(result) AND json_extract(result, '$.verdict') IN ('failed', 'inconclusive') AND NOT EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'review' AND p.item = slack_reviews.thread AND p.generation = 'diagnostic')";
                let gone = format!(
                    "SELECT id FROM threads WHERE state = 'resolved' AND kept IS NULL AND resolved_at < ? AND id NOT IN (SELECT thread FROM review_followups WHERE state = 'open') AND id NOT IN ({undelivered_local_diag})"
                );
                let (threads, wakes, source_asks) = thread_prune::delete_thread_rows(conn, &gone, &before)?;
                let questions = run(
                    "DELETE FROM questions WHERE status <> 'open' AND created_at < ?
                     AND (from_thread IS NULL AND chain NOT LIKE 'breaker:%' OR from_thread NOT IN (SELECT id FROM threads))
                     AND id NOT IN (SELECT question_id FROM wakes WHERE question_id IS NOT NULL)
                     AND id NOT IN (SELECT question FROM tickets WHERE state = 'asking' AND question IS NOT NULL)
                     AND (project IS NULL OR session_id IS NOT NULL OR from_agent IS NULL OR status <> 'answered' OR answer_key IS NOT 'go'
                          OR NOT EXISTS (
                              SELECT 1 FROM tickets t
                              WHERE t.project = questions.project
                                AND 'ticket:' || t.identifier = questions.chain
                                AND t.state NOT IN ('skipped', 'done', 'stopped')
                          ))",
                )?;
                let asks = source_asks + run("DELETE FROM asks WHERE status <> 'open' AND created_at < ?")?;
                let proposals = run("DELETE FROM proposals WHERE status IN ('rejected', 'expired', 'done', 'failed') AND created_at < ?")?;
                let ticks = i64::try_from(execute(
                    conn,
                    "DELETE FROM ticks WHERE id IN (SELECT id FROM (SELECT id, outcome, ended_at, row_number() OVER (PARTITION BY agent, trigger ORDER BY admitted_at DESC, rowid DESC) AS n FROM ticks) WHERE n > ? AND outcome IS NOT NULL AND ended_at < ?) AND id NOT IN (SELECT tick FROM owner_events WHERE tick IS NOT NULL AND closed_at IS NULL AND kind IN ('red','feedback','conflict'))",
                    params![KEPT_TICKS, before],
                )?)
                .unwrap_or(i64::MAX);
                run(&format!("DELETE FROM slack_posts WHERE kind <> 'ready' AND closed_at < ? AND NOT (kind = 'review' AND item IN (SELECT thread FROM slack_reviews WHERE reaction = 'pending')) AND NOT (kind = 'review' AND generation = 'diagnostic' AND item IN (SELECT thread FROM slack_reviews WHERE channel = '' AND reaction = 'unavailable')) AND NOT (kind = 'event' AND item IN (SELECT id FROM owner_events WHERE {ROUTINE_REPORT}))"))?;
                run("DELETE FROM slack_posts WHERE kind = 'ready' AND closed_at < ? AND thread NOT IN (SELECT id FROM threads)")?;
                run("DELETE FROM slack_notification_routes WHERE created_at < ? AND NOT EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind=slack_notification_routes.kind AND p.item=slack_notification_routes.item AND p.generation=slack_notification_routes.generation) AND NOT EXISTS (SELECT 1 FROM slack_sending s WHERE s.kind=slack_notification_routes.kind AND s.item=slack_notification_routes.item AND s.generation=slack_notification_routes.generation)")?;
                run(&format!("DELETE FROM slack_reviews WHERE reacted_at < ? AND thread NOT IN (SELECT thread FROM review_followups WHERE state = 'open') AND thread NOT IN ({undelivered_local_diag}) AND thread NOT IN (SELECT id FROM threads WHERE state <> 'resolved') AND NOT EXISTS (SELECT 1 FROM slack_review_sources s JOIN slack_reviews pending ON pending.channel = s.channel AND s.ts IN (pending.request_ts, pending.root_ts) WHERE s.thread = slack_reviews.thread AND pending.reaction = 'pending')"))?;
                execute(
                    conn,
                    "DELETE FROM slack_digest WHERE posted_at < ? AND NOT (kind = 'event' AND item IN (SELECT id FROM owner_events WHERE closed_at IS NULL))",
                    params![iso_string(now_ms() - DIGEST_KEPT_MS)],
                )?;
                run("DELETE FROM journal WHERE at < ?")?;
                run("DELETE FROM slack_tickets WHERE state <> 'pending' AND settled_at < ?")?;
                run("DELETE FROM linear_fix_grants WHERE created_at < ?")?;
                run("DELETE FROM slack_origins WHERE created_at < ? AND thread NOT IN (SELECT id FROM threads WHERE state <> 'resolved')")?;
                run("DELETE FROM review_followups WHERE state = 'closed' AND updated_at < ?")?;
                run("DELETE FROM slack_inbox WHERE state IN ('done', 'interrupted') AND created_at < ? AND NOT (kind = 'chief' AND target IS NOT NULL AND ts = (SELECT max(ts) FROM slack_inbox AS mark WHERE mark.channel = slack_inbox.channel AND mark.kind = 'chief' AND mark.target IS NOT NULL AND coalesce(mark.thread_ts, mark.ts) = coalesce(slack_inbox.thread_ts, slack_inbox.ts)))")?;
                run(&format!("DELETE FROM owner_events WHERE closed_at < ? AND id NOT IN (SELECT item FROM slack_posts WHERE kind = 'event') AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed')) AND NOT (kind IN ('red','feedback','conflict') AND thread IS NOT NULL AND thread IN (SELECT id FROM threads WHERE state IN ('starting','working','blocked','sleeping'))) AND NOT (kind IN ('red','feedback','conflict') AND tick IS NOT NULL AND tick IN (SELECT id FROM ticks WHERE ended_at IS NULL AND trigger='events')) AND NOT ({ROUTINE_REPORT})"))?;
                run(&format!("DELETE FROM slack_posts WHERE kind = 'event' AND item IN ({ROUTINE_GONE})"))?;
                run(&format!("DELETE FROM owner_events WHERE id IN ({ROUTINE_GONE})"))?;
                let reviews = run("DELETE FROM reviews WHERE state <> 'running' AND coalesce(ended_at, seen_at) < ? AND rowid <> (SELECT max(rowid) FROM reviews AS last WHERE last.repo = reviews.repo AND last.number = reviews.number)")?;
                let briefs = run("DELETE FROM briefs WHERE created_at < ? AND id <> (SELECT id FROM briefs ORDER BY created_at DESC, rowid DESC LIMIT 1)")?;
                run("DELETE FROM queued_starts WHERE state IN ('failed', 'cancelled') AND updated_at < ?")?;
                run("DELETE FROM deferred_handovers WHERE state <> 'waiting' AND updated_at < ?")?;
                let sessions = run(&format!("DELETE FROM sessions WHERE ended_at IS NOT NULL AND ended_at < ? AND (thread IS NULL OR thread NOT IN (SELECT id FROM threads)) AND coalesce(chain, '') NOT IN (SELECT '{ADVERSARY_CHAIN}' || id FROM threads) {}", thread_prune::SESSION_REFERENCES))?;
                let runs = run("DELETE FROM daemon_runs WHERE ended_at IS NOT NULL AND ended_at < ? AND id NOT IN (SELECT run_id FROM sessions) AND id < (SELECT max(id) - 1 FROM daemon_runs)")?;
                execute(conn, "DELETE FROM health_buckets WHERE hour <= ? - 3600000", params![parse_ms(before).unwrap_or(i64::MIN)])?;
                Ok(PruneCounts {
                    threads,
                    wakes,
                    questions,
                    asks,
                    proposals,
                    ticks,
                    reviews,
                    briefs,
                    sessions,
                    runs,
                })
            })
        })
    }
}
