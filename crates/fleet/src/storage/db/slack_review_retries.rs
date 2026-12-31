//! Reviews that ended without a verdict and start again by themselves (migration 99): one row per
//! request that needed another attempt, moved with it to each new discussion.
use super::review_followup::{adopt_local_followup_on, follow_push_on};
use super::slack_reviews::reset_statuses;
use super::*;

/// The verdict reply left, or may have: the request can only settle.
const UNSENT: &str = "NOT EXISTS (SELECT 1 FROM slack_posts WHERE kind='review' AND item=?1 AND generation='') AND NOT EXISTS (SELECT 1 FROM slack_sending WHERE kind='review' AND item=?1 AND generation='')";

/// The owner stopped the discussion `t`: only the reason that frees its name is not a stop.
const STOPPED: &str =
    "t.state = 'resolved' AND coalesce(t.resolve_reason <> 'retried', t.done_at IS NULL)";

fn retry_row(row: &Row<'_>) -> rusqlite::Result<SlackReviewRetry> {
    Ok(SlackReviewRetry {
        attempt: row.get("attempt")?,
        due_at: row.get("due_at")?,
        result: row.get("result")?,
        stale_report: row.get("stale_report")?,
    })
}

/// Moves the pending request of `from`, with the messages, attempts and follow-up it
/// carries, to the discussion `review` admits. Reviews posted since the request keep
/// counting, unless another GitHub account reviews now. Refused when `from` runs, or when the
/// owner stopped it: GitHub was read since that was last checked.
pub(super) fn take_over_on(conn: &Connection, from: &str, review: &SlackReview) -> Res<()> {
    conn.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    if execute(
        conn,
        &format!(
            "UPDATE slack_reviews SET thread = ?, head = ?,
         baseline_review = CASE WHEN lower(reviewer) = lower(?) THEN baseline_review ELSE ? END,
         reviewer = ?, verify_started_at = NULL, result = NULL
         WHERE thread = ? AND reaction = 'pending' AND lower(repo) = lower(?) AND number = ?
         AND thread IN (SELECT thread FROM slack_review_retries WHERE due_at IS NOT NULL)
         AND thread NOT IN (SELECT t.id FROM threads t WHERE t.state NOT IN ('failed', 'resolved') OR {STOPPED})"
        ),
        params![
            review.thread,
            review.head,
            review.reviewer,
            review.baseline_review,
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
        "UPDATE slack_review_retries SET thread = ?1, due_at = NULL, stale_report = 0, earlier = json_insert(earlier, '$[#]', ?2) WHERE thread = ?2",
        params![review.thread, from],
    )?;
    execute(
        conn,
        "UPDATE review_followups SET thread = ? WHERE thread = ?",
        params![review.thread, from],
    )?;
    Ok(())
}

fn renew_on(conn: &Connection, thread: &str, now: &str) -> Res<()> {
    execute(
        conn,
        "UPDATE slack_review_retries SET attempt = 0 WHERE thread = ?",
        [thread],
    )?;
    execute(
        conn,
        "UPDATE slack_reviews SET created_at = ? WHERE thread = ? AND reaction = 'pending'",
        params![now, thread],
    )?;
    Ok(())
}

/// The review `thread`, asked outside Slack, answers in the Slack thread of `asked` from now
/// on. `false` when that one has none, or when its message still waits for another review.
fn adopt_on(conn: &Connection, thread: &str, asked: &SlackReview) -> Res<bool> {
    if asked.channel.is_empty() {
        return Ok(false);
    }
    let key = params![asked.channel, asked.request_ts, asked.repo, asked.number];
    let replaced = execute(
        conn,
        "UPDATE slack_reviews SET request_ts = 'replaced-' || thread WHERE channel = ? AND request_ts = ? AND repo = ? AND number = ? AND reaction <> 'pending'",
        key,
    )? == 1;
    if exists(
        conn,
        "SELECT 1 FROM slack_reviews WHERE channel = ? AND request_ts = ? AND repo = ? AND number = ?",
        key,
    )? {
        return Ok(false);
    }
    execute(
        conn,
        "UPDATE slack_reviews SET channel = ?, root_ts = ?, request_ts = ? WHERE thread = ?",
        params![asked.channel, asked.root_ts, asked.request_ts, thread],
    )?;
    let row = SlackReview {
        thread: thread.to_string(),
        ..asked.clone()
    };
    anchor_slack_review_on(conn, &row, replaced)?;
    Ok(true)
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

    /// Whether a review of the pull request ended without a verdict and has another
    /// attempt to come: nothing reviews the pull request there until it starts.
    pub fn slack_review_attempt_waits(
        &self,
        repo: &str,
        number: i64,
    ) -> Result<bool, StorageError> {
        self.with("find a waiting review attempt", |conn| {
            exists(
                conn,
                "SELECT 1 FROM slack_reviews r JOIN threads t ON t.id = r.thread
                 LEFT JOIN slack_review_retries n ON n.thread = r.thread
                 WHERE r.reaction = 'pending' AND r.own = 0 AND r.executor = 'thread'
                 AND lower(r.repo) = lower(?) AND r.number = ?
                 AND (n.due_at IS NOT NULL OR t.state = 'failed')",
                params![repo, number],
            )
        })
    }

    /// The discussion that carries now the pending request `thread` once ran.
    pub fn slack_review_moved_to(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read moved slack review", |conn| {
            query_one(
                conn,
                "SELECT r.thread FROM slack_reviews r JOIN slack_review_retries w ON w.thread = r.thread
                 WHERE r.reaction = 'pending' AND EXISTS (SELECT 1 FROM json_each(w.earlier) WHERE value = ?)",
                [thread],
                |row| row.get(0),
            )
        })
    }

    /// The end of a review of the same PR asked after `run`, which answers it too: `None`
    /// inside when that review has no result yet, else its clean one at `head`. GitHub
    /// shows every other verdict.
    pub fn later_slack_review(
        &self,
        run: &SlackReview,
        head: &str,
    ) -> Result<Option<Option<String>>, StorageError> {
        self.with("read later slack review", |conn| {
            query_one(
                conn,
                "SELECT result FROM slack_reviews
                 WHERE thread <> ? AND lower(repo) = lower(?) AND number = ? AND lower(reviewer) = lower(?)
                 AND own = 0 AND executor = 'thread' AND created_at > ?
                 AND (result IS NULL AND reaction = 'pending'
                   OR head = ? AND iif(json_valid(result), json_extract(result, '$.verdict'), NULL) = 'clean')
                 ORDER BY result IS NOT NULL LIMIT 1",
                params![
                    run.thread,
                    run.repo,
                    run.number,
                    run.reviewer,
                    run.created_at,
                    head
                ],
                |row| row.get(0),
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
    /// failed may have freed the name of its discussion, which reads as failed again
    /// unless a thread on another machine took that name.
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
                     WHERE id = ? AND state = 'resolved' AND resolve_reason = ?
                       AND NOT EXISTS (SELECT 1 FROM dispatches d WHERE d.project = threads.project AND d.slug = threads.slug AND d.state IN ('sent','started'))",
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

    /// The owner asks for the review `asked` of a PR that may have one. A review that runs
    /// answers it: it restarts by itself when it finds the PR moved, but not once it has a verdict
    /// on the older commit: a follow-up then reviews the push. Else the
    /// request waiting for its next attempt starts it now, with all its attempts and time back;
    /// so does one that failed or that the owner stopped, as long as nothing told it to Slack.
    /// What GitHub held when the owner asked is no answer to that request.
    pub fn hasten_slack_review_retry(
        &self,
        asked: &SlackReview,
        now: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("hasten slack review retry", |conn| {
            transaction(conn, true, || {
                let running = query_one(
                    conn,
                    "SELECT r.* FROM slack_reviews r JOIN threads t ON t.id = r.thread
                     WHERE lower(r.repo) = lower(?) AND r.number = ? AND lower(r.reviewer) = lower(?)
                     AND r.reaction = 'pending' AND r.own = 0 AND r.executor = 'thread' AND r.result IS NULL
                     AND t.state NOT IN ('failed', 'resolved')
                     ORDER BY r.created_at DESC LIMIT 1",
                    params![asked.repo, asked.number, asked.reviewer],
                    slack_review_row,
                )?;
                if let Some(running) = running {
                    renew_on(conn, &running.thread, now)?;
                    if running.head != asked.head {
                        let at = parse_ms(now).unwrap_or_else(now_ms);
                        follow_push_on(conn, &running, asked, at)?;
                    } else if running.channel.is_empty() && adopt_on(conn, &running.thread, asked)?
                    {
                        adopt_local_followup_on(conn, &running.thread, asked)?;
                    }
                    return Ok(Some(running.thread));
                }
                let ended: Vec<(String, bool, bool, bool)> = query_all(
                    conn,
                    &format!("SELECT r.thread, w.due_at IS NOT NULL, r.result IS NOT NULL, r.channel = '' FROM slack_reviews r JOIN threads t ON t.id = r.thread
                     LEFT JOIN slack_review_retries w ON w.thread = r.thread
                     WHERE lower(r.repo) = lower(?) AND r.number = ?
                     AND r.reaction = 'pending' AND r.own = 0 AND r.executor = 'thread'
                     AND (w.due_at IS NOT NULL OR t.state IN ('failed', 'resolved')
                       AND coalesce(iif(json_valid(r.result), json_extract(r.result, '$.verdict'), NULL) IN ('failed', 'inconclusive'), t.state = 'failed' OR {STOPPED}))
                     ORDER BY w.due_at IS NULL, r.created_at"),
                    params![asked.repo, asked.number],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?;
                for (thread, waiting, told, local) in ended {
                    if !waiting && !exists(conn, &format!("SELECT 1 WHERE {UNSENT}"), [&thread])? {
                        continue;
                    }
                    execute(
                        conn,
                        "INSERT INTO slack_review_retries (thread, attempt, due_at, result)
                         SELECT thread, 0, ?1, coalesce(result, '') FROM slack_reviews WHERE thread = ?2
                         ON CONFLICT (thread) DO UPDATE SET attempt = 0, due_at = excluded.due_at",
                        params![now, thread],
                    )?;
                    let adopted = local && adopt_on(conn, &thread, asked)?;
                    if adopted {
                        adopt_local_followup_on(conn, &thread, asked)?;
                    }
                    if told || adopted {
                        reset_statuses(conn, &thread)?;
                        execute(
                            conn,
                            "UPDATE slack_review_sources SET eyes_done = 0 WHERE thread = ?",
                            [&thread],
                        )?;
                    }
                    execute(
                        conn,
                        "UPDATE slack_reviews SET created_at = ?, reviewer = ?, baseline_review = max(baseline_review, ?), result = NULL, verify_started_at = NULL WHERE thread = ?",
                        params![now, asked.reviewer, asked.baseline_review, thread],
                    )?;
                    execute(
                        conn,
                        "UPDATE threads SET resolve_reason = ? WHERE id = ? AND state = 'resolved'",
                        params![FREED_FOR_RETRY, thread],
                    )?;
                    return Ok(Some(thread));
                }
                Ok(None)
            })
        })
    }

    /// The owner asked again for a review that runs: if it fails, it has all its attempts
    /// and time back.
    pub fn renew_slack_review(&self, thread: &str, now: &str) -> Result<(), StorageError> {
        self.with("renew slack review", |conn| {
            transaction(conn, true, || renew_on(conn, thread, now))
        })
    }

    /// Adopts a pending local review (no Slack channel yet, before settlement) into a Slack thread
    /// and migrates any open local follow-up for that PR to keep a single Slack-anchored follow-up.
    pub fn adopt_running_local_review(
        &self,
        thread: &str,
        channel: &str,
        root_ts: &str,
        request_ts: &str,
        repo: &str,
        number: i64,
    ) -> Result<bool, StorageError> {
        if channel.is_empty() {
            return Ok(false);
        }
        let asked = SlackReview {
            thread: thread.to_string(),
            channel: channel.to_string(),
            root_ts: root_ts.to_string(),
            request_ts: request_ts.to_string(),
            repo: repo.to_string(),
            number,
            head: String::new(),
            reviewer: String::new(),
            own: false,
            baseline_review: 0,
            executor: SlackReviewExecutor::Thread,
            receipt: None,
            created_at: String::new(),
            verify_started_at: None,
            result: None,
            reaction: "pending".into(),
            reacted_at: None,
        };
        self.with("adopt running local review", |conn| {
            transaction(conn, true, || {
                let eligible = exists(
                    conn,
                    "SELECT 1 FROM slack_reviews
                     WHERE thread = ? AND lower(repo) = lower(?) AND number = ?
                     AND channel = '' AND reaction = 'pending'
                     AND own = 0 AND executor = 'thread'",
                    params![thread, repo, number],
                )?;
                if !eligible || !adopt_on(conn, thread, &asked)? {
                    return Ok(false);
                }
                adopt_local_followup_on(conn, thread, &asked)?;
                Ok(true)
            })
        })
    }
}
