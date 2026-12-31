//! The schedule cursor, ticks, one-shots, briefs and the owner queue.
use super::*;

impl Storage {
    pub fn schedule_cursor(
        &self,
        agent: &str,
        trigger: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read schedule cursor", |conn| {
            query_value(
                conn,
                "SELECT checked_at FROM schedule_cursors WHERE agent = ? AND trigger = ?",
                params![agent, trigger],
            )
        })
    }

    /// `advanceSchedule`: true when `tick` was admitted (first time).
    pub fn advance_schedule(
        &self,
        agent: &str,
        trigger: &str,
        at: &str,
        tick: Option<&NewTick>,
    ) -> Result<bool, StorageError> {
        self.with("admit tick", |conn| {
            batchable(conn, true, || {
                let created = match tick {
                    Some(tick) => {
                        let created = execute(
                            conn,
                            "INSERT OR IGNORE INTO ticks (id, agent, trigger, slot, admitted_at) VALUES (?, ?, ?, ?, ?)",
                            params![tick.id, tick.agent, tick.trigger, tick.slot, tick.admitted_at],
                        )? == 1;
                        if created {
                            journal::journal_in(
                                conn,
                                "tick",
                                None,
                                &tick.id,
                                &format!("admitted {} {}", tick.agent, tick.trigger),
                            )?;
                        }
                        created
                    }
                    None => false,
                };
                execute(
                    conn,
                    "INSERT INTO schedule_cursors (agent, trigger, checked_at) VALUES (?, ?, ?) ON CONFLICT (agent, trigger) DO UPDATE SET checked_at = excluded.checked_at",
                    params![agent, trigger, at],
                )?;
                Ok(created)
            })
        })
    }

    pub fn open_ticks(&self) -> Result<Vec<TickRecord>, StorageError> {
        self.with("read open ticks", |conn| {
            query_all(
                conn,
                "SELECT * FROM ticks WHERE outcome IS NULL ORDER BY admitted_at, rowid",
                [],
                tick_row,
            )
        })
    }

    pub fn end_tick(
        &self,
        id: &str,
        outcome: TickOutcome,
        session_id: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record tick outcome", |conn| {
            transaction(conn, false, || {
                let ended = execute(
                    conn,
                    "UPDATE ticks SET outcome = ?, session_id = ?, ended_at = ? WHERE id = ? AND outcome IS NULL",
                    params![outcome, session_id, at, id],
                )? == 1;
                if ended {
                    let (agent, trigger): (String, String) = conn.query_row(
                        "SELECT agent, trigger FROM ticks WHERE id = ?",
                        params![id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )?;
                    journal::journal_in(
                        conn,
                        "tick",
                        None,
                        id,
                        &format!("{} {agent} {trigger}", outcome.as_str()),
                    )?;
                }
                Ok(ended)
            })
        })
    }

    pub fn last_tick(&self, agent: &str) -> Result<Option<TickRecord>, StorageError> {
        self.with("read last tick", |conn| {
            query_one(
                conn,
                "SELECT * FROM ticks WHERE agent = ? ORDER BY admitted_at DESC, rowid DESC LIMIT 1",
                params![agent],
                tick_row,
            )
        })
    }

    /// The newest `limit` ticks of `agent` admitted after `since`, oldest first.
    pub fn ticks_since(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<TickRecord>, StorageError> {
        self.with("read ticks since", |conn| {
            let mut ticks = query_all(
                conn,
                "SELECT * FROM ticks WHERE agent = ? AND admitted_at > ? ORDER BY admitted_at DESC, rowid DESC LIMIT ?",
                params![agent, since, limit],
                tick_row,
            )?;
            ticks.reverse();
            Ok(ticks)
        })
    }

    pub fn last_failed_tick(&self, agent: &str) -> Result<Option<FailedTick>, StorageError> {
        self.with("read last failed tick", |conn| {
            query_one(
                conn,
                "SELECT t.*, s.exit_code AS exit_code FROM ticks t LEFT JOIN sessions s ON s.id = t.session_id WHERE t.agent = ? AND t.outcome IS NOT NULL AND t.outcome != 'ok' ORDER BY t.admitted_at DESC, t.rowid DESC LIMIT 1",
                params![agent],
                |row| {
                    Ok(FailedTick {
                        tick: tick_row(row)?,
                        exit_code: row.get("exit_code")?,
                    })
                },
            )
        })
    }

    /// The newest one-shot session of `agent` whose chain is not a tick's id:
    /// an ask, a triage, a decider run. Panes and tick sessions are left out.
    pub fn last_one_shot(&self, agent: &str) -> Result<Option<LastOneShot>, StorageError> {
        self.with("read last one-shot", |conn| {
            query_one(
                conn,
                "SELECT id, started_at, outcome FROM sessions s WHERE s.agent = ? AND s.kind = 'one-shot' AND NOT EXISTS (SELECT 1 FROM ticks t WHERE t.id = s.chain) ORDER BY s.started_at DESC, s.rowid DESC LIMIT 1",
                params![agent],
                |row| {
                    Ok(LastOneShot {
                        id: row.get("id")?,
                        started_at: row.get("started_at")?,
                        outcome: row.get("outcome")?,
                    })
                },
            )
        })
    }

    /// The one-shot sessions running or ended after `since`, newest first: its
    /// kind (the ask it answers, else from the chain: a tick's id, `decider`, a
    /// Slack thread, a ticket) and, for an ask, its request. The limit applies before
    /// the lookups, so a refresh reads a bounded number of rows.
    pub fn recent_one_shots(
        &self,
        since: &str,
        limit: i64,
    ) -> Result<Page<OneShotRow>, StorageError> {
        self.with("read recent one-shots", |conn| {
            let rows = query_all(
                conn,
                "SELECT x.id, x.agent, x.started_at, x.ended_at, x.outcome, x.total, substr(a.request, 1, 400) AS request, \
                 CASE WHEN a.id IS NOT NULL THEN 'ask' \
                      WHEN EXISTS (SELECT 1 FROM ticks t WHERE t.id = x.chain) THEN 'tick' \
                      WHEN x.chain = 'decider' THEN 'decider' \
                      WHEN x.chain LIKE 'slack:%' THEN 'slack' \
                      WHEN x.chain LIKE 'ticket:%' THEN 'triage' \
                      ELSE 'run' END AS kind \
                 FROM (SELECT *, count(*) OVER () AS total FROM ( \
                         SELECT rowid AS rid, id, agent, chain, ask_id, started_at, ended_at, outcome FROM sessions \
                         WHERE kind = 'one-shot' AND ended_at IS NULL \
                         UNION ALL \
                         SELECT rowid AS rid, id, agent, chain, ask_id, started_at, ended_at, outcome FROM sessions \
                         WHERE kind = 'one-shot' AND ended_at > ?) \
                       ORDER BY started_at DESC, rid DESC LIMIT ?) x \
                 LEFT JOIN asks a ON a.id = x.ask_id \
                 ORDER BY x.started_at DESC",
                params![since, limit],
                |row| {
                    Ok((
                        OneShotRow {
                            id: row.get("id")?,
                            agent: row.get("agent")?,
                            kind: row.get("kind")?,
                            request: row.get("request")?,
                            started_at: row.get("started_at")?,
                            ended_at: row.get("ended_at")?,
                            outcome: row.get("outcome")?,
                        },
                        row.get::<_, i64>("total")?,
                    ))
                },
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(row, _)| row).collect(),
                total,
            })
        })
    }

    /// `openAskCounts`: open asks per callee, thread asks excluded.
    pub fn open_ask_counts(&self) -> Result<BTreeMap<String, i64>, StorageError> {
        self.with("count open asks", |conn| {
            let rows = query_all(
                conn,
                "SELECT to_agent, count(*) AS n FROM asks WHERE status = 'open' AND to_agent NOT LIKE 'thread:%' GROUP BY to_agent",
                [],
                |row| Ok((row.get::<_, String>("to_agent")?, row.get::<_, i64>("n")?)),
            )?;
            Ok(rows.into_iter().collect())
        })
    }

    pub fn owner_queue(
        &self,
        status: ProposalStatus,
        limit: i64,
    ) -> Result<Page<ProposalRecord>, StorageError> {
        self.with("read the owner queue", |conn| {
            // Fetch the count in the same SQLite snapshot as the page. A
            // count-only caller still needs one row to carry the window total.
            let fetch_limit = if limit == 0 { 1 } else { limit };
            let rows = query_all(
                conn,
                "WITH page AS (
                     SELECT rowid AS position, count(*) OVER () AS total FROM proposals
                     WHERE status=?1 AND decider_at IS NOT NULL
                     ORDER BY expires_at,created_at,rowid LIMIT ?2
                 )
                 SELECT p.*,page.total FROM page JOIN proposals p ON p.rowid=page.position
                 ORDER BY p.expires_at,p.created_at,p.rowid",
                params![status, fetch_limit],
                |row| Ok((proposal_row(row)?, row.get("total")?)),
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            let items = if limit == 0 {
                Vec::new()
            } else {
                rows.into_iter().map(|(row, _)| row).collect()
            };
            Ok(Page { items, total })
        })
    }

    pub fn oldest_open_questions(&self, limit: i64) -> Result<Page<QuestionRecord>, StorageError> {
        self.with("read the oldest open questions", |conn| {
            let items = query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' ORDER BY created_at, rowid LIMIT ?",
                params![limit],
                question_row,
            )?;
            let total: Option<i64> = query_value(
                conn,
                "SELECT count(*) AS n FROM questions WHERE status = 'open'",
                [],
            )?;
            Ok(Page {
                items,
                total: total.unwrap_or(0),
            })
        })
    }

    pub fn ended_ticks(
        &self,
        agent: &str,
        trigger: &str,
        since: Option<&str>,
        limit: i64,
    ) -> Result<Vec<EndedTick>, StorageError> {
        self.with("read ended ticks", |conn| {
            query_all(
                conn,
                "SELECT t.id AS id, t.outcome AS outcome, s.exit_code AS exitCode FROM ticks t LEFT JOIN sessions s ON s.id = t.session_id WHERE t.agent = ? AND t.trigger = ? AND t.outcome IS NOT NULL AND (? IS NULL OR t.admitted_at > ?) ORDER BY t.admitted_at DESC, t.rowid DESC LIMIT ?",
                params![agent, trigger, since, since, limit],
                |row| {
                    Ok(EndedTick {
                        id: row.get("id")?,
                        outcome: row.get("outcome")?,
                        exit_code: row.get("exitCode")?,
                    })
                },
            )
        })
    }

    pub fn previous_tick_at(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("read previous tick", |conn| {
            query_value(
                conn,
                "SELECT p.admitted_at FROM ticks p JOIN ticks t ON t.id = ? WHERE p.agent = t.agent AND (p.admitted_at < t.admitted_at OR (p.admitted_at = t.admitted_at AND p.rowid < t.rowid)) ORDER BY p.admitted_at DESC, p.rowid DESC LIMIT 1",
                params![id],
            )
        })
    }

    pub fn proposal_outcomes(
        &self,
        agent: &str,
        since: Option<&str>,
        until: &str,
        limit: i64,
    ) -> Result<Vec<ProposalOutcome>, StorageError> {
        self.with("read proposal outcomes", |conn| {
            query_all(
                conn,
                &format!("SELECT * FROM (SELECT id, tool, summary, status, reject_reason, note, failure, rowid AS position, {OUTCOME_AT} AS at FROM proposals WHERE agent = ? AND status != 'pending') WHERE at IS NOT NULL AND (? IS NULL OR at > ?) AND at <= ? ORDER BY at DESC, position DESC LIMIT ?"),
                params![agent, since, since, until, limit],
                outcome_row,
            )
        })
    }

    pub fn interrupting_proposals(
        &self,
        now: &str,
        expiring_before: &str,
    ) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read interrupting proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status = 'unknown' OR (status = 'pending' AND expires_at > ? AND expires_at <= ?) ORDER BY created_at, rowid",
                params![now, expiring_before],
                proposal_row,
            )
        })
    }

    pub fn interrupted(&self, key: &str) -> Result<bool, StorageError> {
        self.with("read interruption", |conn| {
            exists(
                conn,
                "SELECT key FROM interruptions WHERE key = ?",
                params![key],
            )
        })
    }

    pub fn record_interruption(&self, key: &str, at: &str) -> Result<(), StorageError> {
        self.record_interruptions(&[key], at)
    }

    pub fn record_interruptions(&self, keys: &[&str], at: &str) -> Result<(), StorageError> {
        self.with("record interruption", |conn| {
            transaction(conn, true, || {
                for key in keys {
                    execute(
                        conn,
                        "INSERT OR IGNORE INTO interruptions (key, at) VALUES (?, ?)",
                        params![key, at],
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn owner_seen_at(&self) -> Result<Option<String>, StorageError> {
        self.with("read the owner's last input", |conn| {
            let seen: Option<Option<String>> =
                query_value(conn, "SELECT seen_at FROM fleet_state WHERE id = 1", [])?;
            Ok(seen.flatten())
        })
    }

    pub fn set_owner_seen_at(&self, at: &str) -> Result<(), StorageError> {
        self.with_unsynced("set the owner's last input", |conn| {
            execute(
                conn,
                "UPDATE fleet_state SET seen_at = ? WHERE id = 1",
                params![at],
            )?;
            Ok(())
        })
    }

    pub fn proposal_changes(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<ProposalChange>, StorageError> {
        self.with("read proposal changes", |conn| {
            let rows = query_all(
                conn,
                &format!("SELECT *, count(*) OVER () AS total FROM (SELECT id, agent, tool, summary, status, reject_reason, note, failure, rowid AS position, {OUTCOME_AT} AS at FROM proposals WHERE status != 'pending') WHERE at > ? AND at <= ? ORDER BY at, position LIMIT ?"),
                params![since, until, limit],
                |row| {
                    Ok((
                        ProposalChange {
                            outcome: outcome_row(row)?,
                            agent: row.get("agent")?,
                        },
                        row.get::<_, i64>("total")?,
                    ))
                },
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(change, _)| change).collect(),
                total,
            })
        })
    }

    pub fn answered_questions(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<QuestionRecord>, StorageError> {
        self.with("read answered questions", |conn| {
            let rows = query_all(
                conn,
                "SELECT *, count(*) OVER () AS total FROM questions WHERE status = 'answered' AND answered_at > ? AND answered_at <= ? AND chain NOT LIKE 'breaker:%' ORDER BY answered_at, rowid LIMIT ?",
                params![since, until, limit],
                question_row_total,
            )?;
            let total = rows.first().map_or(0, |(_, total)| *total);
            Ok(Page {
                items: rows.into_iter().map(|(question, _)| question).collect(),
                total,
            })
        })
    }

    pub fn tick_counts(&self, since: &str, until: &str) -> Result<Vec<TickCount>, StorageError> {
        self.with("count ended ticks", |conn| {
            query_all(
                conn,
                "SELECT agent, outcome, count(*) AS count FROM ticks WHERE outcome IS NOT NULL AND ended_at > ? AND ended_at <= ? GROUP BY agent, outcome ORDER BY min(min(ended_at)) OVER (PARTITION BY agent), agent, outcome",
                params![since, until],
                |row| {
                    Ok(TickCount {
                        agent: row.get("agent")?,
                        outcome: row.get("outcome")?,
                        count: row.get("count")?,
                    })
                },
            )
        })
    }

    /// `recordBrief`: inserts the brief and moves the owner's last input, in
    /// one transaction.
    pub fn record_brief(&self, brief: &NewBrief) -> Result<(), StorageError> {
        self.with("record brief", |conn| {
            transaction(conn, false, || {
                execute(
                    conn,
                    "INSERT INTO briefs (id, since, until, created_at, changes, synthesis_status, note) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    params![
                        brief.id,
                        brief.since,
                        brief.until,
                        brief.created_at,
                        json_text(&brief.changes)?,
                        brief.status,
                        brief.note,
                    ],
                )?;
                execute(
                    conn,
                    "UPDATE fleet_state SET seen_at = ? WHERE id = 1",
                    params![brief.seen_at],
                )?;
                Ok(())
            })
        })
    }

    pub fn set_brief_synthesis(
        &self,
        id: &str,
        update: &BriefSynthesis,
    ) -> Result<bool, StorageError> {
        self.with("set brief synthesis", |conn| {
            let synthesis = match &update.synthesis {
                None => None,
                Some(lines) => Some(json_text(lines)?),
            };
            Ok(execute(
                conn,
                "UPDATE briefs SET synthesis = ?, synthesis_status = ?, note = ? WHERE id = ? AND synthesis_status IN ('pending', 'retry')",
                params![synthesis, update.status, update.note, id],
            )? == 1)
        })
    }

    pub fn latest_brief(&self) -> Result<Option<BriefRecord>, StorageError> {
        self.with("read the latest brief", |conn| {
            query_one(
                conn,
                "SELECT * FROM briefs ORDER BY created_at DESC, rowid DESC LIMIT 1",
                [],
                brief_row,
            )
        })
    }
}

#[test]
fn schedule_batch_rolls_back_cursors_together_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::database::open_storage(dir.path().join("fleet.sqlite")).unwrap();
    let result = db.snapshot(true, || -> Result<(), StorageError> {
        db.advance_schedule("a", "first", "time", None)?;
        db.advance_schedule("a", "second", "time", None)?;
        Err(StorageError::new("cancel batch"))
    });
    assert_eq!(result.unwrap_err().to_string(), "cancel batch");
    for key in ["first", "second"] {
        assert_eq!(db.schedule_cursor("a", key).unwrap(), None);
    }
}
