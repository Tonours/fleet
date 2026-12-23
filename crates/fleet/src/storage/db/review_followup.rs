//! Slack reviews that ended with findings and keep following their PR (migration 78): one row per
//! Slack thread and PR, open until the PR is approved, merged or closed, or goes quiet.
use super::*;

/// An open follow-up: the latest run, the last observed head and the times that decide the next run.
/// Times are milliseconds; `head` is the last head seen on GitHub, `verified_head` the head the
/// latest run started on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewFollowup {
    pub id: i64,
    pub channel: String,
    pub root_ts: String,
    pub request_ts: String,
    pub repo: String,
    pub number: i64,
    pub thread: String,
    pub head: String,
    pub verified_head: String,
    pub verified_at: i64,
    pub replied_at: i64,
    pub last_event_at: i64,
    pub runs: i64,
}

fn followup_row(row: &Row<'_>) -> rusqlite::Result<ReviewFollowup> {
    Ok(ReviewFollowup {
        id: row.get("id")?,
        channel: row.get("channel")?,
        root_ts: row.get("root_ts")?,
        request_ts: row.get("request_ts")?,
        repo: row.get("repo")?,
        number: row.get("number")?,
        thread: row.get("thread")?,
        head: row.get("head")?,
        verified_head: row.get("verified_head")?,
        verified_at: row.get("verified_at")?,
        replied_at: row.get("replied_at")?,
        last_event_at: row.get("last_event_at")?,
        runs: row.get("runs")?,
    })
}

impl Storage {
    /// Opens, or reopens from scratch, the follow-up of a Slack review that ended with findings.
    /// `started_at` is when that review started: replies before it are already covered.
    pub fn open_review_followup(
        &self,
        review: &SlackReview,
        started_at: i64,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("open review follow-up", |conn| {
            execute(
                conn,
                "INSERT INTO review_followups (channel, root_ts, request_ts, repo, number, thread, head, verified_head, verified_at, replied_at, last_event_at, runs, state, reason, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?8, ?9, 0, 'open', NULL, ?10)
                 ON CONFLICT (channel, root_ts, repo, number) DO UPDATE SET
                   request_ts = excluded.request_ts, thread = excluded.thread, head = excluded.head,
                   verified_head = excluded.verified_head, verified_at = excluded.verified_at,
                   replied_at = excluded.replied_at, last_event_at = excluded.last_event_at,
                   runs = 0, state = 'open', reason = NULL, updated_at = excluded.updated_at",
                params![
                    review.channel,
                    review.root_ts,
                    review.request_ts,
                    review.repo,
                    review.number,
                    review.thread,
                    review.head,
                    started_at,
                    now,
                    iso_string(now_ms())
                ],
            )?;
            Ok(())
        })
    }

    /// The session of `thread` reviews `head` with every reply made before `now`, unless a
    /// dialog still keeps its task from it.
    pub fn cover_review_followups(
        &self,
        thread: &str,
        head: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("cover review follow-ups", |conn| {
            execute(
                conn,
                "UPDATE review_followups SET verified_head = ?, verified_at = ?, updated_at = ?
                 WHERE thread = ? AND state = 'open'
                 AND thread IN (SELECT id FROM threads WHERE state <> 'starting')",
                params![head, now, iso_string(now_ms()), thread],
            )?;
            Ok(())
        })
    }

    /// Closes the open follow-up of this Slack thread and PR; `false` when none was open.
    pub fn close_review_followup(
        &self,
        channel: &str,
        root_ts: &str,
        repo: &str,
        number: i64,
        reason: &str,
    ) -> Result<bool, StorageError> {
        self.with("close review follow-up", |conn| {
            Ok(execute(
                conn,
                "UPDATE review_followups SET state = 'closed', reason = ?, updated_at = ?
                 WHERE channel = ? AND root_ts = ? AND repo = ? AND number = ? AND state = 'open'",
                params![reason, iso_string(now_ms()), channel, root_ts, repo, number],
            )? > 0)
        })
    }

    /// An approval or a replacement may have arrived during the PR lookup.
    pub(crate) fn followup_current(&self, followup: &ReviewFollowup) -> Result<bool, StorageError> {
        self.with("recheck review follow-up", |c| {
            Ok(query_one(
                c,
                "SELECT * FROM review_followups WHERE id=? AND state='open'",
                [followup.id],
                followup_row,
            )?
            .as_ref()
                == Some(followup))
        })
    }

    /// Every open follow-up, oldest first.
    pub fn open_review_followups(&self) -> Result<Vec<ReviewFollowup>, StorageError> {
        self.with("list review follow-ups", |conn| {
            query_all(
                conn,
                "SELECT * FROM review_followups WHERE state = 'open' ORDER BY id",
                [],
                followup_row,
            )
        })
    }

    /// Saves what a sweep observed or started on an open follow-up.
    pub fn save_review_followup(&self, followup: &ReviewFollowup) -> Result<(), StorageError> {
        self.with("save review follow-up", |conn| {
            execute(
                conn,
                "UPDATE review_followups SET thread = ?, head = ?, verified_head = ?, verified_at = ?, replied_at = ?, last_event_at = ?, runs = ?, updated_at = ?
                 WHERE id = ? AND state = 'open'",
                params![
                    followup.thread,
                    followup.head,
                    followup.verified_head,
                    followup.verified_at,
                    followup.replied_at,
                    followup.last_event_at,
                    followup.runs,
                    iso_string(now_ms()),
                    followup.id
                ],
            )?;
            Ok(())
        })
    }
}
