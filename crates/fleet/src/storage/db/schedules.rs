//! Bounded, per-definition history. An exchange's session start predates the tick.
use super::*;
use crate::schedule::Run;

impl Storage {
    pub fn schedule_ticks(
        &self,
        agent: &str,
        trigger: &str,
        limit: usize,
    ) -> Result<Vec<Run>, StorageError> {
        self.with("read schedule history", |conn| {
            let sql = "WITH candidates(id) AS (
                SELECT id FROM (SELECT id FROM ticks WHERE agent=?1 AND trigger=?2
                                ORDER BY admitted_at DESC, rowid DESC LIMIT ?3)
                UNION
                SELECT id FROM (SELECT id FROM ticks WHERE agent=?1 AND trigger=?2 AND ended_at IS NOT NULL
                                ORDER BY ended_at DESC, rowid DESC LIMIT ?3)
                UNION
                SELECT t.id FROM ticks t WHERE t.agent=?1 AND t.trigger=?2 AND t.outcome IS NULL
                   AND EXISTS (SELECT 1 FROM sessions a WHERE a.chain=t.id AND a.agent=t.agent AND a.kind='one-shot')
            ), shots(tick, session) AS (
                SELECT t.id, s.id FROM candidates c JOIN ticks t ON t.id=c.id
                JOIN sessions s ON s.chain=t.id AND s.agent=t.agent AND s.kind='one-shot'
            ), executions(tick, session) AS (
                SELECT tick, session FROM shots
                UNION
                SELECT t.id, t.session_id FROM candidates c JOIN ticks t ON t.id=c.id
                WHERE t.outcome IS NOT NULL OR t.session_id IS NOT NULL OR NOT EXISTS
                    (SELECT 1 FROM shots s WHERE s.tick=t.id)
            ), attempts AS (
                SELECT t.*, t.rowid AS insertion_order, e.session,
                    s.kind AS session_kind, s.started_at AS session_start, s.ended_at AS session_end,
                    s.outcome AS session_outcome, s.exit_code AS code
                FROM executions e JOIN ticks t ON t.id=e.tick LEFT JOIN sessions s ON s.id=e.session
            )
            SELECT * FROM attempts ORDER BY
                coalesce(?3 > 1 AND session_kind='one-shot' AND session_end IS NULL AND outcome IS NULL, 0) DESC,
                CASE WHEN session_kind='one-shot' THEN session_start ELSE coalesce(ended_at, admitted_at) END DESC,
                insertion_order DESC, session DESC LIMIT ?3";
            let mut runs = query_all(conn, sql, params![agent, trigger, limit as i64], |row| {
                let tick = tick_row(row)?;
                let session: Option<String> = row.get("session")?;
                let one_shot = row.get::<_, Option<String>>("session_kind")?.as_deref() == Some("one-shot");
                let (mut state, mut ended, mut started, mut exit) =
                    (tick.outcome.map(|o| o.to_string()), tick.ended_at, None, None);
                if one_shot {
                    started = row.get("session_start")?;
                    ended = row.get("session_end")?;
                    exit = row.get("code")?;
                    if tick.session_id != session || state.is_none() {
                        state = Some(match row.get::<_, Option<String>>("session_outcome")?.as_deref() {
                            Some("daemon-stopped" | "crashed") => "interrupted".into(),
                            Some(outcome) => outcome.into(),
                            None if ended.is_some() => "ended".into(),
                            None => "running".into(),
                        });
                    }
                }
                Ok(Run {
                    id: if one_shot { session.clone().unwrap_or(tick.tick.id) } else { tick.tick.id },
                    state: state.unwrap_or_else(|| "admitted".into()),
                    at: if one_shot { tick.tick.admitted_at.clone() } else { ended.clone().unwrap_or_else(|| tick.tick.admitted_at.clone()) }, admitted: Some(tick.tick.admitted_at),
                    started, ended, session: session.or(tick.session_id), exit, ..Default::default()
                }.with_duration())
            })?;
            runs.sort_by(|a,b| b.started.as_ref().unwrap_or(&b.at).cmp(a.started.as_ref().unwrap_or(&a.at)));
            Ok(runs)
        })
    }

    pub fn schedule_recaps(&self, limit: usize) -> Result<Vec<Run>, StorageError> {
        self.with("read recap history", |conn| {
            query_all(conn, "SELECT e.id, e.created_at, substr(json_extract(e.body, '$.text'), 1, 200) AS summary,
                       EXISTS (SELECT 1 FROM slack_posts p WHERE p.kind = 'event' AND p.item = e.id) AS delivered
                       FROM owner_events e WHERE e.kind = 'report' AND e.subject GLOB 'pr-recap:*'
                       ORDER BY e.created_at DESC, e.rowid DESC LIMIT ?1", params![limit as i64], |row| {
                Ok(Run {
                    id: row.get("id")?, at: row.get("created_at")?,
                    state: if row.get::<_,bool>("delivered")? { "delivered" } else { "generated" }.into(),
                    summary: row.get("summary")?, ..Default::default()
                })
            })
        })
    }
}
