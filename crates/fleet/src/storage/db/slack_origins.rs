//! Discussions started by a Slack command (migration 96): their questions go to the
//! owner's DM, never to the configured channel.
use super::*;

impl Storage {
    /// Records that a Slack command started this thread; one row per thread.
    pub fn insert_slack_origin(&self, thread: &str, created_at: &str) -> Result<(), StorageError> {
        self.with("insert slack origin", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_origins (thread, created_at) VALUES (?, ?)",
                params![thread, created_at],
            )?;
            Ok(())
        })
    }

    /// Whether a Slack command started this thread.
    pub fn is_slack_origin(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read slack origin", |conn| {
            exists(
                conn,
                "SELECT 1 FROM slack_origins WHERE thread = ?",
                params![thread],
            )
        })
    }
}
