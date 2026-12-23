//! Reviews that ended without a verdict and start again by themselves (migration 99): one row per
//! request that needed another attempt, moved with it to each new discussion.
use super::*;

/// The verdict reply left, or may have: the request can only settle.
const UNSENT: &str = "NOT EXISTS (SELECT 1 FROM slack_posts WHERE kind='review' AND item=?1 AND generation='') AND NOT EXISTS (SELECT 1 FROM slack_sending WHERE kind='review' AND item=?1 AND generation='')";

fn retry_row(row: &Row<'_>) -> rusqlite::Result<SlackReviewRetry> {
    Ok(SlackReviewRetry {
        attempt: row.get("attempt")?,
        due_at: row.get("due_at")?,
        result: row.get("result")?,
        stale_report: row.get("stale_report")?,
    })
}

/// Moves the pending request of `from`, with the messages, attempts and follow-up it
/// carries, to the discussion `review` admits. Refused when `from` runs, or when the
/// owner stopped it: GitHub was read since that was last checked.
pub(super) fn take_over_on(conn: &Connection, from: &str, review: &SlackReview) -> Res<()> {
    conn.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    if execute(
        conn,
        &format!("UPDATE slack_reviews SET thread = ?, head = ?, reviewer = ?, verify_started_at = NULL, result = NULL
         WHERE thread = ? AND reaction = 'pending' AND lower(repo) = lower(?) AND number = ?
         AND thread IN (SELECT thread FROM slack_review_retries WHERE due_at IS NOT NULL)
         AND thread NOT IN (SELECT id FROM threads WHERE state NOT IN ('failed', 'resolved')
           OR state = 'resolved' AND coalesce(resolve_reason <> '{FREED_FOR_RETRY}', done_at IS NULL))"),
        params![
            review.thread,
            review.head,
            review.reviewer,
            from,
            review.repo,
            review.number
        ],
    )? != 1
    {
        return Err(Failure::Refused(format!(
            "review {from} no longer waits for another attempt"
        )));
    }
    execute(
        conn,
        "UPDATE slack_review_sources SET thread = ? WHERE thread = ?",
        params![review.thread, from],
    )?;
    execute(
        conn,
        "UPDATE slack_review_retries SET thread = ?, due_at = NULL, stale_report = 0 WHERE thread = ?",
        params![review.thread, from],
    )?;
    execute(
        conn,
        "UPDATE review_followups SET thread = ?, verified_head = ?, verified_at = ? WHERE thread = ?",
        params![review.thread, review.head, now_ms(), from],
    )?;
    Ok(())
}

impl Storage {
    pub fn slack_review_retry(
        &self,
        thread: &str,
    ) -> Result<Option<SlackReviewRetry>, StorageError> {
        self.with("read slack review retry", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_review_retries WHERE thread = ?",
                [thread],
                retry_row,
            )
        })
    }

    /// Plans one more attempt of a pending request and drops the error it had
    /// stored; `counted` when the last one ran. `false` once its verdict left for Slack.
    pub fn schedule_slack_review_retry(
        &self,
        thread: &str,
        due_at: &str,
        result: &str,
        counted: bool,
    ) -> Result<bool, StorageError> {
        self.with("schedule slack review retry", |conn| {
            transaction(conn, true, || {
                if execute(
                    conn,
                    &format!("UPDATE slack_reviews SET result = NULL, verify_started_at = NULL WHERE thread = ?1 AND reaction = 'pending' AND {UNSENT}"),
                    [thread],
                )? != 1
                {
                    return Ok(false);
                }
                execute(
                    conn,
                    "INSERT INTO slack_review_retries (thread, attempt, due_at, result) VALUES (?1, ?4, ?2, ?3)
                     ON CONFLICT (thread) DO UPDATE SET attempt = attempt + excluded.attempt, due_at = excluded.due_at, result = excluded.result",
                    params![thread, due_at, result, counted],
                )?;
                Ok(true)
            })
        })
    }

    /// Moves the start of a waiting attempt without counting another one. A start that
    /// failed may have freed the name of its discussion, which reads as failed again.
    pub fn postpone_slack_review_retry(
        &self,
        thread: &str,
        due_at: &str,
    ) -> Result<(), StorageError> {
        self.with("postpone slack review retry", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "UPDATE slack_review_retries SET due_at = ? WHERE thread = ? AND due_at IS NOT NULL",
                    params![due_at, thread],
                )?;
                execute(
                    conn,
                    "UPDATE threads SET state = 'failed', error = 'its review could not start again', resolution = NULL, resolved_at = NULL, resolved_head = NULL, resolve_reason = NULL, kept = NULL, updated_at = ?
                     WHERE id = ? AND state = 'resolved' AND resolve_reason = ?",
                    params![now(), thread, FREED_FOR_RETRY],
                )?;
                Ok(())
            })
        })
    }

    /// Ends the wait of a request that needs no other run, read at `head`, with the
    /// `result` that closes it when no verdict will come.
    pub fn end_slack_review_retry(
        &self,
        thread: &str,
        head: &str,
        result: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("end slack review retry", |conn| {
            transaction(conn, true, || {
                execute(
                    conn,
                    "UPDATE slack_review_retries SET due_at = NULL, stale_report = stale_report
                       OR EXISTS (SELECT 1 FROM slack_reviews WHERE thread = ?1 AND head <> ?2)
                     WHERE thread = ?1",
                    params![thread, head],
                )?;
                execute(
                    conn,
                    "UPDATE slack_reviews SET head = ?, result = coalesce(result, ?) WHERE thread = ? AND reaction = 'pending'",
                    params![head, result, thread],
                )?;
                Ok(())
            })
        })
    }

    /// The owner asked for a review of this PR again: the request already waiting
    /// for its next attempt starts it now, with all its attempts and time back, even one
    /// the owner stopped before asking.
    pub fn hasten_slack_review_retry(
        &self,
        repo: &str,
        number: i64,
        reviewer: &str,
        now: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("hasten slack review retry", |conn| {
            transaction(conn, true, || {
                let waiting: Option<String> = query_value(
                    conn,
                    "SELECT r.thread FROM slack_reviews r JOIN slack_review_retries w ON w.thread = r.thread
                     WHERE lower(r.repo) = lower(?) AND r.number = ? AND lower(r.reviewer) = lower(?)
                     AND r.reaction = 'pending' AND w.due_at IS NOT NULL ORDER BY r.created_at LIMIT 1",
                    params![repo, number, reviewer],
                )?;
                if let Some(thread) = &waiting {
                    execute(
                        conn,
                        "UPDATE slack_review_retries SET attempt = 0, due_at = ? WHERE thread = ?",
                        params![now, thread],
                    )?;
                    execute(
                        conn,
                        "UPDATE slack_reviews SET created_at = ? WHERE thread = ?",
                        params![now, thread],
                    )?;
                    execute(
                        conn,
                        "UPDATE threads SET resolve_reason = ? WHERE id = ? AND state = 'resolved'",
                        params![FREED_FOR_RETRY, thread],
                    )?;
                }
                Ok(waiting)
            })
        })
    }
}
