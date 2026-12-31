//! Asks between sessions.
use super::*;

impl Storage {
    pub(crate) fn board_expiry_due(&self, at: &str) -> Result<bool, StorageError> {
        self.with("check board expiry",|conn|Ok(query_value(conn,"SELECT EXISTS(SELECT 1 FROM asks WHERE status='open' AND deadline_at<=?1) OR EXISTS(SELECT 1 FROM proposals WHERE status='pending' AND expires_at<=?1)",params![at])?.unwrap_or(false)))
    }
    pub(crate) fn board_version(&self) -> Result<i64, StorageError> {
        self.with("read board generation", |conn| {
            Ok(conn
                .prepare_cached("PRAGMA data_version")?
                .query_row([], |row| row.get(0))?)
        })
    }

    /// `recordAsk`: the record and whether this call created it. An id
    /// already recorded, or recorded with `:<n>` appended, returns its latest
    /// ask until that ask's deadline, answered or not, unless a conversation
    /// (a pane, a Slack thread) repeats an answered one; otherwise the new ask
    /// takes the id with one past the latest's `n` appended (the bare id
    /// counts as 1), so a pruned older ask frees no id still in use.
    pub fn record_ask(&self, ask: &NewAsk) -> Result<(AskRecord, bool), StorageError> {
        self.with("record ask", |conn| {
            let last = query_one(
                conn,
                "SELECT * FROM asks WHERE id = ?1 OR (id >= ?1 || ':' AND id < ?1 || ';') ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![ask.id],
                ask_row,
            )?;
            let id = match last {
                // Before its deadline, the last ask dedupes, so a replayed
                // tick, callee or decider reads its answer. A conversation (a
                // pane, a Slack thread) asks an answered request again.
                Some(last)
                    if last.deadline_at > ask.created_at
                        && !(last.status == AskStatus::Answered
                            && Self::converses(conn, &ask.session_id)?) =>
                {
                    return Ok((last, false));
                }
                Some(last) => {
                    let rank = last
                        .id
                        .strip_prefix(&ask.id)
                        .and_then(|rest| rest.strip_prefix(':'))
                        .and_then(|n| n.parse::<u64>().ok())
                        .unwrap_or(1);
                    format!("{}:{}", ask.id, rank + 1)
                }
                None => ask.id.clone(),
            };
            execute(
                conn,
                "INSERT INTO asks (id, from_agent, to_agent, chain, stack, request, session_id, status, created_at, deadline_at) VALUES (?, ?, ?, ?, ?, ?, ?, 'open', ?, ?)",
                params![
                    id,
                    ask.from,
                    ask.to,
                    ask.chain,
                    json_text(&ask.stack)?,
                    ask.request,
                    ask.session_id,
                    ask.created_at,
                    ask.deadline_at,
                ],
            )?;
            let row = Self::select_ask(conn, &id)?
                .ok_or_else(|| Failure::Storage(StorageError::new("storage: ask row vanished")))?;
            Ok((row, true))
        })
    }

    /// Whether a session holds a conversation, whose repeated request is a
    /// new question: a pane, or a one-shot of a Slack thread itself. An agent
    /// asked from that thread answers one ask, so its replay dedupes.
    fn converses(conn: &Connection, session: &str) -> Res<bool> {
        let found: Option<bool> = query_one(
            conn,
            "SELECT kind = 'pane' OR (ask_id IS NULL AND coalesce(chain, '') LIKE 'slack:%') FROM sessions WHERE id = ?",
            params![session],
            |row| row.get(0),
        )?;
        Ok(found.unwrap_or(false))
    }

    fn select_ask(conn: &Connection, id: &str) -> Res<Option<AskRecord>> {
        query_one(
            conn,
            "SELECT * FROM asks WHERE id = ?",
            params![id],
            ask_row,
        )
    }

    pub fn ask(&self, id: &str) -> Result<Option<AskRecord>, StorageError> {
        self.with("read ask", |conn| Self::select_ask(conn, id))
    }

    pub fn expire_asks(&self, at: &str) -> Result<(), StorageError> {
        self.with("expire asks", |conn| {
            execute(
                conn,
                "UPDATE asks SET status = 'expired' WHERE status = 'open' AND deadline_at <= ?",
                params![at],
            )?;
            Ok(())
        })
    }

    pub fn answer_ask(
        &self,
        id: &str,
        answer: &str,
        session_id: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("answer ask", |conn| {
            Ok(execute(
                conn,
                "UPDATE asks SET answer = ?, answered_at = ?, answer_session_id = ?, status = CASE status WHEN 'open' THEN 'answered' ELSE status END WHERE id = ? AND answer IS NULL",
                params![answer, at, session_id, id],
            )? == 1)
        })
    }

    /// The oldest open, unexpired ask `from` waits on; a relayed steer
    /// (`event:` chain) expects no answer and never counts.
    pub fn awaited_ask(&self, from: &str, now: &str) -> Result<Option<String>, StorageError> {
        self.with("read awaited ask", |conn| {
            query_one(
                conn,
                "SELECT id FROM asks WHERE status = 'open' AND from_agent = ? AND deadline_at > ? AND chain NOT LIKE 'event:%' ORDER BY created_at, rowid LIMIT 1",
                params![from, now],
                |row| row.get(0),
            )
        })
    }

    pub fn open_asks(
        &self,
        agents: Option<&[String]>,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read open asks", |conn| match agents {
            None => query_all(
                conn,
                "SELECT * FROM asks WHERE status = 'open' ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![limit],
                ask_row,
            ),
            Some(agents) => {
                let list = json_text(agents)?;
                query_all(
                    conn,
                    "SELECT * FROM asks WHERE status = 'open' AND (from_agent IN (SELECT value FROM json_each(?)) OR to_agent IN (SELECT value FROM json_each(?))) ORDER BY created_at DESC, rowid DESC LIMIT ?",
                    params![list, list, limit],
                    ask_row,
                )
            }
        })
    }

    pub fn deliverable_asks(&self, at: &str) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read deliverable asks", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE status = 'open' AND deadline_at > ? AND to_agent NOT LIKE 'thread:%' ORDER BY created_at, rowid",
                params![at],
                ask_row,
            )
        })
    }

    pub fn thread_asks(&self, at: &str) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read thread asks", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE status = 'open' AND deadline_at > ? AND to_agent LIKE 'thread:%' AND typed_at IS NULL ORDER BY created_at, rowid",
                params![at],
                ask_row,
            )
        })
    }

    pub fn mark_ask_typed(&self, id: &str, at: &str) -> Result<(), StorageError> {
        self.with("mark ask typed", |conn| {
            execute(
                conn,
                "UPDATE asks SET typed_at = ? WHERE id = ? AND typed_at IS NULL",
                params![at, id],
            )?;
            Ok(())
        })
    }

    /// When the last unanswered ask of `thread` reached its agent: at its
    /// typing, or with the wake that carried it.
    pub fn last_ask_typed(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read last ask typed", |conn| {
            Ok(query_one(
                conn,
                "SELECT MAX(IFNULL(w.started_at, a.typed_at)) FROM asks a \
                 LEFT JOIN wakes w ON w.key = ?1 || ':asked:' || a.id \
                 WHERE a.to_agent = ?2 AND a.status <> 'answered' AND a.typed_at IS NOT NULL",
                params![thread, format!("{THREAD_ASK}{thread}")],
                |row| row.get(0),
            )?
            .flatten())
        })
    }

    pub(crate) fn thread_dialogue(
        &self,
        thread: &str,
        since: &str,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read thread exchanges", |conn|query_all(conn,
            "SELECT a.* FROM asks a WHERE (a.from_agent=?1 OR a.to_agent=?1)
             AND a.created_at>=?2 AND NOT EXISTS (SELECT 1 FROM desktop_agent_messages m WHERE m.wake=a.id)
             ORDER BY a.created_at DESC,a.rowid DESC LIMIT 501",
            params![format!("{THREAD_ASK}{thread}"), since],ask_row))
    }

    pub fn asks_from(&self, agent: &str, limit: i64) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read asks from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, limit],
                ask_row,
            )
        })
    }

    pub fn recent_asks_from(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read recent asks from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ?1 \
                 AND (status = 'open' \
                      OR (status = 'answered' AND answered_at > ?2) \
                      OR (status = 'expired' AND COALESCE(answered_at, deadline_at) > ?2)) \
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, \
                          CASE WHEN status = 'open' THEN created_at \
                               ELSE COALESCE(answered_at, deadline_at, created_at) END DESC, \
                          rowid DESC \
                 LIMIT ?3",
                params![agent, since, limit],
                ask_row,
            )
        })
    }

    pub fn asks_from_thread(
        &self,
        thread: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read asks from thread", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ? AND (status = 'open' OR (status = 'answered' AND answered_at > ?)) ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![format!("{THREAD_ASK}{thread}"), since, limit],
                ask_row,
            )
        })
    }

    /// Thread-scoped `self.asks` reader: open asks always sort ahead of
    /// recently answered or recently expired ones (including late answers
    /// recorded on expired asks within the recency window) so the 20-item cap
    /// never evicts an open ask.
    pub fn recent_asks_from_thread(
        &self,
        thread: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<AskRecord>, StorageError> {
        self.with("read recent asks from thread", |conn| {
            query_all(
                conn,
                "SELECT * FROM asks WHERE from_agent = ?1 \
                 AND (status = 'open' \
                      OR (status = 'answered' AND answered_at > ?2) \
                      OR (status = 'expired' AND COALESCE(answered_at, deadline_at) > ?2)) \
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, \
                          CASE WHEN status = 'open' THEN created_at \
                               ELSE COALESCE(answered_at, deadline_at, created_at) END DESC, \
                          rowid DESC \
                 LIMIT ?3",
                params![format!("{THREAD_ASK}{thread}"), since, limit],
                ask_row,
            )
        })
    }

    /// The oldest open ask `thread` sent to an agent, not to a thread.
    pub fn open_agent_ask_from_thread(
        &self,
        thread: &str,
    ) -> Result<Option<AskRecord>, StorageError> {
        self.with("read open agent ask from thread", |conn| {
            query_one(
                conn,
                "SELECT * FROM asks WHERE from_agent = ? AND to_agent NOT LIKE 'thread:%' AND status = 'open' ORDER BY created_at, rowid LIMIT 1",
                params![format!("{THREAD_ASK}{thread}")],
                ask_row,
            )
        })
    }

    /// How many asks `thread` sent to agents, not to threads, after `since`.
    pub fn agent_asks_from_thread_since(
        &self,
        thread: &str,
        since: &str,
    ) -> Result<i64, StorageError> {
        self.with("count agent asks from thread", |conn| {
            Ok(query_value::<i64>(
                conn,
                "SELECT COUNT(*) FROM asks WHERE from_agent = ? AND to_agent NOT LIKE 'thread:%' AND created_at > ?",
                params![format!("{THREAD_ASK}{thread}"), since],
            )?
            .unwrap_or(0))
        })
    }
}
