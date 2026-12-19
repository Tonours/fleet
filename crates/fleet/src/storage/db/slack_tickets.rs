//! Ticket requests made from Slack (migration 95): the thread of the mention, told once of
//! the discussion's ticket.
use super::*;

/// One `@fleet ticket` discussion waiting to post its ticket in the mention's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackTicket {
    /// The fleet thread of the discussion.
    pub thread: String,
    pub channel: String,
    /// The Slack thread root of the mention.
    pub root_ts: String,
    pub created_at: String,
    /// `pending`, `done` (posted) or `unavailable` (nothing to post).
    pub state: String,
    /// When the first send began: a row attempted with no send line left is not sent again.
    pub attempted_at: Option<String>,
}

fn ticket_row(row: &Row<'_>) -> rusqlite::Result<SlackTicket> {
    Ok(SlackTicket {
        thread: row.get("thread")?,
        channel: row.get("channel")?,
        root_ts: row.get("root_ts")?,
        created_at: row.get("created_at")?,
        state: row.get("state")?,
        attempted_at: row.get("attempted_at")?,
    })
}

impl Storage {
    /// Records a ticket request; one row per discussion.
    pub fn insert_slack_ticket(
        &self,
        thread: &str,
        channel: &str,
        root_ts: &str,
        created_at: &str,
    ) -> Result<(), StorageError> {
        self.with("insert slack ticket", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_tickets (thread, channel, root_ts, created_at) VALUES (?, ?, ?, ?)",
                params![thread, channel, root_ts, created_at],
            )?;
            Ok(())
        })
    }

    pub fn pending_slack_tickets(&self) -> Result<Vec<SlackTicket>, StorageError> {
        self.with("pending slack tickets", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_tickets WHERE state = 'pending' ORDER BY created_at, thread",
                [],
                ticket_row,
            )
        })
    }

    pub fn slack_ticket(&self, thread: &str) -> Result<Option<SlackTicket>, StorageError> {
        self.with("read slack ticket", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_tickets WHERE thread = ?",
                params![thread],
                ticket_row,
            )
        })
    }

    /// Settles a pending row as `done` or `unavailable` and drops the send line of its
    /// reply in the same transaction; false when it was settled already.
    pub fn settle_slack_ticket(
        &self,
        thread: &str,
        state: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("settle slack ticket", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "DELETE FROM slack_sending WHERE kind = 'notice' AND generation = '' AND item IN (SELECT root_ts || '/ticket:' || thread FROM slack_tickets WHERE thread = ? AND state = 'pending')",
                    params![thread],
                )?;
                Ok(execute(
                    conn,
                    "UPDATE slack_tickets SET state = ?, settled_at = ? WHERE thread = ? AND state = 'pending'",
                    params![state, at, thread],
                )? == 1)
            })
        })
    }

    /// Forgets the first send of a row whose send verifiably did not happen.
    pub fn clear_slack_ticket_attempt(&self, thread: &str) -> Result<(), StorageError> {
        self.with("clear slack ticket attempt", |conn| {
            execute(
                conn,
                "UPDATE slack_tickets SET attempted_at = NULL WHERE thread = ? AND state = 'pending'",
                params![thread],
            )?;
            Ok(())
        })
    }

    /// Marks the first send of a pending row, before its `slack_sending` line exists.
    pub fn attempt_slack_ticket(&self, thread: &str, at: &str) -> Result<(), StorageError> {
        self.with("attempt slack ticket", |conn| {
            execute(
                conn,
                "UPDATE slack_tickets SET attempted_at = ? WHERE thread = ? AND state = 'pending' AND attempted_at IS NULL",
                params![at, thread],
            )?;
            Ok(())
        })
    }

    /// Settles the rows pending since before `before` as `unavailable` and drops the send
    /// line of their reply in the same transaction; returns how many.
    pub fn expire_slack_tickets(&self, before: &str, at: &str) -> Result<usize, StorageError> {
        self.with("expire slack tickets", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "DELETE FROM slack_sending WHERE kind = 'notice' AND generation = '' AND item IN (SELECT root_ts || '/ticket:' || thread FROM slack_tickets WHERE state = 'pending' AND created_at < ?)",
                    params![before],
                )?;
                execute(
                    conn,
                    "UPDATE slack_tickets SET state = 'unavailable', settled_at = ? WHERE state = 'pending' AND created_at < ?",
                    params![at, before],
                )
            })
        })
    }
}
