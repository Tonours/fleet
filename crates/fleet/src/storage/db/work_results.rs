//! Verified outcomes are independent of status messages and live sessions.
use super::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkResult {
    pub source: String,
    pub reference: String,
    pub revision: String,
    pub label: String,
    pub completed: Option<i64>,
    pub observed: i64,
}

#[cfg(test)]
impl WorkResult {
    pub fn at(&self) -> i64 {
        self.completed.unwrap_or(self.observed)
    }
}

/// A reread cannot change a result's time, even after an intervening failure.
pub(super) fn record(conn: &Connection, thread: &str, result: &WorkResult) -> Res<()> {
    execute(
        conn,
        "INSERT INTO work_results(thread,source,reference,revision,label,completed,observed)
        VALUES(?,?,?,?,?,?,?) ON CONFLICT(thread,source,revision,reference) DO NOTHING",
        params![
            thread,
            result.source,
            result.reference,
            result.revision,
            result.label,
            result.completed,
            result.observed
        ],
    )?;
    Ok(())
}

impl Storage {
    pub(crate) fn latest_work_result(
        &self,
        thread: &str,
        now: i64,
    ) -> Result<Option<WorkResult>, StorageError> {
        self.with("read last verified result", |c| {
            query_one(c,"SELECT source,reference,revision,label,completed,observed FROM work_results
              WHERE thread=? AND observed<=? ORDER BY coalesce(completed,observed) DESC, rowid DESC LIMIT 1",
              params![thread,now], |r| Ok(WorkResult {
                  source:r.get(0)?, reference:r.get(1)?, revision:r.get(2)?, label:r.get(3)?,
                  completed:r.get(4)?, observed:r.get(5)?,
              }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_passed_agent_proof_updates_the_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = Storage::open(dir.path().join("test.db")).unwrap();
        db.with("thread", |c| {
            c.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','read','working','owner','2026','2026')", [])?;
            Ok(())
        }).unwrap();
        let pull = proofs::Pull {
            issue: "T".into(),
            repo: "one/app".into(),
            number: 7,
        };
        let mut obs: proofs::Observation = serde_json::from_value(serde_json::json!({
            "author":"t","role":"verification","at":"2026-10-01T10:00:00Z",
            "check":{"scenario":"export","title":"Export","kind":"command","result":"failed","steps":"test"}
        })).unwrap();
        let at = crate::time::parse_ms(&obs.at).unwrap();
        db.save_proof(&pull, "rev", &obs, None).unwrap();
        assert!(db.latest_work_result("t", at).unwrap().is_none());
        obs.check.result = "passed".into();
        db.save_proof(&pull, "rev", &obs, None).unwrap();
        assert!(db.latest_work_result("t", at - 1).unwrap().is_none());
        let result = db.latest_work_result("t", at).unwrap().unwrap();
        assert_eq!(result.at(), at);
        assert_eq!(result.label, "Export");
        assert_eq!(result.revision, "rev");
        obs.author = "owner".into();
        obs.role = "owner".into();
        obs.at = "2026-10-01T10:05:00Z".into();
        db.save_proof(&pull, "rev2", &obs, None).unwrap();
        assert_eq!(
            db.latest_work_result("t", i64::MAX).unwrap().unwrap().at(),
            at
        );
    }
}

#[cfg(test)]
#[test]
fn replacing_activity_preserves_wait_start_and_releases_only_removed_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("activity.db");
    let db = Storage::open(&path).unwrap();
    db.with("thread", |c| {
        c.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','read','working','owner','2026','2026')", [])?;
        Ok(())
    }).unwrap();
    let mut update: WorkUpdate = serde_json::from_value(serde_json::json!({
        "phase":"waiting","nextStep":"Run CI","dependencies":[
           {"kind":"external","target":"vendor","reason":"Approval"},
           {"kind":"owner","target":"owner","reason":"Choose flow"}]
    }))
    .unwrap();
    db.replace_work("t", &update, 100).unwrap();
    update.dependencies.pop();
    db.replace_work("t", &update, 200).unwrap();
    drop(db);
    let db = Storage::open(&path).unwrap();
    let status = db.work_activity("t").unwrap().unwrap();
    assert_eq!(status.dependencies.len(), 1);
    assert_eq!(status.dependencies[0].since, 100);
    update.phase = "tests".into();
    update.dependencies.clear();
    db.replace_work("t", &update, 300).unwrap();
    let status = db.work_activity("t").unwrap().unwrap();
    assert_eq!(status.phase, "tests");
    assert!(status.dependencies.is_empty());
    assert!(db.latest_work_result("t", 300).unwrap().is_none());
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct WorkUpdate {
    pub phase: String,
    pub next_step: String,
    pub correction: Option<String>,
    pub dependencies: Vec<Dependency>,
    pub success: Option<CheckReport>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckReport {
    pub reference: String,
    pub revision: String,
    pub label: String,
    pub completed: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dependency {
    pub kind: String,
    pub target: String,
    pub reason: String,
    #[serde(skip_deserializing)]
    pub since: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkActivity {
    pub phase: String,
    pub next_step: String,
    pub correction: Option<String>,
    pub observed: i64,
    pub dependencies: Vec<Dependency>,
}

impl Storage {
    pub(crate) fn replace_work(
        &self,
        thread: &str,
        update: &WorkUpdate,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("replace declared activity", |c| {
            execute(c,"INSERT INTO work_activity(thread,phase,next_step,correction,observed) VALUES(?,?,?,?,?)
            ON CONFLICT(thread) DO UPDATE SET phase=excluded.phase,next_step=excluded.next_step,
              correction=excluded.correction, observed=excluded.observed",
              params![thread,update.phase,update.next_step,update.correction,now])?;
            execute(c,"DELETE FROM work_dependencies WHERE thread=?1 AND NOT EXISTS
              (SELECT 1 FROM json_each(?2) WHERE value->>'kind'=kind AND value->>'target'=target)",
              params![thread,json_text(&update.dependencies)?])?;
            for dep in &update.dependencies {
                execute(c,"INSERT INTO work_dependencies(thread,kind,target,reason,since) VALUES(?,?,?,?,?)
                    ON CONFLICT(thread,kind,target) DO UPDATE SET reason=excluded.reason,
                    since=CASE WHEN reason=excluded.reason THEN since ELSE excluded.since END",
                    params![thread,dep.kind,dep.target,dep.reason,now])?;
            }
            if let Some(check)=&update.success {
                record(c,thread,&WorkResult{ source:"check".into(), reference:format!("report:{}",check.reference),
                    revision:check.revision.clone(),label:check.label.clone(),completed:Some(check.completed),observed:now })?;
            }
            Ok(())
        })
    }

    pub(crate) fn work_activity(&self, thread: &str) -> Result<Option<WorkActivity>, StorageError> {
        self.with("read declared activity", |c|{
            let mut work=query_one(c,"SELECT phase,next_step,correction,observed FROM work_activity WHERE thread=?",
                [thread],|r|Ok(WorkActivity{phase:r.get(0)?,next_step:r.get(1)?,correction:r.get(2)?,observed:r.get(3)?,dependencies:vec![]}))?;
            if let Some(status)=&mut work {
                status.dependencies=query_all(c,"SELECT kind,target,reason,since FROM work_dependencies WHERE thread=? ORDER BY since,kind,target",
                    [thread],|r|Ok(Dependency{kind:r.get(0)?,target:r.get(1)?,reason:r.get(2)?,since:r.get(3)?}))?;
            }
            Ok(work)
        })
    }
}
