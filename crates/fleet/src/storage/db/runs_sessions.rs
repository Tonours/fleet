//! Runs, sessions and the pause flag.
use super::*;

/// A second pause keeps the date of the first.
fn set_paused(conn: &Connection, paused: bool) -> Res<()> {
    execute(
        conn,
        "UPDATE fleet_state SET paused = ?1, changed_at = ?2 WHERE id = 1 AND paused <> ?1",
        params![i64::from(paused), now()],
    )?;
    Ok(())
}

impl Storage {
    pub fn settings(&self) -> Result<StorageSettings, StorageError> {
        self.with("read settings", |conn| {
            Ok(StorageSettings {
                journal_mode: conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?,
                synchronous: conn.query_row("PRAGMA synchronous", [], |row| row.get(0))?,
                foreign_keys: conn
                    .query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))?
                    == 1,
                schema_version: conn.query_row("PRAGMA user_version", [], |row| row.get(0))?,
            })
        })
    }

    /// `beginRun`: closes every open run as crashed, starts a new one.
    pub fn begin_run(&self, pid: i64) -> Result<(RunRecord, Option<RunRecord>), StorageError> {
        self.with("begin run", |conn| {
            transaction(conn, true, || {
                // No pre-dispatch task from a prior run can still own this claim.
                conn.execute("UPDATE review_requests SET state='cancelled',reason='interrupted' WHERE state='reserved'", [])?;
                execute(
                    conn,
                    "UPDATE daemon_runs SET ended_at = ?, clean = 0, reason = 'crashed' WHERE ended_at IS NULL",
                    params![now()],
                )?;
                execute(
                    conn,
                    "INSERT INTO daemon_runs (pid, started_at) VALUES (?, ?)",
                    params![pid, now()],
                )?;
                let id = conn.last_insert_rowid();
                let run = Self::select_run(conn, id)?
                    .ok_or_else(|| Failure::Storage(StorageError::new("storage: run row vanished")))?;
                Ok((run, Self::select_previous(conn, id)?))
            })
        })
    }

    fn select_run(conn: &Connection, id: i64) -> Res<Option<RunRecord>> {
        query_one(
            conn,
            "SELECT * FROM daemon_runs WHERE id = ?",
            params![id],
            run_row,
        )
    }

    fn select_previous(conn: &Connection, id: i64) -> Res<Option<RunRecord>> {
        query_one(
            conn,
            "SELECT * FROM daemon_runs WHERE id < ? ORDER BY id DESC LIMIT 1",
            params![id],
            run_row,
        )
    }

    pub fn run(&self, id: i64) -> Result<Option<RunRecord>, StorageError> {
        self.with("read run", |conn| Self::select_run(conn, id))
    }

    pub fn previous_run(&self, id: i64) -> Result<Option<RunRecord>, StorageError> {
        self.with("read previous run", |conn| Self::select_previous(conn, id))
    }

    pub fn end_run(&self, id: i64, reason: RunEnd) -> Result<(), StorageError> {
        self.with("end run", |conn| {
            execute(
                conn,
                "UPDATE daemon_runs SET ended_at = ?, clean = ?, reason = ? WHERE id = ?",
                params![now(), i64::from(reason == RunEnd::Clean), reason, id],
            )?;
            Ok(())
        })
    }

    /// Records the ask a one-shot session answers.
    pub fn set_session_ask(&self, id: &str, ask: &str) -> Result<(), StorageError> {
        self.with("record the session ask", |conn| {
            execute(
                conn,
                "UPDATE sessions SET ask_id = ? WHERE id = ?",
                params![ask, id],
            )?;
            Ok(())
        })
    }

    /// `beginSession(id, runId, harness, pane?, agent?, chain?, stack?)`.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_session(
        &self,
        id: &str,
        run_id: i64,
        harness: &str,
        pane: Option<&PaneFields>,
        agent: Option<&str>,
        chain: Option<&str>,
        stack: Option<&[String]>,
    ) -> Result<(), StorageError> {
        self.begin_labeled_session(
            id,
            run_id,
            harness,
            pane,
            agent,
            chain,
            stack,
            &SessionLabel::default(),
        )
    }

    /// `begin_session` with the profile and stage stored on the new row.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_labeled_session(
        &self,
        id: &str,
        run_id: i64,
        harness: &str,
        pane: Option<&PaneFields>,
        agent: Option<&str>,
        chain: Option<&str>,
        stack: Option<&[String]>,
        label: &SessionLabel,
    ) -> Result<(), StorageError> {
        self.with("begin session", |conn| {
            let default_stack: Vec<String> = match agent {
                Some(name) if !name.is_empty() => vec![name.to_string()],
                _ => Vec::new(),
            };
            let stack = json_text(stack.unwrap_or(&default_stack))?;
            transaction(conn, false, || {
            execute(
                conn,
                "INSERT INTO sessions (id, run_id, kind, harness, agent, chain, stack, agent_name, cwd, thread, started_at, profile, stage, mode, follow_up, launch) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    run_id,
                    if pane.is_some() {
                        SessionKind::Pane
                    } else {
                        SessionKind::OneShot
                    },
                    harness,
                    agent,
                    chain.unwrap_or(id),
                    stack,
                    pane.map(|fields| fields.agent_name.as_str()),
                    pane.map(|fields| fields.cwd.as_str()),
                    pane.and_then(|fields| fields.thread.as_deref()),
                    now(),
                    label.profile.as_deref(),
                    label.stage,
                    self.mode.borrow().as_deref(),
                    label.follow_up,
                    label.launch.as_deref(),
                ],
            )?;
            let mut text = format!("started {harness}");
            if let Some(stage) = label.stage {
                text.push(' ');
                text.push_str(stage.as_str());
            }
            journal::journal_in(
                conn,
                "session",
                pane.and_then(|fields| fields.thread.as_deref()),
                id,
                &text,
            )
            })
        })
    }

    pub fn set_session_args(&self, id: &str, args: &[String]) -> Result<(), StorageError> {
        self.with("record session args", |conn| {
            execute(
                conn,
                "UPDATE sessions SET args = ? WHERE id = ?",
                params![json_text(args)?, id],
            )?;
            Ok(())
        })
    }

    /// Remembers that a session was asked for its handoff note.
    pub fn set_handoff_ask(
        &self,
        id: &str,
        asked_at: &str,
        tokens: u64,
    ) -> Result<(), StorageError> {
        self.with("record handoff ask", |conn| {
            execute(
                conn,
                "UPDATE sessions SET handoff_asked_at = ?, handoff_tokens = ? WHERE id = ?",
                params![asked_at, i64::try_from(tokens).unwrap_or(i64::MAX), id],
            )?;
            Ok(())
        })
    }

    pub fn clear_handoff_ask(&self, id: &str) -> Result<(), StorageError> {
        self.with("clear handoff ask", |conn| {
            execute(
                conn,
                "UPDATE sessions SET handoff_asked_at = NULL, handoff_tokens = NULL WHERE id = ? AND handoff_asked_at IS NOT NULL",
                params![id],
            )?;
            Ok(())
        })
    }

    /// The open sessions with a handoff note asked: `(thread, session, asked_at, tokens)`.
    pub fn handoff_asks(&self) -> Result<Vec<HandoffAsk>, StorageError> {
        self.with("read handoff asks", |conn| {
            query_all(
                conn,
                "SELECT thread, id, handoff_asked_at, COALESCE(handoff_tokens, 0) FROM sessions WHERE ended_at IS NULL AND thread IS NOT NULL AND handoff_asked_at IS NOT NULL ORDER BY started_at, rowid",
                [],
                |row| {
                    Ok(HandoffAsk {
                        thread: row.get(0)?,
                        session: row.get(1)?,
                        asked_at: row.get(2)?,
                        tokens: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                    })
                },
            )
        })
    }

    pub fn session_args(&self, id: &str) -> Result<Option<Vec<String>>, StorageError> {
        self.with("read session args", |conn| {
            let text: Option<Option<String>> =
                query_value(conn, "SELECT args FROM sessions WHERE id = ?", params![id])?;
            Ok(text
                .flatten()
                .and_then(|text| serde_json::from_str(&text).ok()))
        })
    }

    pub fn set_session_pane(
        &self,
        id: &str,
        workspace_id: &str,
        pane_id: &str,
        runtime: &str,
    ) -> Result<(), StorageError> {
        self.with("record session pane", |conn| {
            execute(
                conn,
                "UPDATE sessions SET workspace_id = ?, pane_id = ?, runtime = ? WHERE id = ?",
                params![workspace_id, pane_id, runtime, id],
            )?;
            Ok(())
        })
    }

    pub(crate) fn claim_session_runtime(
        &self,
        id: &str,
        workspace_id: &str,
        pane_id: &str,
        runtime: &str,
    ) -> Result<bool, StorageError> {
        self.with("record the proven session runtime", |conn| {
            Ok(execute(
                conn,
                "UPDATE sessions SET runtime = ?1
                 WHERE id = ?2 AND workspace_id = ?3 AND pane_id = ?4
                   AND runtime IS NULL AND ended_at IS NULL
                   AND (agent IS NULL OR thread IS NOT NULL OR NOT EXISTS (
                       SELECT 1 FROM sessions AS active
                       WHERE active.agent = sessions.agent AND active.kind = 'pane'
                         AND active.thread IS NULL AND active.runtime = ?1
                         AND active.ended_at IS NULL
                   ))",
                params![runtime, id, workspace_id, pane_id],
            )? == 1)
        })
    }

    pub fn set_session_process(
        &self,
        id: &str,
        pid: i64,
        started_at_ms: Option<f64>,
    ) -> Result<(), StorageError> {
        self.with("record session process", |conn| {
            execute(
                conn,
                "UPDATE sessions SET pid = ?, pid_started_at_ms = ? WHERE id = ?",
                params![pid, started_at_ms, id],
            )?;
            Ok(())
        })
    }

    pub fn end_session(&self, id: &str, end: &SessionEnd) -> Result<(), StorageError> {
        self.with("end session", |conn| {
            transaction(conn, true, || {
                let open: Option<Option<String>> = query_one(
                    conn,
                    "SELECT thread FROM sessions WHERE id = ? AND ended_at IS NULL",
                    params![id],
                    |row| row.get(0),
                )?;
                execute(
                    conn,
                    "UPDATE sessions SET ended_at = ?, outcome = ?, exit_code = ?, input_tokens = ?, cached_input_tokens = ?, output_tokens = ? WHERE id = ?",
                    params![
                        now(),
                        end.outcome,
                        end.exit_code,
                        end.tokens.map(|tokens| tokens.input_tokens),
                        end.tokens.map(|tokens| tokens.cached_input_tokens),
                        end.tokens.map(|tokens| tokens.output_tokens),
                        id,
                    ],
                )?;
                if let Some(thread) = open {
                    let mut text = format!("ended {}", end.outcome.as_str());
                    if let Some(tokens) = end.tokens {
                        let thousands = (i128::from(tokens.input_tokens) + i128::from(tokens.output_tokens) + 500) / 1000;
                        text.push_str(&format!(" {thousands}k tokens"));
                    }
                    journal::journal_in(conn, "session", thread.as_deref(), id, &text)?;
                }
                Ok(())
            })
        })
    }

    pub fn session(&self, id: &str) -> Result<Option<SessionRecord>, StorageError> {
        self.with("read session", |conn| {
            query_one(
                conn,
                "SELECT * FROM sessions WHERE id = ?",
                params![id],
                session_row,
            )
        })
    }

    pub fn open_sessions(&self) -> Result<Vec<SessionRecord>, StorageError> {
        self.with("read open sessions", |conn| {
            query_all(
                conn,
                "SELECT * FROM sessions WHERE ended_at IS NULL ORDER BY started_at, rowid",
                [],
                session_row,
            )
        })
    }

    /// Workspace cleanup requires a session attributed to the active runtime.
    pub fn last_session_in_workspace(
        &self,
        workspace_id: &str,
        runtime: &str,
    ) -> Result<Option<SessionRecord>, StorageError> {
        self.with("read the last session in a workspace", |conn| {
            query_one(
                conn,
                "SELECT * FROM sessions WHERE workspace_id = ? AND runtime = ? ORDER BY started_at DESC, rowid DESC LIMIT 1",
                params![workspace_id, runtime],
                session_row,
            )
        })
    }

    pub fn paused(&self) -> Result<bool, StorageError> {
        if self.mode_hold.borrow().is_some() {
            return Ok(true);
        }
        self.with("read paused", |conn| {
            let paused: Option<i64> =
                query_value(conn, "SELECT paused FROM fleet_state WHERE id = 1", [])?;
            Ok(paused == Some(1))
        })
    }

    /// Since when Fleet is paused, none while it runs. The hold of a mode that
    /// cannot load has no date.
    pub fn paused_since(&self) -> Result<Option<String>, StorageError> {
        self.with("read the pause", |conn| {
            query_value(
                conn,
                "SELECT changed_at FROM fleet_state WHERE id = 1 AND paused = 1",
                [],
            )
        })
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), StorageError> {
        self.with("set paused", |conn| set_paused(conn, paused))
    }

    /// Atomically sets the daemon paused flag and revokes any pending desktop turns
    /// so a rapid pause -> resume can never re-authorize an interrupted Desktop Chief process.
    pub(crate) fn pause_and_revoke_turns(&self) -> Result<(), StorageError> {
        self.with("pause and revoke desktop operations", |conn| {
            transaction(conn, false, || {
                set_paused(conn, true)?;
                conn.execute(
                    "UPDATE desktop_turns SET state='interrupted',finished=? WHERE state='pending'",
                    [now_ms()],
                )?;
                Ok(())
            })
        })
    }
}
