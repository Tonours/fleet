//! The steps of a thread (migration 69): stage and owner-wait rows that
//! SQLite triggers write in the statement that changes a thread or a
//! question, read back for the progress estimate.

use super::*;

/// The most resolved threads one estimate learns from.
pub const STEP_SAMPLE: i64 = 20;

/// One row of `thread_steps`: `kind` is `stage` (value `progress`, `checks`,
/// `review`, `failed` or `done`) or `wait` (value `open` or `closed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadStep {
    pub seq: i64,
    pub kind: String,
    pub value: String,
    pub at: String,
}

/// What makes two resolved threads comparable.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SampleKey {
    pub project: String,
    pub kind: String,
    pub repo: bool,
    pub pr: bool,
}

pub(super) fn step_row(row: &Row<'_>) -> rusqlite::Result<ThreadStep> {
    Ok(ThreadStep {
        seq: row.get("seq")?,
        kind: row.get("kind")?,
        value: row.get("value")?,
        at: row.get("at")?,
    })
}

impl Storage {
    /// The steps of one thread, oldest first.
    pub fn thread_steps(&self, id: &str) -> Result<Vec<ThreadStep>, StorageError> {
        self.with("read thread steps", |conn| {
            query_all(
                conn,
                "SELECT seq, kind, value, at FROM thread_steps WHERE thread = ? ORDER BY seq",
                params![id],
                step_row,
            )
        })
    }

    /// The steps of the latest `limit` resolved threads comparable to `key`,
    /// newest `(resolved_at, id)` first, each thread's rows oldest first. A
    /// thread without recorded rows, a kept one and one resolved any other
    /// way than `merged` with a PR, or `done` without one (`merged` only,
    /// once `key.pr`), is not in it.
    pub fn step_sample(
        &self,
        key: &SampleKey,
        limit: i64,
    ) -> Result<Vec<Vec<ThreadStep>>, StorageError> {
        self.with("read step sample", |conn| {
            let rows = query_all(
                conn,
                "WITH picked AS (SELECT id, resolved_at FROM threads WHERE state = 'resolved' AND kept IS NULL AND project = ?1 AND kind = ?2 AND (repo IS NULL) = ?3 AND EXISTS (SELECT 1 FROM thread_steps WHERE thread = threads.id) AND ((resolution = 'merged' AND pr_number IS NOT NULL) OR (?4 = 0 AND resolution = 'done' AND pr_number IS NULL)) ORDER BY resolved_at DESC, id DESC LIMIT ?5) SELECT picked.id AS thread, s.seq, s.kind, s.value, s.at FROM picked JOIN thread_steps s ON s.thread = picked.id ORDER BY picked.resolved_at DESC, picked.id DESC, s.seq",
                params![key.project, key.kind, i64::from(!key.repo), i64::from(key.pr), limit],
                |row| Ok((row.get::<_, String>("thread")?, step_row(row)?)),
            )?;
            let mut sample: Vec<(String, Vec<ThreadStep>)> = Vec::new();
            for (thread, step) in rows {
                match sample.last_mut() {
                    Some((last, steps)) if *last == thread => steps.push(step),
                    _ => sample.push((thread, vec![step])),
                }
            }
            Ok(sample.into_iter().map(|(_, steps)| steps).collect())
        })
    }
}
