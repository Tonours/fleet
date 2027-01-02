//! Wakes, their deliveries and the sessions around them.
use super::*;

fn argv_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionArgv> {
    let args: Option<String> = row.get(1)?;
    let args = args.and_then(|text| serde_json::from_str(&text).ok());
    Ok((row.get(0)?, args))
}

impl Storage {
    /// `recordWakes`: the wakes that were new, in input order.
    pub fn record_wakes(
        &self,
        thread: &str,
        wakes: &[NewWake],
    ) -> Result<Vec<WakeRecord>, StorageError> {
        self.with("record wakes", |conn| {
            batchable(conn, false, || {
                let at = now();
                let mut recorded = Vec::new();
                for wake in wakes {
                    let row = query_one(
                        conn,
                        "INSERT INTO wakes (key, thread, rule, event, cause, question_id, created_at, session_id, head) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT (key) DO NOTHING RETURNING *",
                        params![
                            wake.key,
                            thread,
                            wake.rule,
                            wake.event,
                            wake.cause,
                            wake.question_id,
                            at,
                            wake.session_id,
                            wake.head,
                        ],
                        wake_row,
                    )?;
                    if let Some(row) = &row && wake.rule == WakeRuleName::ChecksFailed {
                        execute(conn, "UPDATE ci_incidents SET wake=?1 WHERE wake IS NULL
                            AND id=(SELECT incident FROM ci_reads WHERE thread=?2 AND checks='failed' AND unobserved=0 AND ?3=thread || ':checks-failed:' || head)
                            AND ?3=thread || ':checks-failed:' || failed_head",params![row.id,thread,wake.key])?;
                    }
                    if let Some(row) = &row {
                        journal::journal_wake(conn, thread, &row.key, row.rule, row.cause.as_deref())?;
                    }
                    recorded.extend(row);
                }
                Ok(recorded)
            })
        })
    }

    /// Records the PR head a wake was raised at; a wake without one stays unknown.
    pub fn stamp_wake_head(&self, key: &str, head: &str) -> Result<(), StorageError> {
        self.with("stamp wake head", |conn| {
            execute(
                conn,
                "UPDATE wakes SET head = ?1 WHERE key = ?2 AND head IS NULL",
                params![head, key],
            )?;
            Ok(())
        })
    }

    pub fn pending_wakes(&self, thread: &str) -> Result<Vec<WakeRecord>, StorageError> {
        self.with("read pending wakes", |conn| {
            query_all(
                conn,
                "SELECT * FROM wakes WHERE thread = ? AND started_at IS NULL ORDER BY id",
                params![thread],
                wake_row,
            )
        })
    }

    pub fn wake(&self, key: &str) -> Result<Option<WakeRecord>, StorageError> {
        self.with("read wake", |conn| {
            query_one(
                conn,
                "SELECT * FROM wakes WHERE key = ?",
                params![key],
                wake_row,
            )
        })
    }

    /// Whether the agent of an order got this wake, whose row was pruned since.
    pub fn pruned_order_wake(&self, key: &str) -> Result<bool, StorageError> {
        self.with("read pruned order wake", |conn| {
            Ok(conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM order_wakes WHERE key = ?)",
                params![key],
                |row| row.get(0),
            )?)
        })
    }

    pub fn cause_wakes(
        &self,
        thread: &str,
        rule: WakeRuleName,
        since: Option<&str>,
        limit: i64,
    ) -> Result<Vec<WakeRecord>, StorageError> {
        self.with("read cause wakes", |conn| {
            query_all(
                conn,
                "SELECT * FROM wakes WHERE thread = ? AND rule = ? AND created_at > ? ORDER BY id DESC LIMIT ?",
                params![thread, rule, since.unwrap_or(""), limit],
                wake_row,
            )
        })
    }

    /// The rule's wakes since `since`, one entry per handoff, newest first.
    /// Wakes typed together share their `started_at`; pending ones form one
    /// group. `cause` is the group's cause when all its wakes share it.
    pub fn cause_deliveries(
        &self,
        thread: &str,
        rule: WakeRuleName,
        since: Option<&str>,
        limit: i64,
    ) -> Result<Vec<WakeDelivery>, StorageError> {
        self.with("read cause deliveries", |conn| {
            query_all(
                conn,
                // A handoff's cause reads all its wakes; the cutoff applies to the handoff.
                "WITH d AS (SELECT MAX(id) AS newest, MAX(started_at) AS started_at, \
                 CASE WHEN COUNT(DISTINCT IFNULL(cause, '')) = 1 THEN MAX(cause) END AS cause \
                 FROM wakes WHERE thread = ?1 AND rule = ?2 GROUP BY started_at \
                 HAVING MAX(created_at) > ?3) \
                 SELECT w.key, d.cause, d.started_at, w.head FROM d JOIN wakes w ON w.id = d.newest \
                 ORDER BY d.newest DESC LIMIT ?4",
                params![thread, rule, since.unwrap_or(""), limit],
                |row| {
                    Ok(WakeDelivery {
                        key: row.get(0)?,
                        cause: row.get(1)?,
                        started_at: row.get(2)?,
                        head: row.get(3)?,
                    })
                },
            )
        })
    }

    pub fn waking_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read waking threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state IN ('working', 'blocked', 'sleeping') AND id IN (SELECT thread FROM wakes WHERE started_at IS NULL) ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn sleeping_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read sleeping threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'sleeping' AND session_id IS NOT NULL ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn working_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read working threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'working' ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Live threads stopped on a usage limit or running on a fallback.
    pub fn limited_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read limited threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state <> 'resolved' AND (limited_until IS NOT NULL OR primary_profile IS NOT NULL) ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Ends a thread's fallback with no handover: `back` names the
    /// primary's kind and profile, which its next wake runs; none keeps the
    /// profile it runs.
    pub fn end_fallback(
        &self,
        id: &str,
        back: Option<(HarnessKind, &str)>,
    ) -> Result<(), StorageError> {
        self.with("end fallback", |conn| {
            match back {
                Some((harness, profile)) => execute(
                    conn,
                    "UPDATE threads SET harness = ?, profile = ?, model = NULL, effort = NULL, primary_profile = NULL, primary_until = NULL WHERE id = ?",
                    params![harness.as_str(), profile, id],
                )?,
                None => execute(
                    conn,
                    "UPDATE threads SET primary_profile = NULL, primary_until = NULL WHERE id = ?",
                    params![id],
                )?,
            };
            Ok(())
        })
    }

    /// The harness and argv of every session of the thread's siblings: the
    /// other threads of its parent. None for a thread with no parent.
    pub fn sibling_sessions(&self, id: &str) -> Result<Vec<SessionArgv>, StorageError> {
        self.with("read sibling sessions", |conn| {
            query_all(
                conn,
                "SELECT s.harness, s.args FROM sessions s JOIN threads t ON s.thread = t.id WHERE t.parent = (SELECT parent FROM threads WHERE id = ?1) AND t.id <> ?1 ORDER BY s.started_at, s.rowid",
                params![id],
                argv_row,
            )
        })
    }

    /// The harness and argv of every session of a thread.
    /// What each session of a thread ran, without those that never started.
    pub fn thread_argv(&self, id: &str) -> Result<Vec<SessionArgv>, StorageError> {
        self.with("read thread argv", |conn| {
            query_all(
                conn,
                "SELECT harness, args FROM sessions WHERE thread = ? AND outcome IS NOT 'spawn-failed' ORDER BY started_at, rowid",
                params![id],
                argv_row,
            )
        })
    }

    /// Sleeping threads whose last turn stopped on a usage limit.
    pub fn limited_sleepers(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read limited sleepers", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'sleeping' AND limited_until IS NOT NULL ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    pub fn rotating_threads(&self) -> Result<Vec<ThreadRecord>, StorageError> {
        self.with("read rotating threads", |conn| {
            query_all(
                conn,
                "SELECT * FROM threads WHERE state IN ('working', 'blocked') ORDER BY created_at, rowid",
                [],
                thread_row,
            )
        })
    }

    /// Dates a pending wake now: a relaunch counts from when its pane starts.
    pub fn touch_wake(&self, key: &str) -> Result<(), StorageError> {
        self.with("touch wake", |conn| {
            execute(
                conn,
                "UPDATE wakes SET created_at = ? WHERE key = ? AND started_at IS NULL",
                params![now(), key],
            )?;
            Ok(())
        })
    }

    pub fn drop_wake(&self, key: &str) -> Result<(), StorageError> {
        self.with("drop wake", |conn| {
            batchable(conn, true, || {
                let wake: Option<(String, String)> = conn
                    .query_row(
                        "SELECT thread, rule FROM wakes WHERE key = ? AND started_at IS NULL",
                        params![key],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                let dropped = execute(
                    conn,
                    "DELETE FROM wakes WHERE key = ? AND started_at IS NULL",
                    params![key],
                )? == 1;
                if let (true, Some((thread, rule))) = (dropped, wake) {
                    journal::journal_in(
                        conn,
                        "wake",
                        Some(&thread),
                        key,
                        &format!("dropped {rule}"),
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn rotated_at(
        &self,
        thread: &str,
        session_id: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read rotation time", |conn| {
            let at: Option<Option<String>> = query_value(
                conn,
                "SELECT max(created_at) AS at FROM wakes WHERE thread = ? AND session_id = ? AND rule = 'rotated'",
                params![thread, session_id],
            )?;
            Ok(at.flatten())
        })
    }

    pub fn wake_session(&self, thread: &str, session_id: &str) -> Result<(), StorageError> {
        self.with("stamp wake session", |conn| {
            transaction(conn, false, || {
                execute(
                    conn,
                    "UPDATE wakes SET session_id = ? WHERE thread = ? AND started_at IS NULL",
                    params![session_id, thread],
                )?;
                execute(
                    conn,
                    // A new session drops the last one's note.
                    "UPDATE threads SET session_id = ?1, note = CASE WHEN session_id IS ?1 THEN note END, note_at = CASE WHEN session_id IS ?1 THEN note_at END, updated_at = ?2 WHERE id = ?3",
                    params![session_id, now(), thread],
                )?;
                Ok(())
            })
        })
    }

    /// `sleepInterrupted`: false when the thread is not working or blocked.
    pub fn sleep_interrupted(&self, thread: &str, wake: &NewWake) -> Result<bool, StorageError> {
        self.with("sleep interrupted thread", |conn| {
            transaction(conn, false, || {
                let at = now();
                let slept = execute(
                    conn,
                    "UPDATE threads SET state = 'sleeping', updated_at = ?, slept_at = ? WHERE id = ? AND state IN ('working', 'blocked')",
                    params![at, at, thread],
                )?;
                if slept == 0 {
                    return Ok(false);
                }
                let inserted = execute(
                    conn,
                    "INSERT INTO wakes (key, thread, rule, event, question_id, created_at) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (key) DO NOTHING",
                    params![wake.key, thread, wake.rule, wake.event, wake.question_id, at],
                )? == 1;
                if inserted {
                    journal::journal_wake(conn, thread, &wake.key, wake.rule, None)?;
                }
                Ok(true)
            })
        })
    }

    /// `finishWake`: `state` is `Working` or `Blocked`.
    pub fn finish_wake(
        &self,
        thread: &str,
        ids: &[i64],
        shown: &[i64],
        session_id: &str,
        state: ThreadState,
    ) -> Result<ThreadRecord, StorageError> {
        self.with("finish wake", |conn| {
            transaction(conn, false, || {
                let at = now();
                for id in shown {
                    let delivered = execute(conn, "INSERT INTO ci_steps(incident,kind,head,at) SELECT id,'delivered',failed_head,?1 FROM ci_incidents WHERE thread=?2 AND wake=?3 ON CONFLICT(incident) WHERE kind='delivered' DO NOTHING",params![at,thread,id])? == 1;
                    if delivered {
                        let (incident, head): (i64, String) = conn.query_row(
                            "SELECT id, failed_head FROM ci_incidents WHERE thread = ? AND wake = ?",
                            params![thread, id],
                            |row| Ok((row.get(0)?, row.get(1)?)),
                        )?;
                        journal::journal_ci(conn, incident, "delivered", &head)?;
                    }
                    execute(
                        conn,
                        "UPDATE questions SET delivered_at = ? WHERE delivered_at IS NULL AND id = (SELECT question_id FROM wakes WHERE thread = ? AND id = ?)",
                        params![at, thread, id],
                    )?;
                }
                for id in ids {
                    execute(
                        conn,
                        "UPDATE wakes SET session_id = ?, started_at = ? WHERE thread = ? AND id = ? AND started_at IS NULL",
                        params![session_id, at, thread, id],
                    )?;
                }
                execute(
                    conn,
                    // A new session drops the last one's note: it described that session's phase.
                    "UPDATE threads SET state = ?1, session_id = ?2, error = NULL, note = CASE WHEN session_id IS ?2 THEN note END, note_at = CASE WHEN session_id IS ?2 THEN note_at END, updated_at = ?3 WHERE id = ?4",
                    params![state, session_id, at, thread],
                )?;
                thread_by_id(conn, thread)
            })
        })
    }

    /// For each competing directory, does any session overlap before `to`?
    /// A handover at `to` alone yields false. Any overlap takes precedence.
    /// A session that starts within the window may overlap even if the clock
    /// moved back before its end was recorded.
    /// Resolve aliases after releasing the database connection.
    pub fn concurrent_session_dirs(
        &self,
        session: &SessionRecord,
        to: &str,
    ) -> Result<Vec<(String, bool)>, StorageError> {
        self.with("check concurrent sessions", |conn| {
            query_all(
                conn,
                "SELECT cwd, MAX(started_at < ?3) FROM sessions WHERE id<>?1 AND harness=?2
                 AND cwd IS NOT NULL AND started_at<=?3
                 AND (started_at>=?4 OR ended_at IS NULL OR ended_at>?4)
                 AND outcome IS NOT 'spawn-failed' GROUP BY cwd",
                params![session.id, session.harness, to, session.started_at],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    pub fn thread_sessions(&self, id: &str) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read thread sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE thread = ? ORDER BY started_at, rowid",
                params![id],
                session_row,
            )
        })
    }

    /// The pane sessions that ran at or after `since`, oldest first.
    pub fn pane_sessions_since(&self, since: &str) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read pane sessions since", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE kind = 'pane' AND (ended_at IS NULL OR ended_at >= ?) ORDER BY started_at, rowid",
                params![since],
                session_row,
            )
        })
    }

    /// The plan adversary one-shots run for thread `id`, oldest first.
    pub fn adversary_sessions(&self, id: &str) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read adversary sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE chain = ? ORDER BY started_at, rowid",
                params![format!("{ADVERSARY_CHAIN}{id}")],
                session_row,
            )
        })
    }
}
