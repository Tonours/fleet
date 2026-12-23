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
                .prepare_cached(
                    "SELECT json_array(at,kind,thread,subject,text) FROM journal WHERE seq=?1",
                )?
                .query_row([seq], |r| r.get::<_, String>(0))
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
            let (newest, floor) = conn
                .prepare_cached(
                    "SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name='journal'),0),
                        min(seq) FROM journal",
                )?
                .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))?;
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
        orgs: &[String],
        limit: i64,
    ) -> Result<(i64, Vec<Value>), StorageError> {
        self.with("read desktop reviews",|conn|{
            // Apply the same owner predicate to counts and both sides of the cursor before LIMIT.
            let owners = json!(orgs).to_string();
            let scope = |repo:&str, bind:&str| format!("({bind}='[]' OR substr({repo},1,instr({repo},'/')-1) COLLATE NOCASE IN (SELECT value FROM json_each({bind})))");
            let count = if orgs.is_empty() {
                conn.prepare_cached("SELECT (SELECT count(*) FROM reviews)+(SELECT count(*) FROM slack_reviews WHERE own=0)")?.query_row([],|r|r.get(0))?
            } else {
                let filter=scope("repo","?1");
                conn.prepare_cached(&format!("SELECT (SELECT count(*) FROM reviews WHERE {filter})+(SELECT count(*) FROM slack_reviews WHERE own=0 AND {filter})"))?.query_row([&owners],|r|r.get(0))?
            };
            let native_scope = scope("repo","?5");
            let request_scope = scope("r.repo","?5");
            // Native conclusions are local. Only a settled Slack result can prove approval.
            // The prefixes only affect ties across sources. Seek on the raw
            // indexed columns and merge at most two pages, even for a deep cursor.
            let boundary = |prefix:&str,time:&str,id:&str,param:&str| {
                let Some(key)=before else{return String::new()};
                if key.id.starts_with(prefix){
                    format!(" AND ({time},{id}) < (?1,{param})")
                }else if key.id.as_str()>prefix {
                    format!(" AND {time} <= ?1")
                }else{
                    format!(" AND {time} < ?1")
                }
            };
            let native=boundary("native:","seen_at","id","?2");
            let request=boundary("request:","r.created_at","r.thread","?3");
            let sql = format!("
                WITH native_page AS (
                  SELECT 'native:'||id AS key,repo,number,head,seen_at AS at,state,attempts + (state IN ('running','reviewed')) AS attempts,substr(note,1,240) AS note,verdict,
                         0 AS posted,0 AS settled,NULL AS delivery,0 AS verifying
                    FROM reviews WHERE {native_scope} {native} ORDER BY seen_at DESC,id DESC LIMIT ?4
                ), request_page AS (
                  SELECT 'request:'||r.thread,r.repo,r.number,r.head,r.created_at,{REVIEW_THREAD_STATE},NULL,NULL,
                         CASE WHEN json_valid(r.result) THEN json_extract(r.result,'$.verdict') END,
                         p.item IS NOT NULL, p.item IS NOT NULL OR r.reaction!='pending',
                         CASE WHEN r.channel='' THEN NULL ELSE r.reaction END,
                         r.result IS NOT NULL OR r.verify_started_at IS NOT NULL
                    FROM slack_reviews r LEFT JOIN threads t ON t.id=r.thread
                    LEFT JOIN slack_posts p ON p.kind='review' AND p.item=r.thread AND p.generation=''
                   WHERE r.own=0 AND {request_scope} {request} ORDER BY r.created_at DESC,r.thread DESC LIMIT ?4
                ), history AS (
                  SELECT * FROM native_page UNION ALL SELECT * FROM request_page
                )
                SELECT * FROM history ORDER BY at DESC,key DESC LIMIT ?4");
            let suffix=|prefix:&str|before.and_then(|k|k.id.strip_prefix(prefix));
            let rows=query_all(conn,&sql,
                params![before.map(|k|&k.at),suffix("native:"),suffix("request:"),limit,owners],history_row)?;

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
                        "approved"
                            | "changes-requested"
                            | "commented"
                            | "clean"
                            | "inconclusive"
                            | "failed"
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
