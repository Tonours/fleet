//! Reviews that gave a verdict and keep following their PR (migration 78): one row per Slack
//! thread, or per request made elsewhere, and PR, open until the PR is merged or closed.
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

/// Follows the PR of `review` from the Slack thread it was asked in: its session read `head` and
/// the replies made before `started_at`.
pub(super) fn open_followup_on(
    conn: &Connection,
    review: &SlackReview,
    head: &str,
    started_at: i64,
    now: i64,
) -> Res<()> {
    // One request made outside Slack follows a PR at a time, and none while a Slack thread does. The
    // one that waits for a push this review did not read goes on from what it saw.
    if review.channel.is_empty()
        && exists(
            conn,
            "SELECT 1 FROM review_followups
             WHERE lower(repo) = lower(?1) AND number = ?2 AND state = 'open'
             AND (channel <> '' OR (thread = ?3 AND root_ts <> ?4 AND verified_head = ?5))",
            params![
                review.repo,
                review.number,
                review.thread,
                review.root_ts,
                head
            ],
        )?
    {
        return Ok(());
    }
    execute(
        conn,
        "UPDATE review_followups SET state = 'closed', reason = 'replaced', updated_at = ?
         WHERE channel = '' AND (? <> '' OR root_ts <> ?) AND lower(repo) = lower(?) AND number = ? AND state = 'open'",
        params![iso_string(now_ms()), review.channel, review.root_ts, review.repo, review.number],
    )?;
    execute(
        conn,
                "INSERT INTO review_followups (channel, root_ts, request_ts, repo, number, thread, head, verified_head, verified_at, replied_at, last_event_at, runs, state, reason, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?8, ?9, 0, 'open', NULL, ?10)
                 ON CONFLICT (channel, root_ts, repo, number) DO UPDATE SET
                   request_ts = excluded.request_ts, thread = excluded.thread, head = excluded.head,
                   verified_head = excluded.verified_head, verified_at = excluded.verified_at,
                   replied_at = excluded.replied_at, last_event_at = excluded.last_event_at,
                   runs = 0, reason = iif(state = 'open', reason, NULL), state = 'open', updated_at = excluded.updated_at",
                params![
                    review.channel,
                    review.root_ts,
                    review.request_ts,
                    review.repo,
                    review.number,
                    review.thread,
                    head,
                    started_at,
                    now,
                    iso_string(now_ms())
                ],
            )?;
    Ok(())
}

/// Follows the push that `asked` found during the review `running`: in that review's own Slack
/// thread, where its verdict goes too, else where the owner asked. One follow-up per running
/// review: a second one would review the same push without posting there.
pub(super) fn follow_push_on(
    conn: &Connection,
    running: &SlackReview,
    asked: &SlackReview,
    now: i64,
) -> Res<()> {
    let followed = execute(
        conn,
        "UPDATE review_followups SET runs = 0 WHERE thread = ? AND state = 'open' AND channel <> ''",
        [&running.thread],
    )?;
    if followed > 0 {
        return Ok(());
    }
    let followed = exists(
        conn,
        "SELECT 1 FROM review_followups WHERE thread = ? AND state = 'open' AND reason IS NULL",
        [&running.thread],
    )?;
    execute(
        conn,
        "UPDATE review_followups SET state = 'closed', reason = 'replaced', updated_at = ?
         WHERE thread = ? AND state = 'open'",
        params![iso_string(now_ms()), running.thread],
    )?;
    let place = if running.channel.is_empty() {
        asked
    } else {
        running
    };
    // An automatic run has no message of its own.
    let request_ts = if place
        .request_ts
        .starts_with(|first: char| first.is_ascii_digit())
    {
        &place.request_ts
    } else {
        &place.root_ts
    };
    let asked = SlackReview {
        thread: running.thread.clone(),
        request_ts: request_ts.clone(),
        ..place.clone()
    };
    let judged = followed
        || exists(
            conn,
            "SELECT 1 FROM review_followups
         WHERE channel = ? AND root_ts = ? AND repo = ? AND number = ?
         AND state = 'open' AND reason IS NULL",
            params![place.channel, place.root_ts, place.repo, place.number],
        )?;
    open_followup_on(conn, &asked, &running.head, now, now)?;
    // Told apart from one that a verdict opened: it ends when the owner stops the review.
    if !judged {
        execute(
            conn,
            "UPDATE review_followups SET reason = 'asked' WHERE thread = ? AND state = 'open'",
            [&running.thread],
        )?;
    }
    Ok(())
}

/// Moves an open local follow-up of `(asked.repo, asked.number)` to the Slack thread of `asked`
/// when Slack adopts a running or retrying local review. Leaves storage unchanged when no local
/// follow-up is open yet so the review's verdict opens the Slack follow-up once it settles.
pub(super) fn adopt_local_followup_on(
    conn: &Connection,
    thread: &str,
    asked: &SlackReview,
) -> Res<()> {
    if asked.channel.is_empty() {
        return Ok(());
    }
    let Some((old, reason)) = query_one(
        conn,
        "SELECT * FROM review_followups
         WHERE channel = '' AND lower(repo) = lower(?1) AND number = ?2 AND state = 'open'
         ORDER BY id LIMIT 1",
        params![asked.repo, asked.number],
        |row| Ok((followup_row(row)?, row.get::<_, Option<String>>("reason")?)),
    )?
    else {
        return Ok(());
    };
    let updated = iso_string(now_ms());
    execute(
        conn,
        "UPDATE review_followups SET state = 'closed', reason = 'replaced', updated_at = ?
         WHERE channel = '' AND lower(repo) = lower(?) AND number = ? AND state = 'open'",
        params![updated, asked.repo, asked.number],
    )?;
    execute(
        conn,
        "INSERT INTO review_followups (channel, root_ts, request_ts, repo, number, thread, head, verified_head, verified_at, replied_at, last_event_at, runs, state, reason, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, 'open', ?12, ?13)
         ON CONFLICT (channel, root_ts, repo, number) DO UPDATE SET
           request_ts = excluded.request_ts, thread = excluded.thread, head = excluded.head,
           verified_head = excluded.verified_head, verified_at = excluded.verified_at,
           replied_at = excluded.replied_at, last_event_at = excluded.last_event_at,
           runs = 0, reason = iif(state = 'open', reason, excluded.reason), state = 'open', updated_at = excluded.updated_at",
        params![
            asked.channel,
            asked.root_ts,
            asked.request_ts,
            asked.repo,
            asked.number,
            thread,
            old.head,
            old.verified_head,
            old.verified_at,
            old.replied_at,
            old.last_event_at,
            reason,
            updated
        ],
    )?;
    Ok(())
}

impl Storage {
    /// Opens, or reopens from scratch, the follow-up of a review that gave a verdict.
    /// `started_at` is when that review started: replies before it are already covered.
    pub fn open_review_followup(
        &self,
        review: &SlackReview,
        started_at: i64,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("open review follow-up", |conn| {
            open_followup_on(conn, review, &review.head, started_at, now)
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

    /// The owner stopped the review `thread`: the push its asker found is not reviewed either. A
    /// follow-up that a verdict opened goes on.
    pub fn stop_asked_followup(&self, thread: &str) -> Result<(), StorageError> {
        self.with("stop asked follow-up", |conn| {
            execute(
                conn,
                "UPDATE review_followups SET state = 'closed', reason = 'stopped', updated_at = ?
                 WHERE thread = ? AND state = 'open' AND reason = 'asked'",
                params![iso_string(now_ms()), thread],
            )?;
            Ok(())
        })
    }

    /// The review `thread` passed: the runs before it no longer count, even when the head moved since.
    pub fn restart_followup_count(&self, thread: &str) -> Result<(), StorageError> {
        self.with("restart follow-up count", |conn| {
            execute(
                conn,
                "UPDATE review_followups SET runs = 0 WHERE thread = ? AND state = 'open'",
                [thread],
            )?;
            Ok(())
        })
    }

    /// The review `thread` gave a verdict: its follow-up goes on like any other that a verdict opened.
    pub fn keep_asked_followup(&self, thread: &str) -> Result<(), StorageError> {
        self.with("keep asked follow-up", |conn| {
            execute(
                conn,
                "UPDATE review_followups SET reason = NULL WHERE thread = ? AND state = 'open'",
                [thread],
            )?;
            Ok(())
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
