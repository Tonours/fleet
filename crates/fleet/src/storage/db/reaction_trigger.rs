//! Reviews started by the owner's :eyes: reaction (migration 77): the moment the feature was
//! first enabled, and one row per reaction event already acted on. The review shortcut keeps its
//! uses there too, as `shortcut-<action_ts>`.
use super::*;

impl Storage {
    /// The moment the reaction trigger was first enabled, set to `now` on the first call.
    pub fn reaction_enabled_at(&self, now: i64) -> Result<i64, StorageError> {
        self.with("read reaction trigger start", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO reaction_gate(id, enabled_at) VALUES (1, ?)",
                params![now],
            )?;
            Ok(query_value(
                conn,
                "SELECT enabled_at FROM reaction_gate WHERE id = 1",
                [],
            )?
            .unwrap_or(now))
        })
    }

    /// Records one reaction event or shortcut use; `false` when it was already acted on.
    pub fn claim_reaction_trigger(
        &self,
        channel: &str,
        ts: &str,
        event_ts: &str,
    ) -> Result<bool, StorageError> {
        self.with("claim reaction trigger", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO reaction_triggers(channel, ts, event_ts) VALUES (?, ?, ?)",
                params![channel, ts, event_ts],
            )? > 0)
        })
    }
}
