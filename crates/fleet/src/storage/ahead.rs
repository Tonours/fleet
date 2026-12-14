use super::*;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AheadJob {
    pub id: String,
    pub event: String,
    pub repo: String,
    pub key: String,
    pub kind: String,
    pub number: i64,
    pub base: String,
    pub base_branch: String,
    pub rule_hash: String,
    pub state: String,
    pub phase: String,
    pub candidate: Option<String>,
    pub gitdir: Option<String>,
    pub session_id: Option<String>,
    pub url: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AheadRun {
    pub id: String,
    pub job: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub directory: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AheadProcess {
    pub lease: String,
    pub tag: String,
    pub pid: i32,
    pub started: f64,
    pub pgid: i32,
}

fn job_row(row: &Row<'_>) -> rusqlite::Result<AheadJob> {
    Ok(AheadJob {
        id: row.get("id")?,
        event: row.get("event")?,
        repo: row.get("repo")?,
        key: row.get("source_key")?,
        kind: row.get("kind")?,
        number: row.get("number")?,
        base: row.get("base")?,
        base_branch: row.get("base_branch")?,
        rule_hash: row.get("rule_hash")?,
        state: row.get("state")?,
        phase: row.get("phase")?,
        candidate: row.get("candidate")?,
        gitdir: row.get("gitdir")?,
        session_id: row.get("session_id")?,
        url: row.get("url")?,
        note: row.get("note")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn run_row(row: &Row<'_>) -> rusqlite::Result<AheadRun> {
    Ok(AheadRun {
        id: row.get("id")?,
        job: row.get("job")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
        directory: row.get("directory")?,
        note: row.get("note")?,
    })
}

impl Storage {
    pub fn ahead_job(&self, id: &str) -> Result<Option<AheadJob>, StorageError> {
        self.with("read shadow job", |conn| {
            query_one(
                conn,
                "SELECT * FROM ahead_jobs WHERE id = ?",
                params![id],
                job_row,
            )
        })
    }
    pub fn ahead_for_event(&self, event: &str) -> Result<Option<AheadJob>, StorageError> {
        self.with("read shadow event", |conn| {
            query_one(
                conn,
                "SELECT * FROM ahead_jobs WHERE event = ?",
                params![event],
                job_row,
            )
        })
    }
    pub fn ahead_jobs(
        &self,
        state: Option<&str>,
        limit: i64,
    ) -> Result<Vec<AheadJob>, StorageError> {
        self.with("read shadow jobs", |conn| query_all(conn, &format!("SELECT * FROM ahead_jobs WHERE (? IS NULL OR state = ?) ORDER BY created_at {}, id LIMIT ?",if state.is_some(){"ASC"}else{"DESC"}), params![state,state,limit], job_row))
    }
    pub fn ahead_runs(&self, job: &str) -> Result<Vec<AheadRun>, StorageError> {
        self.with("read shadow runs", |conn| {
            query_all(
                conn,
                "SELECT * FROM ahead_runs WHERE job = ? ORDER BY started_at, rowid",
                params![job],
                run_row,
            )
        })
    }
    pub fn record_ahead(&self, job: &AheadJob, event: &SourceEvent) -> Result<bool, StorageError> {
        self.with("record shadow receipt", |conn| transaction(conn, true, || {
            if job.event!=event.id || job.key!=event.key || event.source!="github" || !event.generation.starts_with("ahead:")
                || event.decision.as_deref().and_then(|text|serde_json::from_str::<Value>(text).ok()).is_none_or(|value|value["ahead"].as_str()!=Some(&job.id))
                || !matches!((job.state.as_str(),event.mode.as_str(),event.state.as_str()),("observed","observe","observed")|("queued","auto","done")) {
                return Err(Failure::Message("invalid shadow receipt identity or router state".into()));
            }
            if exists(conn,"SELECT 1 FROM ahead_jobs WHERE id = ?",params![job.id])? { return Ok(false); }
            if let Some(previous) = query_one(conn,"SELECT * FROM source_events WHERE id = ?",params![event.id],super::routing::source_event_row)? {
                if previous.source != event.source || previous.key != event.key || previous.generation != event.generation
                    || previous.decision != event.decision || previous.mode != event.mode {
                    return Err(Failure::Message("shadow receipt identity collision".into()));
                }
            } else {
                execute(conn,"INSERT INTO source_events(id,source,source_key,generation,text,mode,state,policy_version,created_at,decision) VALUES (?,?,?,?,?,?,?,?,?,?)",
                    params![event.id,event.source,event.key,event.generation,event.text,event.mode,event.state,event.policy_version,event.created_at,event.decision])?;
                journal::journal_source(conn, event)?;
            }
            execute(conn,"INSERT INTO ahead_jobs(id,event,repo,source_key,kind,number,base,base_branch,rule_hash,state,phase,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![job.id,job.event,job.repo,job.key,job.kind,job.number,job.base,job.base_branch,job.rule_hash,job.state,job.phase,job.created_at,job.updated_at])?;
            Ok(true)
        }))
    }
    pub fn claim_ahead(
        &self,
        id: &str,
        maximum: u32,
        at: &str,
    ) -> Result<Option<AheadRun>, StorageError> {
        self.with("claim shadow launch", |conn| transaction(conn, true, || {
            if !exists(conn,"SELECT 1 FROM ahead_jobs WHERE id = ? AND state = 'queued'",params![id])?
                || exists(conn,"SELECT 1 FROM ahead_jobs WHERE state IN ('running','publishing')",[])? { return Ok(None); }
            let since = iso_string(parse_ms(at).unwrap_or_else(now_ms) - 86_400_000);
            let count: i64 = conn.query_row("SELECT count(*) FROM ahead_runs WHERE started_at >= ?",params![since],|row|row.get(0))?;
            if count >= i64::from(maximum) { return Ok(None); }
            let count: i64 = conn.query_row("SELECT count(*) FROM ahead_runs WHERE job = ?",params![id],|row|row.get(0))?;
            let run = AheadRun { id: format!("{id}:{}",count+1), job: id.into(), started_at: at.into(), ended_at: None, directory: None, note: None };
            execute(conn,"INSERT INTO ahead_runs(id,job,started_at) VALUES (?,?,?)",params![run.id,run.job,run.started_at])?;
            execute(conn,"UPDATE ahead_jobs SET state='running', phase='prepare', candidate=NULL, gitdir=NULL, session_id=NULL, url=NULL, note=NULL, updated_at=? WHERE id=?",params![at,id])?;
            Ok(Some(run))
        }))
    }
    pub fn ahead_phase(
        &self,
        id: &str,
        phase: &str,
        gitdir: Option<&str>,
        session: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("record shadow phase", |conn| Ok(execute(conn,"UPDATE ahead_jobs SET phase=?, gitdir=coalesce(?,gitdir), session_id=coalesce(?,session_id), updated_at=? WHERE id=? AND state='running'",params![phase,gitdir,session,at,id])? == 1))
    }
    pub fn ahead_run_directory(&self, id: &str, directory: &str) -> Result<(), StorageError> {
        self.with("record shadow workspace", |conn| {
            execute(
                conn,
                "UPDATE ahead_runs SET directory=? WHERE id=? AND ended_at IS NULL",
                params![directory, id],
            )?;
            Ok(())
        })
    }
    pub fn finish_ahead(
        &self,
        id: &str,
        run: &str,
        state: &str,
        candidate: Option<&str>,
        note: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("finish shadow run", |conn| transaction(conn, true, || {
            execute(conn,"UPDATE ahead_runs SET ended_at=?, note=? WHERE id=? AND ended_at IS NULL",params![at,note,run])?;
            Ok(execute(conn,"UPDATE ahead_jobs SET state=?, phase=?, candidate=?, note=?, updated_at=? WHERE id=? AND state='running'",params![state,state,candidate,note,at,id])? == 1)
        }))
    }
    pub fn cancel_ahead(&self, id: &str, at: &str) -> Result<bool, StorageError> {
        self.with("cancel shadow job", |conn| Ok(execute(conn,"UPDATE ahead_jobs SET state='cancelled', note='cancelled by owner', updated_at=? WHERE id=? AND state IN ('observed','queued','running','confirmed','not-reproduced','failed','interrupted')",params![at,id])? == 1))
    }
    pub fn retry_ahead(&self, id: &str, rule_hash: &str, at: &str) -> Result<bool, StorageError> {
        self.with("retry shadow job", |conn| Ok(execute(conn,"UPDATE ahead_jobs SET state='queued', phase='queued', candidate=NULL, rule_hash=?, note='explicit owner retry', updated_at=? WHERE id=? AND state IN ('observed','not-reproduced','failed','interrupted','cancelled')",params![rule_hash,at,id])? == 1))
    }
    pub fn stale_ahead(&self, id: &str, note: &str, at: &str) -> Result<(), StorageError> {
        self.with("hold stale shadow job", |conn| {execute(conn,"UPDATE ahead_jobs SET state='interrupted', note=?, updated_at=? WHERE id=? AND state='queued'",params![note,at,id])?;Ok(())})
    }
    pub fn claim_ahead_publication(
        &self,
        id: &str,
        head: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("claim shadow publication", |conn| Ok(execute(conn,"UPDATE ahead_jobs SET state='publishing', phase='publishing', note='explicit owner mandate', updated_at=? WHERE id=? AND state='confirmed' AND candidate=?",params![at,id,head])? == 1))
    }
    pub fn settle_ahead_publication(
        &self,
        id: &str,
        url: Option<&str>,
        note: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("settle shadow publication", |conn| { execute(conn,"UPDATE ahead_jobs SET state=?, phase=?, url=?, note=?, updated_at=? WHERE id=? AND state='publishing'",params![if url.is_some(){"published"}else{"unknown"},if url.is_some(){"published"}else{"unknown"},url,note,at,id])?; Ok(()) })
    }
    /// Owner settlement of an `unknown` publication from GitHub: `published` with a URL, else `failed`.
    pub fn settle_ahead_unknown(
        &self,
        id: &str,
        url: Option<&str>,
        note: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        let state = if url.is_some() { "published" } else { "failed" };
        self.with("settle unknown shadow publication", |conn| {
            Ok(execute(
                conn,
                "UPDATE ahead_jobs SET state=?, phase=?, url=?, note=?, updated_at=? WHERE id=? AND state='unknown'",
                params![state, state, url, note, at, id],
            )? == 1)
        })
    }
    pub fn interrupt_ahead(&self, at: &str) -> Result<(), StorageError> {
        self.with("recover shadow runs", |conn| transaction(conn, true, || {
            execute(conn,"UPDATE ahead_jobs SET state=CASE state WHEN 'publishing' THEN 'unknown' ELSE 'interrupted' END, note='daemon restarted; inspect before retry', updated_at=? WHERE state IN ('running','publishing')",params![at])?;
            execute(conn,"UPDATE ahead_runs SET ended_at=?, note='daemon restarted' WHERE ended_at IS NULL",params![at])?; Ok(())
        }))
    }
    pub fn ahead_processes(&self) -> Result<Vec<AheadProcess>, StorageError> {
        self.with("read shadow processes", |conn| {
            query_all(conn, "SELECT * FROM ahead_processes", [], |row| {
                Ok(AheadProcess {
                    lease: row.get("lease")?,
                    tag: row.get("tag")?,
                    pid: row.get("pid")?,
                    started: row.get("started")?,
                    pgid: row.get("pgid")?,
                })
            })
        })
    }
    pub fn record_ahead_process(&self, process: &AheadProcess) -> Result<(), StorageError> {
        self.with("record shadow process", |conn| { execute(conn,"INSERT INTO ahead_processes(lease,tag,pid,started,pgid) VALUES (?,?,?,?,?) ON CONFLICT(lease,pid,started) DO UPDATE SET pgid=excluded.pgid",params![process.lease,process.tag,process.pid,process.started,process.pgid])?;Ok(()) })
    }
    pub fn clear_ahead_processes(&self, lease: &str) -> Result<(), StorageError> {
        self.with("clear shadow process lease", |conn| {
            execute(
                conn,
                "DELETE FROM ahead_processes WHERE lease=?",
                params![lease],
            )?;
            Ok(())
        })
    }
    pub fn clear_ahead_process(
        &self,
        lease: &str,
        pid: i32,
        started: f64,
    ) -> Result<(), StorageError> {
        self.with("clear shadow process", |conn| {
            execute(
                conn,
                "DELETE FROM ahead_processes WHERE lease=? AND pid=? AND started=?",
                params![lease, pid, started],
            )?;
            Ok(())
        })
    }
}
