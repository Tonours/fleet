//! Bounded desktop queries. The caller holds a read_snapshot across projections.
use super::*;
use serde_json::json;

pub(crate) struct JournalWindow {
    pub newest: i64,
    pub floor: Option<i64>,
    pub events: Vec<JournalEvent>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryKey {
    pub epoch: String,
    pub at: String,
    pub id: String,
}

impl Storage {
    pub(crate) fn journal_witness(&self, seq: i64) -> Result<Option<String>, StorageError> {
        self.with("read journal witness", |conn| {
            let row = conn
                .query_row(
                    "SELECT json_array(at,kind,thread,subject,text) FROM journal WHERE seq=?1",
                    [seq],
                    |r| r.get::<_, String>(0),
                )
                .optional()?;
            Ok(row.as_deref().map(crate::json::sha256_hex))
        })
    }

    pub(crate) fn journal_window(
        &self,
        before: Option<i64>,
        after: Option<i64>,
        limit: i64,
    ) -> Result<JournalWindow, StorageError> {
        self.with("read desktop window", |conn| {
            let (newest, floor) = conn.query_row(
                "SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name='journal'),0),
                        min(seq) FROM journal",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let order = if after.is_some() { "ASC" } else { "DESC" };
            let sql = format!(
                "SELECT j.seq,j.at,j.kind,j.thread,j.subject,j.text,t.slug,t.project
                FROM journal j LEFT JOIN threads t ON t.id=j.thread
                WHERE j.seq>?1 AND j.seq<?2 ORDER BY j.seq {order} LIMIT ?3"
            );
            let mut events = query_all(
                conn,
                &sql,
                params![after.unwrap_or(0), before.unwrap_or(i64::MAX), limit],
                journal::event_row,
            )?;
            if after.is_none() {
                events.reverse();
            }
            Ok(JournalWindow {
                newest,
                floor,
                events,
            })
        })
    }

    pub(crate) fn review_history(
        &self,
        before: Option<&HistoryKey>,
        limit: i64,
    ) -> Result<(i64, Vec<Value>), StorageError> {
        self.with("read desktop reviews",|conn|{
            let count=conn.query_row("SELECT (SELECT count(*) FROM reviews)+(SELECT count(*) FROM slack_reviews WHERE own=0)",[],|r|r.get(0))?;
            // Native conclusions are local. Only a settled Slack result can prove approval.
            let sql = "
                WITH history AS (
                  SELECT 'native:'||id AS key,repo,number,head,seen_at AS at,state,attempts + (state IN ('running','reviewed')) AS attempts,substr(note,1,240) AS note,verdict,
                         0 AS posted,0 AS settled,NULL AS delivery,0 AS verifying
                    FROM reviews
                  UNION ALL
                  SELECT 'request:'||r.thread,r.repo,r.number,r.head,r.created_at,t.state,NULL,NULL,
                         CASE WHEN json_valid(r.result) THEN json_extract(r.result,'$.verdict') END,
                         p.item IS NOT NULL, p.item IS NOT NULL OR r.reaction!='pending',
                         CASE WHEN r.channel='' THEN NULL ELSE r.reaction END,r.result IS NOT NULL
                    FROM slack_reviews r LEFT JOIN threads t ON t.id=r.thread
                    LEFT JOIN slack_posts p ON p.kind='review' AND p.item=r.thread AND p.generation=''
                   WHERE r.own=0
                )
                SELECT * FROM history WHERE ?1 IS NULL OR (at,key)<(?1,?2)
                ORDER BY at DESC,key DESC LIMIT ?3";
            let rows=query_all(conn,sql,
                params![before.map(|k|&k.at),before.map(|k|&k.id),limit], history_row)?;

            Ok((count,rows))
        })
    }
}

fn history_row(r: &Row<'_>) -> rusqlite::Result<Value> {
    let id: String = r.get("key")?;
    let settled: bool = r.get("settled")?;
    let native = id.starts_with("native:");
    let verdict = r
        .get_ref("verdict")?
        .as_str()
        .ok()
        .filter(|v| {
            native
                || (settled
                    && matches!(
                        *v,
                        "approved" | "changes-requested" | "commented" | "inconclusive" | "failed"
                    ))
        })
        .map(str::to_owned);
    Ok(json!({
        "id":id,"repo":r.get::<_,String>("repo")?,"number":r.get::<_,i64>("number")?,
        "head":r.get::<_,String>("head")?,"at":r.get::<_,String>("at")?,
        "state":r.get::<_,Option<String>>("state")?,"attempts":r.get::<_,Option<i64>>("attempts")?,
        "note":r.get::<_,Option<String>>("note")?,"verdict":verdict,
        "approved":settled && verdict.as_deref()==Some("approved"),
        "posted":r.get::<_,bool>("posted")?,"delivery":r.get::<_,Option<String>>("delivery")?,
        "verifying":!settled && r.get::<_,bool>("verifying")?
    }))
}
