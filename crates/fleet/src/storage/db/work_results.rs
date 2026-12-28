//! Verified outcomes are independent of status messages and live sessions.
use super::*;
use std::rc::Rc;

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
        VALUES(?,?,?,?,?,?,?) ON CONFLICT DO NOTHING",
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
        Ok(self.work_results(&[thread], now, false)?.remove(thread))
    }

    #[cfg(test)]
    pub(crate) fn latest_family_result(
        &self,
        root: &str,
        now: i64,
    ) -> Result<Option<WorkResult>, StorageError> {
        Ok(self.work_results(&[root], now, true)?.remove(root))
    }

    /// `work_results`, read again only after a commit or once the clock reaches a
    /// result dated later than the last read.
    pub(crate) fn known_results(
        &self,
        ids: &[&str],
        now: i64,
        family: bool,
    ) -> Result<Rc<BTreeMap<String, WorkResult>>, StorageError> {
        if ids.is_empty() {
            return Ok(Rc::default());
        }
        self.reuse_until(
            "work results",
            format!("{family} {ids:?}"),
            &now,
            || {
                self.with("read the next dated result", |c| {
                    Ok(query_value(
                        c,
                        "SELECT min(observed) FROM work_results WHERE observed>?2 AND thread IN (
                         SELECT value FROM json_each(?1) UNION ALL
                         SELECT id FROM threads WHERE ?3 AND parent IN (SELECT value FROM json_each(?1)))",
                        params![json_text(ids)?, now, family],
                    )?
                    .flatten())
                })
            },
            || self.work_results(ids, now, family),
        )
    }

    pub(crate) fn work_results(
        &self,
        ids: &[&str],
        now: i64,
        family: bool,
    ) -> Result<BTreeMap<String, WorkResult>, StorageError> {
        self.with("read last verified results",|c|{
            let sql = if family {
                "SELECT k.value,w.* FROM json_each(?1) k JOIN work_results w ON w.rowid=(
                 SELECT rowid FROM work_results WHERE thread IN (SELECT k.value UNION ALL
                  SELECT id FROM threads WHERE parent=k.value AND (state IN ('resolved','failed') OR EXISTS (
                  SELECT 1 FROM threads coordinator WHERE coordinator.id=k.value
                  AND coordinator.state NOT IN ('resolved','failed'))))
                 AND observed<=?2 ORDER BY coalesce(completed,observed) DESC,rowid DESC LIMIT 1)"
            } else {
                "SELECT k.value,w.* FROM json_each(?1) k JOIN work_results w ON w.rowid=(
                 SELECT rowid FROM work_results WHERE thread=k.value AND observed<=?2
                 ORDER BY coalesce(completed,observed) DESC,rowid DESC LIMIT 1)"
            };
            Ok(query_all(c,sql,params![json_text(ids)?,now],|r|Ok((r.get(0)?,WorkResult{
              source:r.get("source")?,reference:r.get("reference")?,revision:r.get("revision")?,
              label:r.get("label")?,completed:r.get("completed")?,observed:r.get("observed")?,
            })))?.into_iter().collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_storage;
    #[test]
    fn only_a_passed_agent_proof_updates_the_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = open_storage(dir.path().join("test.db")).unwrap();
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
    let db = crate::database::open_storage(&path).unwrap();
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
    let db = crate::database::open_storage(&path).unwrap();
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
    #[serde(skip_deserializing)]
    pub failed: bool,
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
            execute(c,"INSERT INTO work_activity(thread,phase,next_step,correction,observed,session)
            VALUES(?1,?2,?3,?4,?5,(SELECT session_id FROM threads WHERE id=?1))
            ON CONFLICT(thread) DO UPDATE SET session=excluded.session,phase=excluded.phase,next_step=excluded.next_step,
              correction=excluded.correction, observed=excluded.observed",
              params![thread,update.phase,update.next_step,update.correction,now])?;
            execute(c,"DELETE FROM work_dependencies WHERE thread=?1 AND NOT EXISTS
              (SELECT 1 FROM json_each(?2) WHERE value->>'kind'=kind AND value->>'target'=target)",
              params![thread,json_text(&update.dependencies)?])?;
            for dep in &update.dependencies {
                let unchanged = c.query_row("SELECT EXISTS(SELECT 1 FROM work_dependencies WHERE thread=? AND kind=? AND target=? AND reason=?)",
                    params![thread,dep.kind,dep.target,dep.reason], |r| r.get::<_,bool>(0))?;
                if !unchanged {
                    journal::journal_in(c,"dependency",Some(thread),&dep.target,&dep.reason)?;
                }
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
        Ok(self.work_activities(&[thread])?.remove(thread))
    }

    pub(crate) fn work_activities(
        &self,
        ids: &[&str],
    ) -> Result<BTreeMap<String, WorkActivity>, StorageError> {
        self.with("read declared activity", |c|{
            let ids=json_text(ids)?;
            let mut work:BTreeMap<String,WorkActivity>=query_all(c,"SELECT phase,next_step,correction,observed,w.thread FROM work_activity w
              JOIN threads t ON t.id=w.thread AND t.session_id IS w.session
              WHERE w.thread IN (SELECT value FROM json_each(?)) AND t.state NOT IN ('failed','resolved')
              AND (t.state='sleeping' OR NOT EXISTS (SELECT 1 FROM sessions WHERE id=w.session AND ended_at IS NOT NULL))",
                [&ids],|r|Ok((r.get(4)?,WorkActivity{phase:r.get(0)?,next_step:r.get(1)?,correction:r.get(2)?,observed:r.get(3)?,dependencies:vec![]})))?.into_iter().collect();
            for (id,dep) in query_all(c,"SELECT CASE WHEN d.kind='owner' AND q.escalated_at IS NULL THEN 'internal' ELSE d.kind END,
                  d.target,d.reason,d.since,coalesce(t.state='failed',0),d.thread
                  FROM work_dependencies d LEFT JOIN threads t ON d.kind='agent' AND t.id=d.target
                  LEFT JOIN questions q ON d.kind='owner' AND q.id=d.target AND q.from_thread=d.thread WHERE d.thread IN (SELECT value FROM json_each(?))
                  AND (d.kind!='agent' OR t.state!='resolved')
                  AND (d.kind!='owner' OR q.status='open')
                  ORDER BY d.since,d.kind,d.target",
                    [&ids],|r|Ok((r.get::<_,String>(5)?,Dependency{kind:r.get(0)?,target:r.get(1)?,reason:r.get(2)?,since:r.get(3)?,failed:r.get(4)?})))? { if let Some(status)=work.get_mut(&id){status.dependencies.push(dep);}
            }
            work.retain(|_,w| w.phase != "waiting" || !w.dependencies.is_empty()); Ok(work)
        })
    }
}

#[test]
fn activity_ends_with_the_session_and_a_finished_target_releases_the_wait() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::database::open_storage(dir.path().join("activity.db")).unwrap();
    let (run, _) = db.begin_run(1).unwrap();
    for id in ["a", "b", "new"] {
        db.begin_session(id, run.id, "codex", None, None, None, None)
            .unwrap();
    }
    db.with("threads", |c| {
        for id in ["a","b"] {
            c.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at,session_id) VALUES (?1,'api',?1,'/tmp','read','working','owner','2026','2026',?1)", [id])?;
        }
        Ok(())
    }).unwrap();
    let update:WorkUpdate=serde_json::from_value(serde_json::json!({"phase":"waiting","nextStep":"Run CI","dependencies":[{"kind":"agent","target":"b","reason":"Tests"}],"success":{"reference":"test","revision":"a","label":"A","completed":50}})).unwrap();
    db.replace_work("a", &update, 100).unwrap();
    db.replace_work("a", &update, 100).unwrap();
    let events = db.agent_events("a", i64::MAX).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].text, "Tests");
    assert_eq!(
        db.work_activity("a").unwrap().unwrap().dependencies.len(),
        1
    );
    db.with("sleep", |c| {
        c.execute("UPDATE threads SET state='sleeping' WHERE id='a'", [])?;
        c.execute("UPDATE threads SET state='failed' WHERE id='b'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(db.work_activity("a").unwrap().unwrap().dependencies[0].failed);
    db.with("resolve", |c| {
        c.execute("UPDATE threads SET state='working' WHERE id='a'", [])?;
        c.execute("UPDATE threads SET state='resolved' WHERE id='b'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(db.work_activity("a").unwrap().is_none());
    let active: WorkUpdate = serde_json::from_value(
        serde_json::json!({"phase":"tests","nextStep":"Run CI","dependencies":[]}),
    )
    .unwrap();
    db.replace_work("a", &active, 200).unwrap();
    assert!(db.work_activity("a").unwrap().is_some());
    db.with("rotate", |c| {
        c.execute("UPDATE threads SET session_id='new' WHERE id='a'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(db.work_activity("a").unwrap().is_none());
    assert_eq!(db.latest_work_result("a", 300).unwrap().unwrap().at(), 50);
}

#[test]
fn mission_results_include_a_finished_child_even_outside_the_recent_window() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::database::open_storage(dir.path().join("activity.db")).unwrap();
    db.with("thread family", |c| {
        for (id,parent,state) in [("root",None,"working"),("child",Some("root"),"resolved"),("other",None,"working")] {
            c.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at,parent) VALUES (?1,'api',?1,'/tmp','read',?2,'owner','2026','2026',?3)", params![id,state,parent])?;
        }
        for (id,at) in [("root",1),("child",2),("other",3),("root",4)] {
            record(c,id,&WorkResult{source:"check".into(),reference:at.to_string(),revision:"one".into(),label:id.into(),completed:Some(at),observed:at})?;
        }
        Ok(())
    }).unwrap();
    assert_eq!(
        db.latest_family_result("root", 3).unwrap().unwrap().label,
        "child"
    );
    assert_eq!(db.latest_family_result("root", 4).unwrap().unwrap().at(), 4);
    assert_eq!(db.latest_work_result("root", 3).unwrap().unwrap().at(), 1);
}

#[test]
fn a_rerun_at_the_same_revision_keeps_both_dated_successes() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::database::open_storage(dir.path().join("activity.db")).unwrap();
    db.with("thread", |c| {
        c.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','read','working','owner','2026','2026')", [])?;
        for (completed,observed) in [(100,110),(900,910),(900,1000),(300,1500)] {
            record(c,"t",&WorkResult{source:"ci".into(),reference:"Export".into(),revision:"one".into(),label:"Export".into(),completed:Some(completed),observed})?;
        }
        Ok(())
    }).unwrap();
    assert_eq!(db.latest_work_result("t", 905).unwrap().unwrap().at(), 100);
    let latest = db.latest_work_result("t", 1600).unwrap().unwrap();
    assert_eq!((latest.at(), latest.observed), (900, 910));
}

#[test]
fn the_owner_wait_ends_on_answer_or_withdrawal() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::database::open_storage(dir.path().join("activity.db")).unwrap();
    db.with("thread", |c| {
        c.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES ('t','api','t','/tmp','read','working','owner','2026','2026')", [])?;
        Ok(())
    }).unwrap();
    for state in ["withdrawn", "answered"] {
        db.record_question(&NewQuestion {
            id: state.into(),
            from: QuestionFrom::Thread("t".into()),
            project: Some("api".into()),
            chain: "a".into(),
            digest: state.into(),
            session_id: None,
            text: "Release?".into(),
            options: vec![],
            created_at: "2026".into(),
        })
        .unwrap();
        let update:WorkUpdate=serde_json::from_value(serde_json::json!({"phase":"waiting","nextStep":"Run CI","dependencies":[{"kind":"owner","target":state,"reason":"Choose flow"}]})).unwrap();
        db.replace_work("t", &update, 100).unwrap();
        let work = || db.work_activity("t").unwrap().unwrap();
        assert_eq!(work().dependencies[0].kind, "internal");
        db.escalate_question(state, "Release?", None, "2026")
            .unwrap();
        assert_eq!(work().dependencies[0].kind, "owner");
        if state == "withdrawn" {
            assert!(db.withdraw_question(state).unwrap());
        } else {
            assert!(
                db.answer_question(
                    state,
                    &QuestionAnswer {
                        key: None,
                        text: Some("yes".into()),
                        at: "2026".into()
                    }
                )
                .unwrap()
            );
        }
        assert!(db.work_activity("t").unwrap().is_none());
    }
}
