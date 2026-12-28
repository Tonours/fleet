//! Private exchanges survive session rotation and thread pruning. The daemon
//! checks the recipient's work generation in the same transaction as each write.
use super::*;
use std::collections::HashMap;

#[derive(Debug, Serialize)]
pub(crate) struct AgentMessage {
    pub seq: i64,
    pub operation: String,
    #[serde(skip)]
    pub wake: String,
    pub mission: String,
    pub thread: String,
    pub generation: String,
    pub message: String,
    pub sent: i64,
    pub received: Option<i64>,
    pub reply: Option<String>,
    pub answered: Option<i64>,
}

fn message(row: &Row<'_>) -> rusqlite::Result<AgentMessage> {
    Ok(AgentMessage {
        seq: row.get("seq")?,
        operation: row.get("operation")?,
        wake: row.get("wake")?,
        mission: row.get("mission")?,
        thread: row.get("thread")?,
        generation: row.get("generation")?,
        message: row.get("message")?,
        sent: row.get("sent")?,
        received: row.get("received")?,
        reply: row.get("reply")?,
        answered: row.get("answered")?,
    })
}

#[derive(Serialize)]
pub(crate) struct AgentThread {
    pub seq: i64,
    pub thread: String,
    pub generation: String,
    pub root: String,
    pub sent: i64,
}

impl Storage {
    pub(crate) fn agent_events(
        &self,
        thread: &str,
        before: i64,
    ) -> Result<Vec<JournalEvent>, StorageError> {
        self.with("read work journal", |c| {
            query_all(
                c,
                "SELECT j.seq,j.at,j.kind,j.thread,j.subject,j.text,t.slug,t.project
                FROM journal j LEFT JOIN threads t ON t.id=j.thread
                WHERE j.thread=? AND j.seq<? ORDER BY j.seq DESC LIMIT 41",
                params![thread, before],
                journal::event_row,
            )
        })
    }

    pub(crate) fn agent_threads(&self, before: i64) -> Result<Vec<AgentThread>, StorageError> {
        self.with("list private exchanges", |c| {
            query_all(c, "SELECT seq, thread, generation, mission, sent FROM desktop_agent_messages
                WHERE seq IN (SELECT max(seq) FROM desktop_agent_messages GROUP BY thread, generation, mission)
                AND seq < ? ORDER BY seq DESC LIMIT 21", [before], |r| Ok(AgentThread {
                    seq:r.get(0)?, thread:r.get(1)?, generation:r.get(2)?, root:r.get(3)?, sent:r.get(4)?,
                }))
        })
    }

    pub(crate) fn agent_message(
        &self,
        operation: &str,
    ) -> Result<Option<AgentMessage>, StorageError> {
        self.with("read agent message", |c| {
            query_one(
                c,
                "SELECT * FROM desktop_agent_messages WHERE operation=?",
                [operation],
                message,
            )
        })
    }

    pub(crate) fn agent_history(
        &self,
        thread: &str,
        generation: &str,
        mission: &str,
        before: i64,
    ) -> Result<Vec<AgentMessage>, StorageError> {
        self.with("read agent history", |c| {
            query_all(c, "SELECT * FROM desktop_agent_messages WHERE thread=? AND generation=? AND mission=? AND seq<? ORDER BY seq DESC LIMIT 21",
                params![thread, generation, mission, before], message)
        })
    }

    pub(crate) fn private_message(&self, ask: &str) -> Result<Option<AgentMessage>, StorageError> {
        self.with("identify private wake", |c| {
            query_one(
                c,
                "SELECT * FROM desktop_agent_messages WHERE wake=?",
                [ask],
                message,
            )
        })
    }

    /// The latest messages of the owner to any agent since `since`, the oldest
    /// first.
    pub(crate) fn owner_messages(
        &self,
        since: i64,
        limit: i64,
    ) -> Result<Vec<AgentMessage>, StorageError> {
        self.with("read owner messages", |c| {
            query_all(
                c,
                "SELECT * FROM (SELECT * FROM desktop_agent_messages WHERE sent>=? ORDER BY seq DESC LIMIT ?) ORDER BY seq",
                params![since, limit],
                message,
            )
        })
    }

    /// When the journal last spoke of each of these threads.
    pub(crate) fn last_moves(
        &self,
        threads: &[&str],
    ) -> Result<HashMap<String, String>, StorageError> {
        self.with("read last moves", |c| {
            let rows = query_all(
                c,
                "SELECT json_each.value, (SELECT at FROM journal WHERE thread=json_each.value ORDER BY seq DESC LIMIT 1) FROM json_each(?)",
                [json_text(threads)?],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )?;
            Ok(rows.into_iter().filter_map(|(id, at)| Some((id, at?))).collect())
        })
    }

    /// The ask of the oldest message `thread` was neither given nor read.
    pub(crate) fn waiting_message(
        &self,
        thread: &str,
        at: &str,
    ) -> Result<Option<AskRecord>, StorageError> {
        self.with("read waiting message", |c| {
            query_one(
                c,
                "SELECT a.* FROM asks a JOIN desktop_agent_messages m ON m.wake=a.id
                WHERE a.to_agent=? AND a.status='open' AND a.deadline_at>? AND a.typed_at IS NULL
                AND m.received IS NULL ORDER BY m.seq LIMIT 1",
                params![format!("{THREAD_ASK}{thread}"), at],
                ask_row,
            )
        })
    }

    pub(crate) fn start_agent_message(
        &self,
        (operation, wake): (&str, &str),
        mission: &str,
        thread: &str,
        generation: &str,
        body: &str,
        sent: i64,
    ) -> Result<(), StorageError> {
        self.with("store agent message", |c| {
            execute(c,"INSERT INTO desktop_agent_messages(operation,wake,mission,thread,generation,message,sent) VALUES (?,?,?,?,?,?,?)",
                params![operation,wake,mission,thread,generation,body,sent])?;
            Ok(())
        })
    }

    pub(crate) fn receive_agent_message(
        &self,
        operation: &str,
        at: i64,
    ) -> Result<(), StorageError> {
        self.with("mark agent receipt", |c| {
            execute(c,"UPDATE desktop_agent_messages SET received=? WHERE operation=? AND received IS NULL",params![at,operation])?;
            Ok(())
        })
    }

    pub(crate) fn answer_agent_message(
        &self,
        operation: &str,
        reply: &str,
        at: i64,
    ) -> Result<(), StorageError> {
        self.with("record agent reply", |c| {
            execute(c,"UPDATE desktop_agent_messages SET answered=?,reply=? WHERE operation=? AND received IS NOT NULL AND answered IS NULL",params![at,reply,operation])?;
            Ok(())
        })
    }

    /// Keeps, before it is typed, the session that can then hold the whole
    /// text of an owner message, or takes it back when nothing was written. No
    /// session asked for that message, so its ask has this column free.
    pub(crate) fn mark_message_tried(
        &self,
        ask: &str,
        session: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("mark agent message tried", |c| {
            execute(
                c,
                "UPDATE asks SET session_id=? WHERE id=?",
                params![session, ask],
            )?;
            Ok(())
        })
    }

    /// Whether a session can already hold the whole text of an owner message.
    pub(crate) fn message_tried(&self, ask: &str) -> Result<bool, StorageError> {
        self.with("read agent message tried", |c| {
            Ok(query_value(
                c,
                "SELECT EXISTS(SELECT 1 FROM asks WHERE id=? AND session_id IS NOT NULL)",
                [ask],
            )?
            .unwrap_or(false))
        })
    }

    /// Whether `thread` can know a private message of the owner in this generation:
    /// it read one, or Fleet tried to type one whole (including after it answered).
    pub(crate) fn owes_agent_reply(
        &self,
        thread: &str,
        generation: &str,
    ) -> Result<bool, StorageError> {
        self.with("read agent reply owed", |c| {
            Ok(query_value(
                c,
                "SELECT EXISTS(SELECT 1 FROM desktop_agent_messages m LEFT JOIN asks a ON a.id=m.wake
                WHERE m.thread=? AND m.generation=?
                AND (m.received IS NOT NULL OR a.session_id IS NOT NULL))",
                [thread, generation],
            )?
            .unwrap_or(false))
        })
    }

    /// Watermark of private-message delivery/reply state for a `(thread, generation)`.
    /// Comparing before and after a blocking transcript read catches any message that
    /// arrived, was tried, received or answered during the read.
    pub(crate) fn agent_privacy_watermark(
        &self,
        thread: &str,
        generation: &str,
    ) -> Result<(i64, i64, i64, i64), StorageError> {
        self.with("read agent privacy watermark", |c| {
            Ok(c.query_row(
                "SELECT COALESCE(MAX(m.seq), 0),
                        COALESCE(SUM(CASE WHEN a.session_id IS NOT NULL THEN 1 ELSE 0 END), 0),
                        COUNT(m.received),
                        COUNT(m.answered)
                 FROM desktop_agent_messages m
                 LEFT JOIN asks a ON a.id = m.wake
                 WHERE m.thread=? AND m.generation=?",
                [thread, generation],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?)
        })
    }

    /// The messages that `thread` answered.
    pub(crate) fn answered_agent_messages(
        &self,
        thread: &str,
        generation: &str,
    ) -> Result<Vec<AgentMessage>, StorageError> {
        self.with("read answered agent messages", |c| {
            query_all(
                c,
                "SELECT * FROM desktop_agent_messages
                WHERE thread=? AND generation=? AND answered IS NOT NULL",
                [thread, generation],
                message,
            )
        })
    }
}

#[test]
fn replies_are_correlated_even_when_reversed_and_replayed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let db = crate::database::open_storage(&path).unwrap();
    for op in ["first", "second"] {
        db.start_agent_message((op, op), "m", "t", "v", op, 1)
            .unwrap();
        db.answer_agent_message(op, "early", 1).unwrap();
        assert!(db.agent_message(op).unwrap().unwrap().reply.is_none());
        db.receive_agent_message(op, 2).unwrap();
    }
    for op in ["second", "first"] {
        db.answer_agent_message(op, op, 3).unwrap();
    }
    drop(db);
    let db = crate::database::open_storage(&path).unwrap();
    db.receive_agent_message("first", 4).unwrap();
    db.answer_agent_message("first", "changed", 5).unwrap();
    assert!(
        db.agent_history("t", "new", "m", i64::MAX)
            .unwrap()
            .is_empty()
    );
    let history = db.agent_history("t", "v", "m", i64::MAX).unwrap();
    assert_eq!(history.len(), 2);
    assert!(
        db.agent_history("t", "v", "other", i64::MAX)
            .unwrap()
            .is_empty()
    );
    let contacts = db.agent_threads(i64::MAX).unwrap();
    assert_eq!(contacts.len(), 1);
    assert!(db.agent_threads(contacts[0].seq).unwrap().is_empty());
    assert_eq!(history[0].operation, "second");
    for item in history {
        assert_eq!(item.reply.as_ref(), Some(&item.operation));
        assert_eq!(item.received, Some(2));
        assert_eq!(item.answered, Some(3));
    }
}
