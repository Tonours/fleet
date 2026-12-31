//! Slack posts, sending state, digest and watches.
use super::*;

impl Storage {
    /// Records a post Slack accepted; false when its `(kind, item, generation)`
    /// or `(channel, ts)` is already tracked.
    pub fn insert_slack_post(&self, post: &NewSlackPost) -> Result<bool, StorageError> {
        self.with("insert slack post", |conn| {
            transaction(conn, true, || {
                let inserted = execute(
                    conn,
                    "INSERT OR IGNORE INTO slack_posts (channel, ts, kind, item, thread, generation, posted_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    params![
                        post.channel,
                        post.ts,
                        post.kind,
                        post.item,
                        post.thread,
                        post.generation,
                        post.posted_at
                    ],
                )? == 1;
                execute(
                    conn,
                    "DELETE FROM slack_sending WHERE kind = ? AND item = ? AND generation = ?",
                    params![post.kind, post.item, post.generation],
                )?;
                Ok(inserted)
            })
        })
    }

    pub fn slack_notification_route(
        &self,
        item: &str,
    ) -> Result<Option<SlackNotificationRoute>, StorageError> {
        self.with("read notification route", |conn| query_one(conn,
            "SELECT channel, subject, root_ts, created_at FROM slack_notification_routes WHERE kind='event' AND item=? AND generation=''",
            params![item], |row| Ok(SlackNotificationRoute { channel: row.get(0)?, subject: row.get(1)?, root_ts: row.get(2)?, created_at: row.get(3)? })))
    }

    pub fn slack_notification_parent(
        &self,
        channel: &str,
        subject: &str,
        since: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read notification parent", |conn| query_value(conn,
            "SELECT p.ts FROM slack_notification_routes r JOIN slack_posts p ON p.kind=r.kind AND p.item=r.item AND p.generation=r.generation AND p.channel=r.channel WHERE r.channel=? AND r.subject=? AND r.root_ts IS NULL AND r.retired=0 AND r.created_at>=? ORDER BY r.created_at, p.ts LIMIT 1",
            params![channel, subject, since]))
    }

    pub fn retire_slack_notification_root(
        &self,
        channel: &str,
        root: &str,
    ) -> Result<(), StorageError> {
        self.with("retire notification root", |conn| {
            execute(conn, "UPDATE slack_notification_routes SET retired=1 WHERE channel=? AND root_ts IS NULL AND EXISTS (SELECT 1 FROM slack_posts p WHERE p.channel=? AND p.ts=? AND p.kind=slack_notification_routes.kind AND p.item=slack_notification_routes.item AND p.generation=slack_notification_routes.generation)",params![channel,channel,root])?;
            Ok(())
        })
    }

    pub fn slack_notification_root_pending(
        &self,
        channel: &str,
        subject: &str,
        since: &str,
    ) -> Result<bool, StorageError> {
        self.with("read pending notification root", |conn| exists(conn,
            "SELECT r.item FROM slack_notification_routes r JOIN slack_sending s ON s.kind=r.kind AND s.item=r.item AND s.generation=r.generation AND s.channel=r.channel WHERE r.channel=? AND r.subject=? AND r.root_ts IS NULL AND s.started_at>?",
            params![channel, subject, since]))
    }

    pub fn begin_slack_notification_sending(
        &self,
        item: &str,
        route: &SlackNotificationRoute,
    ) -> Result<(), StorageError> {
        self.with("claim notification route", |conn| transaction(conn, true, || {
            if exists(conn, "SELECT item FROM slack_sending WHERE kind='event' AND item=? AND generation=''", params![item])? { return Ok(()); }
            execute(conn, "INSERT INTO slack_notification_routes (kind,item,generation,channel,subject,root_ts,created_at) VALUES ('event',?,'',?,?,?,?) ON CONFLICT(kind,item,generation) DO UPDATE SET channel=excluded.channel,subject=excluded.subject,root_ts=excluded.root_ts,created_at=excluded.created_at", params![item,route.channel,route.subject,route.root_ts,route.created_at])?;
            execute(conn, "INSERT INTO slack_sending (kind,item,generation,channel,started_at) VALUES ('event',?,'',?,?)", params![item,route.channel,route.created_at])?;
            Ok(())
        }))
    }

    pub fn slack_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<Option<SlackSending>, StorageError> {
        self.with("read slack sending", |conn| {
            query_one(
                conn,
                "SELECT channel, started_at FROM slack_sending WHERE kind = ? AND item = ? AND generation = ?",
                params![kind, item, generation],
                |row| {
                    Ok(SlackSending {
                        channel: row.get(0)?,
                        started_at: row.get(1)?,
                    })
                },
            )
        })
    }

    /// Slack time of the post recorded last in `channel` (highest `rowid`, no date compared).
    pub fn last_slack_post_ts(&self, channel: &str) -> Result<Option<String>, StorageError> {
        self.with("read last slack post", |conn| {
            query_one(
                conn,
                "SELECT ts FROM slack_posts WHERE channel = ? ORDER BY rowid DESC LIMIT 1",
                params![channel],
                |row| row.get(0),
            )
        })
    }

    pub fn slack_sending_keys(&self) -> Result<Vec<(SlackKind, String, String)>, StorageError> {
        self.with("read slack sending keys", |conn| {
            let mut statement = conn.prepare_cached(
                "SELECT kind, item, generation FROM slack_sending ORDER BY started_at, item",
            )?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub fn begin_slack_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
        channel: &str,
        started_at: &str,
    ) -> Result<(), StorageError> {
        self.with("begin slack sending", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_sending (kind, item, generation, channel, started_at) VALUES (?, ?, ?, ?, ?)",
                params![kind, item, generation, channel, started_at],
            )?;
            Ok(())
        })
    }

    pub fn end_slack_sending(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<(), StorageError> {
        self.with("end slack sending", |conn| {
            execute(
                conn,
                "DELETE FROM slack_sending WHERE kind = ? AND item = ? AND generation = ?",
                params![kind, item, generation],
            )?;
            Ok(())
        })
    }

    pub fn slack_watch(&self) -> Result<Option<SlackWatch>, StorageError> {
        self.with("read slack watch", |conn| {
            query_one(
                conn,
                "SELECT channel, message_id, post_at FROM slack_watch WHERE id = 1",
                [],
                |row| {
                    Ok(SlackWatch {
                        channel: row.get(0)?,
                        message_id: row.get(1)?,
                        post_at: row.get(2)?,
                    })
                },
            )
        })
    }

    pub fn set_slack_watch(&self, watch: &SlackWatch) -> Result<(), StorageError> {
        self.with("set slack watch", |conn| {
            execute(
                conn,
                "INSERT OR REPLACE INTO slack_watch (id, channel, message_id, post_at) VALUES (1, ?, ?, ?)",
                params![watch.channel, watch.message_id, watch.post_at],
            )?;
            Ok(())
        })
    }

    pub fn clear_slack_watch(&self) -> Result<(), StorageError> {
        self.with("clear slack watch", |conn| {
            execute(conn, "DELETE FROM slack_watch WHERE id = 1", [])?;
            Ok(())
        })
    }

    pub fn slack_post(&self, channel: &str, ts: &str) -> Result<Option<SlackPost>, StorageError> {
        self.with("read slack post", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_posts WHERE channel = ? AND ts = ?",
                params![channel, ts],
                slack_post_row,
            )
        })
    }

    pub fn slack_post_of(
        &self,
        kind: SlackKind,
        item: &str,
        generation: &str,
    ) -> Result<Option<SlackPost>, StorageError> {
        self.with("read slack post of item", |conn| {
            query_one(
                conn,
                "SELECT * FROM slack_posts WHERE kind = ? AND item = ? AND generation = ?",
                params![kind, item, generation],
                slack_post_row,
            )
        })
    }

    /// The `(kind, item, generation)` of every tracked post.
    pub fn slack_post_keys(&self) -> Result<HashSet<(SlackKind, String, String)>, StorageError> {
        self.with("read slack post keys", |conn| {
            let mut statement =
                conn.prepare_cached("SELECT kind, item, generation FROM slack_posts")?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
        })
    }

    pub fn capture_digest(
        &self,
        kind: &str,
        item: &str,
        generation: &str,
        line: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("capture digest line", |conn| {
            execute(
                conn,
                "INSERT OR IGNORE INTO slack_digest (kind, item, generation, line, captured_at) VALUES (?, ?, ?, ?, ?)",
                params![kind, item, generation, line, at],
            )?;
            Ok(())
        })
    }

    pub fn digest_pending(&self) -> Result<Vec<DigestLine>, StorageError> {
        self.with("read pending digest lines", |conn| {
            query_all(
                conn,
                "SELECT kind, item, generation, line, captured_at FROM slack_digest WHERE posted_at IS NULL ORDER BY captured_at, rowid",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
        })
    }

    pub fn digest_posted_since(&self, at: &str) -> Result<bool, StorageError> {
        self.with("read digest posts", |conn| {
            exists(
                conn,
                "SELECT 1 FROM slack_digest WHERE posted_at >= ?",
                params![at],
            )
        })
    }

    pub(crate) fn mark_digest_lines(
        &self,
        lines: &[DigestLine],
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("record delivered digest", |c| {
            transaction(c, true, || {
                for (kind, item, generation, _, _) in lines {
                    execute(
                        c,
                        "UPDATE slack_digest SET posted_at=?
                     WHERE kind=? AND item=? AND generation=? AND posted_at IS NULL",
                        params![at, kind, item, generation],
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn mark_digest_posted(&self, captured_until: &str, at: &str) -> Result<(), StorageError> {
        self.with("mark digest lines posted", |conn| {
            execute(
                conn,
                "UPDATE slack_digest SET posted_at = ? WHERE posted_at IS NULL AND captured_at <= ?",
                params![at, captured_until],
            )?;
            Ok(())
        })
    }

    /// Posts still open, behind their `rev`, or with an update of unknown
    /// result, oldest first.
    pub fn slack_posts_to_check(&self) -> Result<Vec<SlackPost>, StorageError> {
        self.with("read slack posts to check", |conn| {
            query_all(
                conn,
                "SELECT * FROM slack_posts WHERE closed_at IS NULL OR rendered_rev < rev OR unsure_at IS NOT NULL ORDER BY posted_at, ts",
                [],
                slack_post_row,
            )
        })
    }

    /// Sets `mode` and bumps `rev` when `rev` is still `from_rev`; the new
    /// `rev`, or `None` when the post moved on.
    pub fn slack_set_mode(
        &self,
        channel: &str,
        ts: &str,
        from_rev: i64,
        mode: SlackMode,
    ) -> Result<Option<i64>, StorageError> {
        self.with("set slack mode", |conn| {
            query_value(
                conn,
                "UPDATE slack_posts SET mode = ?, rev = rev + 1 WHERE channel = ? AND ts = ? AND rev = ? AND closed_at IS NULL RETURNING rev",
                params![mode, channel, ts, from_rev],
            )
        })
    }

    /// An update at `rev` was confirmed, sent at `sent_at`: `rendered_rev`
    /// never goes back, `unsure_at` clears only when the update was sent over
    /// 60 s after it, and `closed_at` is kept once set.
    pub fn slack_mark_rendered(
        &self,
        channel: &str,
        ts: &str,
        rev: i64,
        sent_at: &str,
        closed_at: Option<&str>,
    ) -> Result<(), StorageError> {
        let settled = parse_ms(sent_at).map_or_else(String::new, |ms| iso_string(ms - 60_000));
        self.with("mark slack post rendered", |conn| {
            execute(
                conn,
                "UPDATE slack_posts SET rendered_rev = max(rendered_rev, ?), closed_at = coalesce(closed_at, ?), unsure_at = CASE WHEN unsure_at IS NOT NULL AND unsure_at < ? THEN NULL ELSE unsure_at END WHERE channel = ? AND ts = ?",
                params![rev, closed_at, settled, channel, ts],
            )?;
            Ok(())
        })
    }

    pub fn watched_repos(&self) -> Result<HashSet<String>, StorageError> {
        self.with("read watched repos", |conn| {
            let mut statement = conn.prepare_cached("SELECT repo FROM watched_repos")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<HashSet<String>>>()?)
        })
    }

    pub fn slack_say(&self, dedup_key: &str) -> Result<Option<SlackSayRecord>, StorageError> {
        self.with("read slack say", |conn| {
            query_one(
                conn,
                "SELECT dedup_key, channel, thread_ts, text_hash, attempt, floor_ts, ts, permalink, state, started_at, posted_at FROM slack_says WHERE dedup_key = ?",
                params![dedup_key],
                |row| {
                    Ok(SlackSayRecord {
                        dedup_key: row.get(0)?,
                        channel: row.get(1)?,
                        thread_ts: row.get(2)?,
                        text_hash: row.get(3)?,
                        attempt: row.get(4)?,
                        floor_ts: row.get(5)?,
                        ts: row.get(6)?,
                        permalink: row.get(7)?,
                        state: row.get(8)?,
                        started_at: row.get(9)?,
                        posted_at: row.get(10)?,
                    })
                },
            )
        })
    }

    pub fn begin_slack_say(&self, row: &NewSlackSay<'_>) -> Result<(), StorageError> {
        self.with("begin slack say", |conn| {
            execute(
                conn,
                "INSERT INTO slack_says (dedup_key, channel, thread_ts, text_hash, attempt, floor_ts, ts, permalink, state, started_at, posted_at) VALUES (?, ?, ?, ?, ?, ?, NULL, NULL, 'sending', ?, NULL) ON CONFLICT(dedup_key) DO UPDATE SET channel = excluded.channel, thread_ts = excluded.thread_ts, text_hash = excluded.text_hash, attempt = excluded.attempt, floor_ts = excluded.floor_ts, ts = NULL, permalink = NULL, state = 'sending', started_at = excluded.started_at, posted_at = NULL",
                params![
                    row.dedup_key,
                    row.channel,
                    row.thread_ts,
                    row.text_hash,
                    row.attempt,
                    row.floor_ts,
                    row.started_at
                ],
            )?;
            Ok(())
        })
    }

    pub fn record_slack_say_sent(
        &self,
        dedup_key: &str,
        channel: &str,
        ts: &str,
        posted_at: &str,
    ) -> Result<(), StorageError> {
        self.with("record slack say sent", |conn| {
            execute(
                conn,
                "UPDATE slack_says SET channel = ?, ts = ?, state = 'sent', posted_at = ? WHERE dedup_key = ?",
                params![channel, ts, posted_at, dedup_key],
            )?;
            Ok(())
        })
    }

    pub fn set_slack_say_permalink(
        &self,
        dedup_key: &str,
        permalink: &str,
    ) -> Result<(), StorageError> {
        self.with("set slack say permalink", |conn| {
            execute(
                conn,
                "UPDATE slack_says SET permalink = ? WHERE dedup_key = ?",
                params![permalink, dedup_key],
            )?;
            Ok(())
        })
    }

    pub fn delete_slack_say(&self, dedup_key: &str) -> Result<(), StorageError> {
        self.with("delete slack say", |conn| {
            execute(
                conn,
                "DELETE FROM slack_says WHERE dedup_key = ?",
                params![dedup_key],
            )?;
            Ok(())
        })
    }
}
