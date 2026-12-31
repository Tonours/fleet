//! Owner PRs and events, with the ticks they admit.
use super::*;

/// The live threads, discussions aside, whose panes ran for `?2` milliseconds or more
/// at `?1`, counted from the start of their budget.
/// The `+` keeps `kind` from choosing the index: without statistics SQLite
/// would read every pane session once per live thread.
#[doc(hidden)]
pub const THREADS_OVER_BUDGET: &str = "SELECT * FROM threads t WHERE t.state NOT IN ('resolved', 'failed') AND t.kind != 'discussion' AND (SELECT COALESCE(SUM(MAX(0, CAST(ROUND((MIN(julianday(COALESCE(s.ended_at, ?1)), julianday(?1)) - MAX(julianday(s.started_at), julianday(COALESCE(t.budget_from, t.created_at)))) * 86400000) AS INTEGER))), 0) FROM sessions s WHERE s.thread = t.id AND +s.kind = 'pane') >= ?2 ORDER BY t.created_at, t.rowid";

impl Storage {
    pub fn owner_prs(&self) -> Result<Vec<OwnerPr>, StorageError> {
        self.with("read owner prs", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_prs ORDER BY repo, number",
                [],
                owner_pr_row,
            )
        })
    }

    pub fn owner_pr(&self, repo: &str, number: i64) -> Result<Option<OwnerPr>, StorageError> {
        self.with("read owner pr", |conn| {
            query_one(
                conn,
                "SELECT * FROM owner_prs WHERE repo = ? AND number = ?",
                params![repo, number],
                owner_pr_row,
            )
        })
    }

    pub fn apply_events(
        &self,
        changes: &EventChanges,
        at: &str,
    ) -> Result<Vec<String>, StorageError> {
        let mut pr_added = false;
        let added = self.with("apply owner events", |conn| {
            transaction(conn, true, || {
                for repo in &changes.repos {
                    execute(
                        conn,
                        "INSERT OR IGNORE INTO watched_repos (repo, since) VALUES (?, ?)",
                        params![repo, at],
                    )?;
                }
                for pr in &changes.prs {
                    execute(
                        conn,
                        "INSERT OR REPLACE INTO owner_prs (repo, number, url, title, draft, ready, red, conflict, seen, review) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        params![
                            pr.repo,
                            pr.number,
                            pr.url,
                            pr.title,
                            pr.draft,
                            pr.ready,
                            pr.red,
                            pr.conflict,
                            json_text(&pr.seen)?,
                            json_text(&pr.review)?
                        ],
                    )?;
                }
                for (repo, number) in &changes.gone {
                    execute(
                        conn,
                        "DELETE FROM owner_prs WHERE repo = ? AND number = ?",
                        params![repo, number],
                    )?;
                }
                for (id, outcome) in &changes.closes {
                    if execute(
                        conn,
                        "UPDATE owner_events SET closed_at = ?, outcome = ? WHERE id = ? AND closed_at IS NULL",
                        params![at, outcome, id],
                    )? > 0
                    {
                        execute(conn, BUMP_EVENT_POSTS, params![id])?;
                    }
                }
                for id in &changes.bumps {
                    execute(conn, BUMP_EVENT_POSTS, params![id])?;
                }
                for (id, thread) in &changes.threads {
                    if execute(
                        conn,
                        "UPDATE owner_events SET thread = ? WHERE id = ? AND closed_at IS NULL AND thread IS NULL",
                        params![thread, id],
                    )? > 0
                    {
                        execute(conn, BUMP_EVENT_POSTS, params![id])?;
                    }
                }
                let mut added = Vec::new();
                for event in &changes.events {
                    let id = crate::ids::ulid(parse_ms(at).unwrap_or_else(now_ms));
                    if execute(
                        conn,
                        "INSERT OR IGNORE INTO owner_events (id, kind, subject, body, thread, created_at, closed_at) SELECT ?1, ?2, ?3, ?4, ?5, ?6, CASE WHEN ?2 IN ('ended', 'approved') THEN ?6 END WHERE ?2 <> 'ended' OR EXISTS (SELECT 1 FROM owner_events WHERE subject = ?3 AND kind <> 'ended')",
                        params![
                            id,
                            event.kind,
                            event.subject,
                            json_text(&event.body)?,
                            event.thread,
                            at
                        ],
                    )? > 0
                    {
                        pr_added |= event.kind.is_pr();
                        if event.kind.is_pr() || event.kind == EventKind::Thread {
                            journal::journal_in(conn, "event", event.thread.as_deref(), &event.subject, event.kind.as_str())?;
                        }
                        added.push(id);
                    }
                }
                Ok(added)
            })
        })?;
        if pr_added {
            self.pr_events.notify_one();
        }
        Ok(added)
    }

    /// Waits until a commit stored new PR events. One stored while nobody waits ends the
    /// next wait at once; only the notification loop may wait.
    pub(crate) async fn pr_events_stored(&self) {
        self.pr_events.notified().await;
    }

    pub fn event(&self, id: &str) -> Result<Option<OwnerEvent>, StorageError> {
        self.with("read owner event", |conn| {
            query_one(
                conn,
                "SELECT * FROM owner_events WHERE id = ?",
                params![id],
                event_row,
            )
        })
    }

    /// Closed feedback still needs admission when a breaker held it before a push.
    pub fn unbridged_pr_feedback(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read unbridged PR feedback", |conn| {
            let events = query_all(conn, "SELECT e.* FROM owner_events e JOIN owner_prs p ON p.repo = json_extract(e.body, '$.repo') AND p.number = json_extract(e.body, '$.number') WHERE e.kind = 'feedback' AND e.thread IS NOT NULL AND json_array_length(e.body, '$.wakes') > 0 AND NOT EXISTS (SELECT 1 FROM json_each(p.seen) WHERE value = 'woke:' || e.id) ORDER BY e.created_at, e.rowid", [], event_row)?;
            let mut ordinary = Vec::new();
            for e in events {
                if !review_tracking::claimed(conn, &e)? {
                    ordinary.push(e);
                }
            }
            Ok(ordinary)
        })
    }

    pub fn mark_pr_feedback_bridged(&self, event: &OwnerEvent) -> Result<(), StorageError> {
        self.with("mark PR feedback bridged", |conn| {
            execute(conn, "UPDATE owner_prs SET seen = json_insert(seen, '$[#]', ?) WHERE repo = ? AND number = ? AND NOT EXISTS (SELECT 1 FROM json_each(seen) WHERE value = ?)", params![format!("woke:{}", event.id), event.text("repo"), event.body["number"].as_i64(), format!("woke:{}", event.id)])?;
            Ok(())
        })
    }

    /// Whether an event of `kind` with `subject` was ever raised, open or closed.
    pub fn has_event(&self, kind: EventKind, subject: &str) -> Result<bool, StorageError> {
        self.with("read owner event by subject", |conn| {
            Ok(conn
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM owner_events WHERE kind = ?1 AND subject = ?2)",
                )?
                .query_row(params![kind, subject], |row| row.get::<_, bool>(0))?)
        })
    }

    pub fn open_events(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read open owner events", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_events WHERE closed_at IS NULL ORDER BY created_at, rowid",
                [],
                event_row,
            )
        })
    }

    /// Open events a specialist may own that no event tick has taken yet.
    pub fn unticked_events(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read unticked owner events", |conn| {
            let events = query_all(
                conn,
                "SELECT * FROM owner_events WHERE closed_at IS NULL AND tick IS NULL AND kind IN ('feedback', 'red', 'conflict', 'thread') ORDER BY created_at, rowid",
                [],
                event_row,
            )?;
            let mut ordinary = Vec::new();
            for e in events {
                if !review_tracking::claimed(conn, &e)? {
                    ordinary.push(e);
                }
            }
            Ok(ordinary)
        })
    }

    /// Open, unescalated worker questions no event tick has taken yet.
    pub fn unticked_worker_questions(&self) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read unticked worker questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND coordinator = 1 AND escalated_at IS NULL AND tick IS NULL AND from_thread IS NOT NULL ORDER BY created_at, rowid",
                [],
                question_row,
            )
        })
    }

    /// Open, unescalated questions whose tick is no longer open: one a
    /// crash left between the tick's end and its questions' release.
    pub fn stranded_tick_questions(&self) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read stranded tick questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND escalated_at IS NULL AND tick IS NOT NULL AND tick NOT IN (SELECT id FROM ticks WHERE outcome IS NULL) ORDER BY created_at, rowid",
                [],
                question_row,
            )
        })
    }

    /// The questions an event tick took, oldest first (migration 44).
    pub fn tick_questions(&self, tick: &str) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read tick questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE tick = ? ORDER BY created_at, rowid",
                params![tick],
                question_row,
            )
        })
    }

    /// Handed tickets still starting that no event tick has taken yet.
    pub fn unticked_tickets(&self) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read unticked tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE state = 'starting' AND specialist IS NOT NULL AND tick IS NULL ORDER BY created_at, rowid",
                [],
                ticket_row,
            )
        })
    }

    /// The tickets an event tick took, oldest first (migration 45).
    pub fn tick_tickets(&self, tick: &str) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read tick tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE tick = ? ORDER BY created_at, rowid",
                params![tick],
                ticket_row,
            )
        })
    }

    /// Handed tickets still starting whose tick is no longer open.
    pub fn stranded_tickets(&self) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read stranded tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE state = 'starting' AND specialist IS NOT NULL AND tick IS NOT NULL AND tick NOT IN (SELECT id FROM ticks WHERE outcome IS NULL) ORDER BY created_at, rowid",
                [],
                ticket_row,
            )
        })
    }

    /// Admits an event tick and gives it its items: owner events
    /// (migration 43), questions (44) and handed tickets (45). True when the
    /// tick is new. An item another tick took stays with it.
    pub fn admit_event_tick(
        &self,
        tick: &NewTick,
        items: &TickItems,
    ) -> Result<bool, StorageError> {
        self.with("admit event tick", |conn| {
            transaction(conn, true, || {
                // Check all siblings before assigning this batch so matching
                // events can still be delivered together to the same new tick.
                let mut events = Vec::with_capacity(items.events.len());
                for id in &items.events {
                    if let Some(e) = query_one(conn, "SELECT * FROM owner_events WHERE id=?", [id], event_row)?
                        && review_tracking::claimed(conn, &e)?
                    {
                        continue;
                    }
                    if !specialist_pr::specialist_assignment(conn, id)?.is_some_and(|owner| owner.tick.is_some() || owner.covered_by_live_sibling()) {
                        events.push(id);
                    }
                }
                if !items.events.is_empty() && events.is_empty() && items.tickets.is_empty() && items.questions.is_empty() {
                    return Ok(false);
                }
                if execute(
                    conn,
                    "INSERT OR IGNORE INTO ticks (id, agent, trigger, slot, admitted_at) VALUES (?, ?, ?, ?, ?)",
                    params![tick.id, tick.agent, tick.trigger, tick.slot, tick.admitted_at],
                )? == 0
                {
                    return Ok(false);
                }
                journal::journal_in(
                    conn,
                    "tick",
                    None,
                    &tick.id,
                    &format!("admitted {} {}", tick.agent, tick.trigger),
                )?;
                for id in events {
                    execute(
                        conn,
                        "UPDATE owner_events SET tick = ? WHERE id = ? AND tick IS NULL",
                        params![tick.id, id],
                    )?;
                }
                for id in &items.questions {
                    execute(
                        conn,
                        "UPDATE questions SET tick = ? WHERE id = ? AND tick IS NULL",
                        params![tick.id, id],
                    )?;
                }
                for id in &items.tickets {
                    execute(
                        conn,
                        "UPDATE tickets SET tick = ? WHERE id = ? AND tick IS NULL AND state = 'starting'",
                        params![tick.id, id],
                    )?;
                }
                Ok(true)
            })
        })
    }

    /// The events an event tick took, oldest first.
    pub fn tick_events(&self, tick: &str) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read tick events", |conn| {
            let events = query_all(
                conn,
                "SELECT * FROM owner_events WHERE tick = ? ORDER BY created_at, rowid",
                params![tick],
                event_row,
            )?;
            let mut ordinary = Vec::new();
            for e in events {
                if !review_tracking::claimed(conn, &e)? {
                    ordinary.push(e)
                }
            }
            Ok(ordinary)
        })
    }

    /// Detaches the open, unclaimed events a tick took so the next event
    /// tick of their specialist can admit them again.
    pub fn release_tick_events(&self, tick: &str) -> Result<usize, StorageError> {
        self.with("release tick events", |conn| {
            execute(
                conn,
                "UPDATE owner_events SET tick = NULL WHERE tick = ? AND closed_at IS NULL AND acted_at IS NULL AND thread IS NULL",
                params![tick],
            )
        })
    }

    pub fn events_to_show(&self, since: &str) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read owner events to show", |conn| {
            query_all(
                conn,
                "SELECT * FROM owner_events WHERE closed_at IS NULL OR (kind IN ('ended', 'report', 'approved') AND created_at >= ?) ORDER BY created_at, rowid",
                params![since],
                event_row,
            )
        })
    }

    pub fn record_report(
        &self,
        id: &str,
        subject: &str,
        body: &Value,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record report event", |conn| {
            Ok(execute(
                conn,
                "INSERT INTO owner_events (id, kind, subject, body, thread, created_at, closed_at) SELECT ?1, 'report', ?2, ?3, NULL, ?4, ?4 WHERE NOT EXISTS (SELECT 1 FROM owner_events WHERE kind = 'report' AND subject = ?2)",
                params![id, subject, json_text(body)?, at],
            )? == 1)
        })
    }

    /// The routine's last recorded report by insertion order (`rowid`), never by date, so a
    /// clock set back cannot bring an older one forward. The subject prefix is compared as an
    /// exact string, not as a `LIKE` pattern where `_` matches any character.
    pub fn latest_routine_report(
        &self,
        name: &str,
        label: &str,
    ) -> Result<Option<OwnerEvent>, StorageError> {
        self.with("read latest routine report", |conn| {
            let prefix = format!("{ROUTINE_SUBJECT}{name}:{label}:");
            query_one(
                conn,
                "SELECT * FROM owner_events WHERE kind = 'report' AND substr(subject,1,8)='routine:' AND substr(subject, 1, length(?1)) = ?1 AND json_extract(body, '$.label') = ?2 ORDER BY rowid DESC LIMIT 1",
                params![prefix, label],
                event_row,
            )
        })
    }

    /// The routine reports Slack has not taken, whatever their age: for each routine name and
    /// label only the one recorded first (lowest `rowid`), the next waits until it has its post
    /// or is pruned. Insertion order between routines, not `created_at`.
    pub fn routine_reports_to_post(&self) -> Result<Vec<OwnerEvent>, StorageError> {
        self.with("read routine reports to post", |conn| {
            query_all(
                conn,
                "SELECT e.* FROM owner_events e WHERE e.kind = 'report' AND substr(e.subject,1,8)='routine:' AND NOT EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'event' AND p.item = e.id) AND NOT EXISTS (SELECT 1 FROM owner_events o WHERE o.kind = 'report' AND substr(o.subject,1,8)='routine:' AND o.rowid < e.rowid AND json_extract(o.body, '$.routine') IS json_extract(e.body, '$.routine') AND json_extract(o.body, '$.label') IS json_extract(e.body, '$.label') AND NOT EXISTS (SELECT 1 FROM slack_posts q WHERE q.kind = 'event' AND q.item = o.id)) ORDER BY e.rowid",
                [],
                event_row,
            )
        })
    }

    /// Whether a report whose subject starts with `prefix` has been posted to Slack, or is
    /// being sent with its `expires` (ms) still ahead of `now`. A send mark on an expired
    /// report does not count.
    pub fn report_delivered(&self, prefix: &str, now: i64) -> Result<bool, StorageError> {
        self.with("read report delivery", |conn| {
            Ok(conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM owner_events e WHERE e.kind = 'report' AND substr(e.subject, 1, length(?1)) = ?1 AND (EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'event' AND p.item = e.id) OR EXISTS (SELECT 1 FROM slack_sending s WHERE s.kind = 'event' AND s.item = e.id AND COALESCE(json_extract(e.body, '$.expires'), ?2 + 1) > ?2)))")?.query_row(
                params![prefix, now],
                |row| row.get::<_, bool>(0),
            )?)
        })
    }

    pub fn claim_event(&self, id: &str, at: &str, stale: &str) -> Result<bool, StorageError> {
        self.with("claim owner event", |conn| {
            transaction(conn, true, || claim_owner_event(conn, id, at, stale))
        })
    }

    pub fn release_claimed_event(&self, id: &str, claim: &str) -> Result<(), StorageError> {
        self.with("release clicked event", |conn| transaction(conn,true,|| {
            if execute(conn,"UPDATE owner_events SET acted_at=NULL WHERE id=? AND acted_at=? AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))", params![id,claim])?==1 {
                execute(conn,BUMP_EVENT_POSTS,[id])?;
            }
            Ok(())
        }))
    }

    pub fn release_event(&self, id: &str) -> Result<(), StorageError> {
        self.with("release owner event", |conn| {
            execute(
                conn,
                "UPDATE owner_events SET acted_at = NULL WHERE id = ? AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))",
                params![id],
            )?;
            execute(conn, BUMP_EVENT_POSTS, params![id])?;
            Ok(())
        })
    }

    pub fn release_claims(&self) -> Result<(), StorageError> {
        self.with("release owner event claims", |conn| {
            execute(
                conn,
                "UPDATE slack_posts SET rev = rev + 1 WHERE kind = 'event' AND closed_at IS NULL AND item IN (SELECT id FROM owner_events WHERE acted_at IS NOT NULL AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed')))",
                [],
            )?;
            execute(
                conn,
                "UPDATE owner_events SET acted_at = NULL WHERE acted_at IS NOT NULL AND closed_at IS NULL AND id NOT IN (SELECT event FROM automation_runs WHERE outcome IN ('reserved','verify-needed'))",
                [],
            )?;
            Ok(())
        })
    }

    pub fn close_event(&self, id: &str, outcome: &str, at: &str) -> Result<(), StorageError> {
        let changes = EventChanges {
            closes: vec![(id.to_string(), outcome.to_string())],
            ..EventChanges::default()
        };
        self.apply_events(&changes, at).map(|_| ())
    }

    pub fn set_owner_pr_draft(
        &self,
        repo: &str,
        number: i64,
        draft: bool,
    ) -> Result<(), StorageError> {
        self.with("set owner pr draft", |conn| {
            execute(
                conn,
                "UPDATE owner_prs SET draft = ? WHERE repo = ? AND number = ?",
                params![draft, repo, number],
            )?;
            Ok(())
        })
    }

    pub fn threads_on_branch(&self, branch: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read threads on branch", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE branch = ? AND repo IS NOT NULL ORDER BY created_at DESC, rowid DESC",
                params![branch],
                thread_row,
            )
        })
    }

    /// A failed review is left out while its request is pending: Slack tells its outcome.
    pub fn failed_threads(&self, since: &str) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read failed threads", |conn| {
            query_all(
                conn,
                &format!("SELECT * FROM threads t WHERE updated_at >= ? AND state = 'failed' AND {NOT_A_PENDING_REVIEW} ORDER BY updated_at, rowid"),
                params![since],
                thread_row,
            )
        })
    }

    pub fn threads_over_budget(
        &self,
        now: &str,
        budget_ms: i64,
    ) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read threads over budget", |conn| {
            query_all(
                conn,
                THREADS_OVER_BUDGET,
                params![now, budget_ms],
                thread_row,
            )
        })
    }

    pub fn stuck_tickets(
        &self,
        failed_since: &str,
        starting_before: &str,
    ) -> Result<Vec<TicketRecord>, StorageError> {
        self.with("read stuck tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM tickets WHERE state = 'failed' AND updated_at >= ? OR state = 'starting' AND starting_at <= ? ORDER BY created_at, rowid",
                params![failed_since, starting_before],
                ticket_row,
            )
        })
    }
}
