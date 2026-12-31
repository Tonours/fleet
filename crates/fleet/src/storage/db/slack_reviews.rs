//! Slack inbox rows and reviews.
use super::*;

/// The messages of the review, the request and its parent too, may show a verdict that no
/// longer stands.
pub(super) fn reset_statuses(conn: &Connection, thread: &str) -> Res<()> {
    execute(
        conn,
        "INSERT OR IGNORE INTO slack_review_sources(thread,channel,ts,eyes_done,reset_status)
         SELECT thread, channel, ts, 1, 1 FROM (
             SELECT thread, channel, request_ts AS ts FROM slack_reviews WHERE thread = ?1
             UNION
             SELECT thread, channel, root_ts AS ts FROM slack_reviews WHERE thread = ?1
         ) WHERE channel <> '' AND ts GLOB '[0-9]*'",
        [thread],
    )?;
    execute(
        conn,
        "UPDATE slack_review_sources SET reset_status = 1 WHERE thread = ?",
        [thread],
    )?;
    Ok(())
}

impl Storage {
    /// An update whose result is unknown (a timeout) may still land.
    pub fn slack_set_unsure(&self, channel: &str, ts: &str, at: &str) -> Result<(), StorageError> {
        self.with("set slack post unsure", |conn| {
            execute(
                conn,
                "UPDATE slack_posts SET unsure_at = ? WHERE channel = ? AND ts = ?",
                params![at, channel, ts],
            )?;
            Ok(())
        })
    }

    /// Queues an owner message; false when it was already received.
    pub fn insert_slack_inbox(&self, row: &SlackInboxRow) -> Result<bool, StorageError> {
        self.with("insert slack inbox", |conn| {
            Ok(execute(
                conn,
                "INSERT OR IGNORE INTO slack_inbox (channel, ts, thread_ts, kind, target, text, state, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    row.channel,
                    row.ts,
                    row.thread_ts,
                    row.kind,
                    row.target,
                    row.text,
                    row.state,
                    row.created_at
                ],
            )? == 1)
        })
    }

    pub fn insert_slack_review(&self, row: &SlackReview) -> Result<(), StorageError> {
        self.with("insert slack review", |conn| {
            transaction(conn, false, || insert_slack_review_on(conn, row, false))
        })
    }

    pub fn set_slack_review_receipt(&self, id: &str, receipt: &str) -> Result<(), StorageError> {
        self.with("record watcher receipt", |conn| {
            execute(conn, "UPDATE slack_reviews SET receipt = ? WHERE thread = ? AND executor = 'watcher' AND receipt IS NULL", params![receipt,id])?;
            Ok(())
        })
    }

    /// The last lifecycle evidence of a watcher review: `(key, at)`.
    pub fn slack_review_evidence(
        &self,
        id: &str,
    ) -> Result<Option<(String, String)>, StorageError> {
        self.with("read watcher review evidence", |conn| {
            query_one(
                conn,
                "SELECT evidence_key, evidence_at FROM slack_reviews WHERE thread = ? AND evidence_key IS NOT NULL AND evidence_at IS NOT NULL",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
    }

    pub fn set_slack_review_evidence(
        &self,
        id: &str,
        key: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("record watcher review evidence", |conn| {
            execute(
                conn,
                "UPDATE slack_reviews SET evidence_key = ?, evidence_at = ? WHERE thread = ? AND executor = 'watcher'",
                params![key, at, id],
            )?;
            Ok(())
        })
    }

    /// The review a new one would duplicate: at the same head or, for a review the owner
    /// `asked` for, one at an older head whose discussion is still open: it restarts on the
    /// current one, and a new discussion of that PR would be refused.
    pub fn pending_slack_review_for(
        &self,
        repo: &str,
        number: i64,
        head: &str,
        reviewer: &str,
        asked: bool,
    ) -> Result<Option<SlackReview>, StorageError> {
        self.with("read active slack review", |conn| {
            query_one(conn, "SELECT * FROM slack_reviews WHERE lower(repo) = lower(?1) AND number = ?2 AND (head = ?3 OR (?5 AND result IS NULL AND EXISTS (SELECT 1 FROM threads t WHERE t.id = slack_reviews.thread AND t.state <> 'resolved'))) AND lower(reviewer) = lower(?4) AND reaction = 'pending' AND executor = 'thread' ORDER BY head = ?3 DESC, created_at LIMIT 1", params![repo,number,head,reviewer,asked], slack_review_row)
        })
    }

    pub fn slack_review(&self, thread: &str) -> Result<Option<SlackReview>, StorageError> {
        self.with("read slack review", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_reviews WHERE thread = ?",
                params![thread],
                slack_review_row,
            )
        })
    }

    pub fn pending_slack_reviews(&self) -> Result<Vec<SlackReview>, StorageError> {
        self.with("read pending slack reviews", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_reviews WHERE reaction = 'pending' ORDER BY created_at,thread",
                [],
                slack_review_row,
            )
        })
    }

    /// Settled local reviews whose definitive-failure diagnostic alert has not been delivered yet
    /// (for example because Slack had no token when the review finished).
    pub fn undelivered_local_review_diagnostics(&self) -> Result<Vec<String>, StorageError> {
        self.with("read undelivered local review diagnostics", |conn| {
            query_all(
                conn,
                "SELECT r.thread FROM slack_reviews r
                 WHERE r.channel = '' AND r.reaction = 'unavailable'
                 AND json_valid(r.result)
                 AND json_extract(r.result, '$.verdict') IN ('failed', 'inconclusive')
                 AND NOT EXISTS (
                     SELECT 1 FROM slack_posts p
                     WHERE p.kind = 'review' AND p.item = r.thread AND p.generation = 'diagnostic'
                 )
                 ORDER BY r.created_at, r.thread",
                [],
                |row| row.get(0),
            )
        })
    }

    pub fn recent_slack_reviews(
        &self,
        since: &str,
        limit: i64,
    ) -> Result<Page<SlackReviewStatus>, StorageError> {
        self.recent_slack_reviews_in_orgs(since, limit, &[])
    }

    pub(crate) fn recent_slack_reviews_in_orgs(
        &self,
        since: &str,
        limit: i64,
        orgs: &[String],
    ) -> Result<Page<SlackReviewStatus>, StorageError> {
        self.with("read recent slack reviews", |conn| {
            let rows = query_all(
                conn,
                &format!("SELECT r.*, p.item IS NOT NULL AS posted_to_slack, {REVIEW_THREAD_STATE} AS thread_state, count(*) OVER () AS total FROM slack_reviews r LEFT JOIN slack_posts p ON p.kind='review' AND p.item=r.thread AND p.generation='' LEFT JOIN threads t ON t.id=r.thread WHERE (r.reaction='pending' OR r.reacted_at>=?1)
                 AND (?3='[]' OR substr(r.repo,1,instr(r.repo,'/')-1) COLLATE NOCASE IN (SELECT value FROM json_each(?3))) ORDER BY (r.reaction='pending') DESC, coalesce(r.reacted_at,r.created_at) DESC, r.thread LIMIT ?2"),
                params![since, limit.clamp(1, 100),serde_json::json!(orgs).to_string()],
                |row| Ok((SlackReviewStatus {
                    review: slack_review_row(row)?,
                    posted_to_slack: row.get("posted_to_slack")?,
                    thread_state: row.get("thread_state")?,
                }, row.get::<_, i64>("total")?)),
            )?;
            Ok(Page {
                total: rows.first().map_or(0, |(_, total)| *total),
                items: rows.into_iter().map(|(row, _)| row).collect(),
            })
        })
    }

    pub fn begin_slack_review_verification(
        &self,
        thread: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("begin slack review verification", |conn| {
            execute(conn, "UPDATE slack_reviews SET verify_started_at = coalesce(verify_started_at, ?) WHERE thread = ?", params![at,thread])?;
            Ok(())
        })
    }

    /// The verdict is settled: a later outage waits its full delay again.
    pub fn end_slack_review_verification(&self, thread: &str) -> Result<(), StorageError> {
        self.with("end slack review verification", |conn| {
            execute(
                conn,
                "UPDATE slack_reviews SET verify_started_at = NULL WHERE thread = ? AND verify_started_at IS NOT NULL",
                [thread],
            )?;
            Ok(())
        })
    }

    /// Refused while another attempt is due: the owner asked again since this was read.
    pub fn set_slack_review_result(&self, thread: &str, result: &str) -> Result<(), StorageError> {
        self.with("set slack review result", |conn| {
            execute(
                conn,
                "UPDATE slack_reviews SET result = ?1 WHERE thread = ?2 AND result IS NULL AND NOT EXISTS (SELECT 1 FROM slack_review_retries WHERE thread = ?2 AND due_at IS NOT NULL)",
                params![result, thread],
            )?;
            Ok(())
        })
    }

    /// Replaces a result whose reply has not left. A changed verdict cleans the
    /// attached messages again: an interrupted delivery may have reacted there.
    pub fn update_unposted_slack_review_result(
        &self,
        thread: &str,
        result: &str,
    ) -> Result<bool, StorageError> {
        self.revise_unposted_slack_review(thread, Some(result))
    }

    /// Forgets a result GitHub no longer holds, as long as its reply has not left.
    pub fn withdraw_unposted_slack_review_result(
        &self,
        thread: &str,
    ) -> Result<bool, StorageError> {
        self.revise_unposted_slack_review(thread, None)
    }

    fn revise_unposted_slack_review(
        &self,
        thread: &str,
        result: Option<&str>,
    ) -> Result<bool, StorageError> {
        let verdict = |text: &str| {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|result| result["verdict"].as_str().map(str::to_string))
        };
        self.with("refresh unposted slack review", |conn| {
            transaction(conn, true, || {
                let before: Option<String> = query_one(
                    conn,
                    "SELECT result FROM slack_reviews WHERE thread = ?",
                    [thread],
                    |row| row.get(0),
                )?
                .flatten();
                if execute(conn, "UPDATE slack_reviews SET result = ? WHERE thread = ? AND NOT EXISTS (SELECT 1 FROM slack_posts WHERE kind='review' AND item=? AND generation='') AND NOT EXISTS (SELECT 1 FROM slack_sending WHERE kind='review' AND item=? AND generation='') AND (? IS NULL OR NOT EXISTS (SELECT 1 FROM slack_review_retries WHERE thread=? AND due_at IS NOT NULL))", params![result,thread,thread,thread,result,thread])? != 1 {
                    return Ok(false);
                }
                if before.is_some_and(|before| verdict(&before) != result.and_then(verdict)) {
                    reset_statuses(conn, thread)?;
                }
                Ok(true)
            })
        })
    }

    pub fn attach_slack_review_source(
        &self,
        thread: &str,
        channel: &str,
        ts: &str,
    ) -> Result<bool, StorageError> {
        self.with("attach slack review source", |conn| {
            transaction(conn, false, || {
                let added = execute(conn, "INSERT OR REPLACE INTO slack_review_sources(thread,channel,ts,reset_status) SELECT ?1,?2,?3,1 FROM slack_reviews WHERE thread=?1 AND reaction='pending' AND (SELECT count(*) FROM slack_review_sources WHERE thread=?1)<64 AND NOT EXISTS(SELECT 1 FROM slack_review_sources WHERE thread=?1 AND channel=?2 AND ts=?3)", params![thread,channel,ts])? == 1;
                if added {
                    execute(conn, "DELETE FROM slack_review_sources WHERE thread<>?1 AND channel=?2 AND ts=?3 AND thread IN (SELECT o.thread FROM slack_reviews o JOIN slack_reviews r ON lower(o.repo)=lower(r.repo) AND o.number=r.number WHERE r.thread=?1)", params![thread,channel,ts])?;
                }
                Ok(added)
            })
        })
    }

    pub fn slack_review_sources(
        &self,
        thread: &str,
    ) -> Result<Vec<SlackReviewSource>, StorageError> {
        self.with("read slack review sources", |conn| query_all(conn, "SELECT id,channel,ts,eyes_done,reset_status FROM slack_review_sources WHERE thread=? ORDER BY id", [thread], |r| Ok(SlackReviewSource { id: r.get(0)?, channel: r.get(1)?, ts: r.get(2)?, eyes_done: r.get(3)?, reset_status: r.get(4)? })))
    }

    /// The reviews a message currently carries, oldest first: the latest review of
    /// each PR among those it anchors (request or root) or follows as a source.
    pub fn slack_message_reviews(
        &self,
        channel: &str,
        ts: &str,
    ) -> Result<Vec<SlackReview>, StorageError> {
        self.with("read slack message reviews", |conn| {
            let all = query_all(
                conn,
                "SELECT r.* FROM slack_reviews r WHERE (r.channel=?1 AND ?2 IN (r.request_ts, r.root_ts)) OR EXISTS (SELECT 1 FROM slack_review_sources s WHERE s.thread=r.thread AND s.channel=?1 AND s.ts=?2) ORDER BY r.created_at, r.rowid",
                params![channel, ts],
                slack_review_row,
            )?;
            let mut latest: Vec<SlackReview> = Vec::new();
            for review in all {
                latest.retain(|kept| {
                    kept.number != review.number || !kept.repo.eq_ignore_ascii_case(&review.repo)
                });
                latest.push(review);
            }
            Ok(latest)
        })
    }

    pub fn mark_slack_review_source_eyes(&self, id: i64) -> Result<(), StorageError> {
        self.with("mark slack review source eyes", |conn| {
            execute(
                conn,
                "UPDATE slack_review_sources SET eyes_done=1 WHERE id=?",
                [id],
            )?;
            Ok(())
        })
    }

    pub fn mark_slack_review_source_reset(&self, id: i64) -> Result<(), StorageError> {
        self.with("mark slack review source reset", |conn| {
            execute(
                conn,
                "UPDATE slack_review_sources SET reset_status=0 WHERE id=?",
                [id],
            )?;
            Ok(())
        })
    }

    pub fn finish_slack_review_reaction(
        &self,
        thread: &str,
        unavailable: bool,
        at: &str,
        max_id: i64,
    ) -> Result<bool, StorageError> {
        self.with("finish slack review reaction", |conn| {
            Ok(execute(conn, "UPDATE slack_reviews SET reaction=?, reacted_at=? WHERE thread=? AND reaction='pending' AND NOT EXISTS(SELECT 1 FROM slack_review_sources WHERE thread=? AND id>?) AND NOT EXISTS(SELECT 1 FROM slack_review_retries WHERE thread=? AND due_at IS NOT NULL)", params![if unavailable { "unavailable" } else { "done" },at,thread,thread,max_id,thread])? == 1)
        })
    }

    pub fn slack_inbox(
        &self,
        channel: &str,
        ts: &str,
    ) -> Result<Option<SlackInboxRow>, StorageError> {
        self.with("read slack inbox", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_inbox WHERE channel = ? AND ts = ?",
                params![channel, ts],
                slack_inbox_row,
            )
        })
    }

    /// The timestamp of the newest owner DM message stored, in any state.
    pub fn slack_inbox_latest_dm(&self) -> Result<Option<String>, StorageError> {
        self.with("read slack inbox latest", |conn| {
            query_one(
                conn,
                "SELECT ts FROM slack_inbox WHERE channel LIKE 'D%' ORDER BY CAST(ts AS REAL) DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
        })
    }

    /// Whether the owner wrote the chief a message in this thread: its root or
    /// a reply, queued as `chief` or `mention`.
    pub fn slack_owner_thread(&self, channel: &str, root: &str) -> Result<bool, StorageError> {
        self.with("read slack owner thread", |conn| {
            query_one(
                conn,
                "SELECT 1 FROM slack_inbox WHERE channel = ? AND kind IN ('chief', 'mention') AND (ts = ? OR thread_ts = ?) LIMIT 1",
                params![channel, root, root],
                |row| row.get::<_, i64>(0),
            )
            .map(|row| row.is_some())
        })
    }

    /// Whether the owner wrote the chief directly in a DM Slack thread (`D...`,
    /// queued as `chief` with no channel-context inspection `target`),
    /// excluding public/group channel threads, `@fleet` mentions, and
    /// viewed-channel inspections.
    pub fn slack_owner_direct_thread(
        &self,
        channel: &str,
        root: &str,
    ) -> Result<bool, StorageError> {
        if !channel.starts_with('D') {
            return Ok(false);
        }
        self.with("read slack owner direct thread", |conn| {
            let has_direct = query_one(
                conn,
                "SELECT 1 FROM slack_inbox WHERE channel = ? AND kind = 'chief' AND target IS NULL AND (ts = ? OR thread_ts = ?) LIMIT 1",
                params![channel, root, root],
                |row| row.get::<_, i64>(0),
            )?
            .is_some();
            if !has_direct {
                return Ok(false);
            }
            let has_channel_context = query_one(
                conn,
                "SELECT 1 FROM slack_inbox WHERE channel = ? AND (kind = 'mention' OR (kind = 'chief' AND target IS NOT NULL)) AND (ts = ? OR thread_ts = ?) LIMIT 1",
                params![channel, root, root],
                |row| row.get::<_, i64>(0),
            )?
            .is_some();
            Ok(!has_channel_context)
        })
    }

    pub fn slack_thread_viewed(
        &self,
        channel: &str,
        root: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read slack thread view", |conn| {
            query_one(
                conn,
                "SELECT target FROM slack_inbox WHERE channel = ? AND kind = 'chief' AND target IS NOT NULL AND (ts = ? OR thread_ts = ?) ORDER BY ts DESC LIMIT 1",
                params![channel, root, root],
                |row| row.get(0),
            )
        })
    }

    /// Rows to handle (queued or running), oldest message first.
    pub fn slack_inbox_pending(&self) -> Result<Vec<SlackInboxRow>, StorageError> {
        self.with("read slack inbox pending", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_inbox WHERE state IN ('queued', 'running') ORDER BY ts, channel",
                [],
                slack_inbox_row,
            )
        })
    }

    /// The oldest queued message for the chief.
    pub fn next_chief_inbox(&self) -> Result<Option<SlackInboxRow>, StorageError> {
        self.with("read next chief inbox", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_inbox WHERE kind IN ('chief', 'mention') AND state = 'queued' ORDER BY ts, channel LIMIT 1",
                [],
                slack_inbox_row,
            )
        })
    }

    pub fn set_slack_inbox_state(
        &self,
        channel: &str,
        ts: &str,
        state: SlackInboxState,
    ) -> Result<(), StorageError> {
        self.with("set slack inbox state", |conn| {
            execute(
                conn,
                "UPDATE slack_inbox SET state = ? WHERE channel = ? AND ts = ?",
                params![state, channel, ts],
            )?;
            Ok(())
        })
    }
}
