use super::*;

pub(super) const SESSION_REFERENCES: &str = r#"AND id NOT IN (SELECT session_id FROM threads WHERE session_id IS NOT NULL)
      AND id NOT IN (SELECT created_by FROM threads)
      AND id NOT IN (SELECT session_id FROM asks WHERE session_id IS NOT NULL)
      AND id NOT IN (SELECT answer_session_id FROM asks WHERE answer_session_id IS NOT NULL)
      AND id NOT IN (SELECT session_id FROM questions WHERE session_id IS NOT NULL)
      AND id NOT IN (SELECT session_id FROM proposals)
      AND id NOT IN (SELECT session_id FROM ticks WHERE session_id IS NOT NULL)
      AND id NOT IN (SELECT session_id FROM wakes WHERE session_id IS NOT NULL)
      AND id NOT IN (SELECT session_id FROM reviews WHERE session_id IS NOT NULL)
      AND id NOT IN (SELECT created_by FROM queued_starts WHERE state = 'queued')
      AND (workspace_id IS NULL OR rowid <> (SELECT rowid FROM sessions AS last WHERE last.workspace_id = sessions.workspace_id ORDER BY started_at DESC, rowid DESC LIMIT 1))"#;

/// Counts and final decisions from a thread-only retention transaction.
#[derive(Debug, Default)]
pub struct ThreadPruneCommit {
    pub removed: Vec<String>,
    pub retained: BTreeMap<String, String>,
    pub sessions: i64,
    pub retained_sessions: i64,
}

/// Deletes the rows that name a pruned thread, its `started` queued item
/// included; a `queued` item whose parent goes stays for the next queue pass
/// to cancel.
pub(super) fn delete_thread_rows(
    conn: &Connection,
    gone: &str,
    value: &dyn ToSql,
) -> Res<(i64, i64, i64)> {
    let run = |sql: &str| -> Res<i64> { Ok(execute(conn, sql, [value])? as i64) };
    orders::keep_owner_questions(conn, gone, value)?;
    // A work id can be reused after pruning. Preserve the final observation
    // of this launch before either retention path deletes the matching thread.
    let receipts = format!(
        "WITH removed AS (SELECT * FROM threads WHERE id IN ({gone}))
         INSERT INTO factory_learning(improvement,kind,body,recorded_at)
         SELECT i.id, 'receipt',json_object('state',t.state,'resolution',t.resolution,
                'prState',t.pr_state,'pr',t.pr_number,'prUrl',t.pr_url),?2
         FROM removed t JOIN factory_improvements i ON i.work=t.id
         JOIN factory_learning l ON l.improvement=i.id AND l.kind='launch'
         WHERE json_extract(l.body,'$.kind')='thread'
           AND json_extract(l.body,'$.id')=t.id
           AND json_extract(l.body,'$.createdAt')=t.created_at
           AND json_extract(l.body,'$.project')=t.project
           AND NOT EXISTS (SELECT 1 FROM factory_learning r WHERE r.improvement=i.id AND r.kind='receipt')"
    );
    execute(conn, &receipts, params![value, now()])?;
    // Both retention paths can remove source asks. General retention also
    // expires answered asks on live threads. Keep only the terminal status.
    execute(
        conn,
        "UPDATE proof_operations SET outcome='answered'
         WHERE actor='owner' AND action='correct' AND outcome='recorded'
           AND EXISTS (SELECT 1 FROM asks WHERE id=proof_operations.subject AND status='answered')",
        [],
    )?;
    let asks = run(&format!(
        "DELETE FROM asks WHERE id IN (SELECT ask FROM source_deliveries WHERE thread IN ({gone}))"
    ))?;
    for table in [
        "source_deliveries",
        "subscriptions",
        "watchdog_reports",
        "relays",
        "deferred_handovers",
        "ladder",
        "followups",
    ] {
        run(&format!("DELETE FROM {table} WHERE thread IN ({gone})"))?;
    }
    run(&format!(
        "DELETE FROM queued_starts WHERE state = 'started' AND thread IN ({gone})"
    ))?;
    // The record of an order outlives its thread, and only the row of a wake tells that
    // its agent got it.
    run(&format!(
        "INSERT INTO order_wakes (key, started_at)
         SELECT key, started_at FROM wakes
         WHERE thread IN ({gone}) AND started_at IS NOT NULL
           AND key IN (SELECT json_extract(body, '$.key') FROM factory_facts WHERE kind = 'wake')
         ON CONFLICT (key) DO NOTHING"
    ))?;
    let wakes = run(&format!("DELETE FROM wakes WHERE thread IN ({gone})"))?;
    let threads = run(&format!("DELETE FROM threads WHERE id IN ({gone})"))?;
    Ok((threads, wakes, asks))
}

fn protected(conn: &Connection, thread: &ThreadRecord) -> Res<Option<String>> {
    let reason: Option<String> = conn.query_row(r#"SELECT CASE
        WHEN ?4 IS NOT NULL THEN 'decider owns the thread'
        WHEN EXISTS (SELECT 1 FROM sessions WHERE ended_at IS NULL AND (thread = ?1 OR id = ?5)) THEN 'open session row'
        WHEN EXISTS (SELECT 1 FROM sessions WHERE ended_at IS NULL AND chain = 'decider') THEN 'a decider run is open'
        WHEN EXISTS (SELECT 1 FROM wakes WHERE thread = ?1 AND started_at IS NULL) THEN 'pending wake'
        WHEN EXISTS (SELECT 1 FROM questions WHERE from_thread = ?1 AND status = 'open') THEN 'open question'
        WHEN EXISTS (SELECT 1 FROM asks WHERE status = 'open' AND (from_agent = 'thread:' || ?1 OR to_agent = 'thread:' || ?1)) THEN 'open thread ask'
        WHEN EXISTS (SELECT 1 FROM source_deliveries d LEFT JOIN asks a ON a.id = d.ask LEFT JOIN source_events e ON e.id = d.event WHERE d.thread = ?1 AND (a.id IS NULL OR a.status = 'open' OR e.state NOT IN ('done', 'failed', 'interrupted'))) THEN 'pending source delivery'
        WHEN EXISTS (SELECT 1 FROM source_deliveries d JOIN source_deliveries other ON other.ask = d.ask WHERE d.thread = ?1 AND other.thread <> ?1) THEN 'shared source ask'
        WHEN EXISTS (SELECT 1 FROM owner_events WHERE closed_at IS NULL AND (thread = ?1 OR subject = ?1)) THEN 'open owner event'
        WHEN EXISTS (SELECT 1 FROM slack_reviews WHERE thread = ?1 AND reaction = 'pending') THEN 'pending Slack review'
        WHEN EXISTS (SELECT 1 FROM slack_reviews r WHERE r.thread = ?1 AND r.channel = '' AND r.reaction = 'unavailable' AND json_valid(r.result) AND json_extract(r.result, '$.verdict') IN ('failed', 'inconclusive') AND NOT EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'review' AND p.item = r.thread AND p.generation = 'diagnostic')) THEN 'undelivered local review diagnostic'
        WHEN EXISTS (SELECT 1 FROM review_followups WHERE thread = ?1 AND state = 'open') THEN 'open review follow-up'
        WHEN EXISTS (SELECT 1 FROM slack_posts WHERE closed_at IS NULL AND (thread = ?1 OR item = ?1)) THEN 'open Slack post'
        WHEN EXISTS (SELECT 1 FROM slack_sending WHERE item = ?1 OR item IN (SELECT id FROM owner_events WHERE thread = ?1 OR subject = ?1)) THEN 'Slack delivery in progress'
        WHEN EXISTS (WITH RECURSIVE owned(id) AS (
            SELECT thread FROM tickets WHERE state NOT IN ('done', 'skipped', 'failed') AND thread IS NOT NULL
            UNION SELECT t.id FROM threads t JOIN owned p ON t.parent = p.id
        ) SELECT 1 FROM owned WHERE id = ?1) THEN 'open Linear ticket'
        WHEN EXISTS (SELECT 1 FROM tickets WHERE state NOT IN ('done', 'skipped', 'failed') AND lower(identifier) = ?2 AND starting_at IS NOT NULL AND ?3 >= starting_at) THEN 'Linear adoption candidate'
        ELSE NULL END"#, params![thread.id, thread.slug, thread.created_at, thread.decider_at, thread.session_id], |r| r.get(0))?;
    Ok(reason)
}

impl Storage {
    pub fn thread_prune_page(
        &self,
        after: &str,
        limit: i64,
    ) -> Result<(Vec<ThreadRecord>, i64), StorageError> {
        self.with("read thread prune candidates", |conn| {
            let total = conn.query_row(
                "SELECT count(*) FROM threads WHERE state = 'resolved' AND id > ?",
                [after],
                |r| r.get(0),
            )?;
            let rows = query_all(
                conn,
                "SELECT * FROM threads WHERE state = 'resolved' AND id > ? ORDER BY id LIMIT ?",
                params![after, limit],
                thread_row,
            )?;
            Ok((rows, total))
        })
    }

    /// Full snapshots and live references are checked together after asynchronous Git reads.
    pub fn prune_threads(
        &self,
        snapshots: &[ThreadRecord],
        allowed: &HashSet<String>,
        cutoff: i64,
        dry_run: bool,
    ) -> Result<ThreadPruneCommit, StorageError> {
        self.with("prune threads", |conn| transaction(conn, !dry_run, || {
            let mut result = ThreadPruneCommit::default();
            let mut gone = HashSet::new();
            for snapshot in snapshots.iter().filter(|t| allowed.contains(&t.id)) {
                let current = query_one(conn, "SELECT * FROM threads WHERE id = ?", [&snapshot.id], thread_row)?;
                let reason = match current {
                    Some(ref t) if t == snapshot && t.state == ThreadState::Resolved => {
                        if t.resolved_at.as_deref().and_then(parse_ms).is_none_or(|at| at >= cutoff) {
                            Some("resolution is too recent or unknown".into())
                        } else { protected(conn, t)? }
                    },
                    _ => Some("thread changed during inspection".into()),
                };
                if let Some(reason) = reason { result.retained.insert(snapshot.id.clone(), reason); }
                else { gone.insert(snapshot.id.clone()); }
            }
            // Retain every ancestor of a surviving child, including children outside the batch.
            let families: Vec<(String, String)> = query_all(conn, "SELECT id, parent FROM threads WHERE parent IS NOT NULL", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            loop {
                let blocked: Vec<String> = families.iter().filter(|(id, parent)| gone.contains(parent) && !gone.contains(id)).map(|(_, parent)| parent.clone()).collect();
                if blocked.is_empty() { break; }
                for id in blocked { gone.remove(&id); result.retained.insert(id, "surviving child thread".into()); }
            }
            result.removed = gone.into_iter().collect();
            result.removed.sort();
            let ids = json_text(&result.removed)?;
            let selection = "SELECT value FROM json_each(?1)";
            let session_selection = format!("thread IN ({selection}) AND ended_at IS NOT NULL");
            let total: i64 = conn.query_row(&format!("SELECT count(*) FROM sessions WHERE thread IN ({selection})"), [&ids], |r| r.get(0))?;
            // Model the post-delete reference set for dry-run too, without temporarily mutating rows.
            let remaining = "WITH threads AS (SELECT * FROM main.threads WHERE id NOT IN (SELECT value FROM json_each(?1))), wakes AS (SELECT * FROM main.wakes WHERE thread NOT IN (SELECT value FROM json_each(?1))), asks AS (SELECT * FROM main.asks WHERE id NOT IN (SELECT ask FROM main.source_deliveries WHERE thread IN (SELECT value FROM json_each(?1))))";
            let session_guard = format!("{session_selection} {SESSION_REFERENCES} AND id NOT IN (SELECT session_id FROM ahead_jobs WHERE session_id IS NOT NULL)");
            result.sessions = conn.query_row(&format!("{remaining} SELECT count(*) FROM sessions WHERE {session_guard}"), [&ids], |r| r.get(0))?;
            result.retained_sessions = total - result.sessions;
            if !dry_run {
                // Capture the exact eligible session ids before deleting thread-owned references.
                let session_ids: Vec<String> = query_all(conn, &format!("{remaining} SELECT id FROM sessions WHERE {session_guard}"), [&ids], |r| r.get(0))?;
                delete_thread_rows(conn, selection, &ids)?;
                execute(conn, "DELETE FROM sessions WHERE id IN (SELECT value FROM json_each(?))", [json_text(&session_ids)?])?;
            }
            Ok(result)
        }))
    }
}
