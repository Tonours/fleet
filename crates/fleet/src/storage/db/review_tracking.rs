//! Durable authority follows an outgoing confirmation. Even after a stop,
//! its source versions cannot fall back to an ordinary repair automation.
use super::*;
use review_requests::{ReviewRequest, request};
use serde_json::json;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Source {
    pub id: String,
    pub version: String,
    pub url: String,
    pub root: Option<u64>,
    pub review: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Disposition {
    pub id: String,
    pub reply: String,
    pub decision: Option<String>,
    pub technical: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Report {
    pub assignment: String,
    pub head: String,
    pub items: Vec<Disposition>,
    /// Additional owner answers, including multiple choices for one item.
    #[serde(default)]
    pub decisions: Vec<String>,
}
pub(crate) struct EarlierChoice {
    pub question: String,
    pub batch: i64,
    pub request: String,
    pub thread: String,
    pub head: String,
}

pub(crate) struct Batch {
    pub id: i64,
    pub request: String,
    pub thread: String,
    pub ask: String,
    pub baseline: String,
    pub sources: Vec<Source>,
    pub watermark: i64,
    pub report: Option<Report>,
    pub finished: Option<String>,
}
fn batch(r: &Row<'_>) -> rusqlite::Result<Batch> {
    Ok(Batch {
        id: r.get("id")?,
        request: r.get("request")?,
        thread: r.get("thread")?,
        ask: r.get("ask")?,
        baseline: r.get("baseline")?,
        sources: json_column(r, "sources")?,
        watermark: r.get("watermark")?,
        report: if r.get::<_, Option<String>>("report")?.is_some() {
            Some(json_column(r, "report")?)
        } else {
            None
        },
        finished: r.get("finished")?,
    })
}
#[derive(Serialize)]
pub(crate) struct Action {
    pub id: i64,
    pub operation: String,
    pub kind: String,
    pub head: String,
    pub at: i64,
    pub outcome: String,
    pub reference: Option<String>,
}
fn action(r: &Row<'_>) -> rusqlite::Result<Action> {
    Ok(Action {
        id: r.get("id")?,
        operation: r.get("operation")?,
        kind: r.get("kind")?,
        head: r.get("head")?,
        at: r.get("at")?,
        outcome: r.get("outcome")?,
        reference: r.get("reference")?,
    })
}
impl Storage {
    pub(crate) fn owns_review(&self, repo: &str, number: i64) -> Result<bool, StorageError> {
        self.with("delegated PR", |c| owned(c, repo, number))
    }
    pub(crate) fn current_review(&self, key: &str) -> Result<Option<ReviewRequest>, StorageError> {
        if !self.review_followup.get() {
            return Ok(None);
        }
        self.with("live review delegation", |c| {
            query_one(
                c,
                "SELECT r.* FROM review_requests r JOIN review_tracking w ON
                 r.operation=w.request WHERE w.request=? AND w.stopped IS NULL AND r.revoked IS
                 NULL AND r.state='delivered' AND r.dispatched IS NOT NULL AND r.channel IS NOT
                 NULL AND r.ts IS NOT NULL",
                [key],
                request,
            )
        })
    }
    pub(crate) fn due_reviews(
        &self,
        now: i64,
        orgs: &[String],
    ) -> Result<Vec<ReviewRequest>, StorageError> {
        self.with("due reviews", |c| {
            query_all(
                c,
                "SELECT r.* FROM review_tracking w JOIN review_requests r ON
                 r.operation=w.request WHERE w.due<=?1 AND r.state='delivered'
                 AND (?2='[]' OR substr(r.repo,1,instr(r.repo,'/')-1) COLLATE NOCASE IN (SELECT value FROM json_each(?2))) AND (w.stopped IS
                 NULL OR EXISTS(SELECT 1 FROM review_actions a WHERE a.request=w.request AND
                 outcome='unknown')) ORDER BY w.due,r.id LIMIT 4",
                params![now,serde_json::json!(orgs).to_string()],
                request,
            )
        })
    }
    pub(crate) fn review_attempt(&self, key: &str, now: i64) -> Result<(), StorageError> {
        self.with("attempt review read", |c| {
            execute(
                c,
                "UPDATE review_tracking SET attempted=?1,due=?1+300000 WHERE request=?2",
                params![now, key],
            )?;
            Ok(())
        })
    }
    pub(crate) fn review_observed(
        &self,
        key: &str,
        head: &str,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("observe review", |c| {
            execute(
                c,
                "UPDATE review_tracking SET observed=?1,head=?2,due=?1+120000,phase='active'
                 WHERE request=?3",
                params![now, head, key],
            )?;
            Ok(())
        })
    }
    pub(crate) fn review_phase(
        &self,
        key: &str,
        phase: &str,
        detail: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("review status", |c| {
            execute(
                c,
                "UPDATE review_tracking SET phase=?,detail=? WHERE request=?",
                params![phase, detail, key],
            )?;
            Ok(())
        })
    }
    pub(crate) fn stop_review(&self, key: &str, reason: &str) -> Result<(), StorageError> {
        self.snapshot(true, || {
            self.with("stop delegated work", |c| {
                execute(
                    c,
                    "UPDATE review_tracking SET stopped=? WHERE request=? AND stopped IS NULL",
                    [reason, key],
                )?;
                Ok(())
            })?;
            self.end_batch(key, reason)
        })
    }
    pub(crate) fn review_worker(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("review worker", |c| {
            query_value(
                c,
                "SELECT request FROM review_tracking WHERE worker=?",
                [id],
            )
        })
    }
    pub(crate) fn review_choice_held(&self, id: &str) -> Result<bool, StorageError> {
        let ask = self.with("question still delegated", |c| {
            query_value::<String>(
                c,
                "SELECT b.ask FROM review_choices q JOIN review_batches b ON b.id=q.batch WHERE
                 q.question=?",
                [id],
            )
        })?;
        match ask {
            Some(id) => self.review_ask_held(&id),
            None => Ok(false),
        }
    }
    pub(crate) fn retired_review_choice(
        &self,
        id: &str,
        thread: &str,
    ) -> Result<bool, StorageError> {
        self.with("obsolete review wake", |c| {
            exists(c, "SELECT 1 FROM review_choices q JOIN review_batches b ON b.id=q.batch
                       WHERE q.question=? AND (b.finished IS NOT NULL OR b.report IS NOT NULL OR b.thread<>?)",
                   params![id, thread])
        })
    }

    fn review_stale(&self, key: &str) -> Result<bool, StorageError> {
        self.with("last review observation", |c| {
            Ok(query_value::<bool>(
                c,
                "SELECT observed IS NULL OR phase IN ('paused','unavailable','changed') OR
                 due+300000<? FROM review_tracking WHERE request=?",
                params![now_ms(), key],
            )?
            .unwrap_or(true))
        })
    }
    pub(crate) fn review_ask_held(&self, id: &str) -> Result<bool, StorageError> {
        let Some(b) = self.review_assignment(id)? else {
            return self.old_route(id);
        };
        Ok(b.finished.is_some()
            || b.report.is_some()
            || self.review_stale(&b.request)?
            || self.current_review(&b.request)?.is_none()
            || self.mission_holds_thread(&b.thread)?)
    }
    pub(crate) fn review_batch(&self, key: &str) -> Result<Option<Batch>, StorageError> {
        self.with("active review work", |c| {
            query_one(
                c,
                "SELECT * FROM review_batches WHERE request=? AND finished IS NULL",
                [key],
                batch,
            )
        })
    }
    pub(crate) fn review_assignment(&self, ask: &str) -> Result<Option<Batch>, StorageError> {
        self.with("review assignment", |c| {
            query_one(c, "SELECT * FROM review_batches WHERE ask=?", [ask], batch)
        })
    }
    // Only a failed implementation worker's own question on the same
    // approved PR can be retired. Other mission questions keep their hold.
    pub(crate) fn earlier_choice(
        &self,
        r: &ReviewRequest,
    ) -> Result<Option<EarlierChoice>, StorageError> {
        let p = &r.proposal;
        let Some(pin) = &p.delegation else {
            return Ok(None);
        };
        self.with("prior review question", |c| {
            query_one(c,
                "SELECT q.id, b.id, b.request, b.thread, w.head
                 FROM review_requests old JOIN review_tracking prev ON prev.request=old.operation
                 JOIN review_batches b ON b.request=old.operation
                 JOIN review_choices d ON d.batch=b.id
                 JOIN questions q ON q.id=d.question AND q.from_thread=b.thread AND q.chain=b.thread
                 JOIN threads t ON t.id=b.thread
                 JOIN mission_threads m ON m.thread=b.thread
                 JOIN review_tracking w ON w.request=?1 AND w.issue=prev.issue
                 WHERE old.id<?2 AND old.repo=?3 AND old.number=?4
                 AND prev.stopped IS NOT NULL AND old.state='delivered' AND b.finished IS NOT NULL
                 AND json_extract(old.proposal,'$.scopeVersion')=2
                 AND json_extract(old.proposal,'$.repository')=?5 AND json_extract(old.proposal,'$.pull')=?6
                 AND json_extract(old.proposal,'$.delegation.grant')=?7
                 AND json_extract(old.proposal,'$.delegation.viewer')=?9
                 AND json_extract(old.proposal,'$.delegation.project')=?10
                 AND json_extract(old.proposal,'$.delegation.branch')=?11
                 AND w.issue=?8 AND m.issue=w.issue AND m.grant_id=?7 AND m.role='implementation'
                 AND q.status='open' AND q.plan=0 AND t.state='failed' AND d.answered=0
                 AND NOT EXISTS (SELECT 1 FROM decision_members dm JOIN decision_groups g
                    ON g.id=dm.decision WHERE dm.question=q.id AND g.active=1)
                 ORDER BY old.id,b.id,q.id LIMIT 1",
                params![
                    r.operation, r.id, r.repo, r.number, p.repository, p.pull,
                    pin.grant, p.issue, pin.viewer, pin.project, pin.branch
                ],
                |row| Ok(EarlierChoice{question:row.get(0)?,batch:row.get(1)?,request:row.get(2)?,thread:row.get(3)?,head:row.get(4)?}))
        })
    }

    pub(crate) fn review_retired(&self, key: &str, op: &str) -> Result<bool, StorageError> {
        self.with("prior decision receipt", |c| exists(c,
            "SELECT 1 FROM review_actions WHERE request=? AND operation=? AND kind='retired' AND outcome='recorded'",
            params![key,op]))
    }

    // The caller holds the same write snapshot as the question withdrawal.
    pub(crate) fn record_retirement(
        &self,
        key: &str,
        op: &str,
        prior: &EarlierChoice,
    ) -> Result<(), StorageError> {
        let blocked = self.review_blocked(key)?;
        self.with("record prior decision withdrawal", |c| {
            execute(
                c,
                "INSERT INTO review_actions(request,operation,kind,head,at,outcome,reference)
                       VALUES(?,?,'retired',?,?,'recorded',?)",
                params![key, op, prior.head, now_ms(), prior.question],
            )?;
            if !blocked {
                execute(
                    c,
                    "UPDATE review_tracking SET phase='scheduled',detail=NULL
                        WHERE request=? AND stopped IS NULL AND phase='decision'",
                    [key],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn review_blocked(&self, key: &str) -> Result<bool, StorageError> {
        self.with("pending review decision", |c| {
            Ok(query_value::<i64>(
                c,
                "SELECT 1 FROM review_batches b JOIN review_choices q ON b.id=q.batch WHERE
                 b.request=?1 AND b.finished IS NULL AND q.answered=0 UNION ALL SELECT 1 FROM
                 questions q JOIN mission_threads m ON m.thread=q.from_thread JOIN
                 review_tracking w ON w.issue=m.issue WHERE w.request=?1 AND q.status='open'
                 LIMIT 1",
                [key],
            )?
            .is_some())
        })
    }
    pub(crate) fn batch_decisions(&self, id: i64) -> Result<Vec<String>, StorageError> {
        self.with("answer provenance", |c| {
            query_all(
                c,
                "SELECT question FROM review_choices WHERE batch=? AND answered=1",
                [id],
                |r| r.get(0),
            )
        })
    }
    pub(crate) fn last_superseded_batch(&self, key: &str) -> Result<Option<Batch>, StorageError> {
        self.with("superseded review work", |c| {
            query_one(
                c,
                "SELECT * FROM review_batches WHERE request=? ORDER BY id DESC LIMIT 1",
                [key],
                batch,
            )
            .map(|latest| latest.filter(|b| b.finished.as_deref() == Some("superseded")))
        })
    }

    pub(crate) fn review_attempts_on(
        &self,
        key: &str,
        head: &str,
        sources: &[Source],
    ) -> Result<i64, StorageError> {
        self.with("count review assignments", |c| {
            Ok(query_value::<i64>(
                c,
                "SELECT count(*) FROM review_batches WHERE request=? AND baseline=? AND sources=?",
                params![key, head, json_text(sources)?],
            )?
            .unwrap_or_default())
        })
    }

    pub(crate) fn review_questions(&self, id: i64) -> Result<Vec<String>, StorageError> {
        self.with("review questions", |c| {
            query_all(
                c,
                "SELECT question FROM review_choices WHERE batch=? ORDER BY question",
                [id],
                |r| r.get(0),
            )
        })
    }

    pub(crate) fn begin_batch(
        &self,
        key: &str,
        event: &SourceEvent,
        ask: &str,
        head: &str,
        sources: &[Source],
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("assign feedback", |c| {
            execute(
                c,
                "INSERT INTO
                 review_batches(request,thread,ask,baseline,sources,watermark,started)
                 VALUES(?,?,?,?,?,coalesce((SELECT max(id) FROM pr_proofs),0),?)",
                params![key, event.key, ask, head, json_text(sources)?, now],
            )?;
            Ok(())
        })
    }
    // Only retire abandoned review choices. A replacement still needs
    // the overlapping batch to reconstruct its prompt and renew choices.
    pub(crate) fn retire_review_choices(
        &self,
        key: &str,
        keep: Option<i64>,
    ) -> Result<(), StorageError> {
        let abandoned = self.with("abandoned choices", |c| {
            query_all(
                c,
                "SELECT q.id FROM review_batches b JOIN review_choices d ON d.batch=b.id
                 JOIN questions q ON q.id=d.question LEFT JOIN threads t ON t.id=q.from_thread
                 WHERE b.request=? AND b.finished='superseded' AND b.id IS NOT ?
                 AND q.status='open' AND (t.id IS NULL OR t.state IN ('failed','resolved'))",
                params![key, keep],
                |r| r.get::<_, String>(0),
            )
        })?;
        if abandoned.is_empty() {
            return Ok(());
        }
        self.snapshot(true, || {
            for id in abandoned {
                self.withdraw_question(&id)?;
            }
            Ok(())
        })
    }

    pub(crate) fn inherit_choices(&self, id: i64, key: &str) -> Result<(), StorageError> {
        self.with("preserve decisions during revalidation", |c| {
            execute(
                c,
                "UPDATE review_choices SET batch=(SELECT id FROM review_batches WHERE request=?
                 AND finished IS NULL) WHERE batch=?",
                params![key, id],
            )?;
            Ok(())
        })
    }
    pub(crate) fn report_batch(&self, id: i64, report: &Report) -> Result<(), StorageError> {
        self.with("review report", |c| {
            execute(c,
                "UPDATE review_batches SET report=? WHERE id=? AND finished IS NULL AND report IS NULL",
                params![json_text(report)?, id],
            )?;
            Ok(())
        })
    }
    pub(crate) fn end_batch(&self, key: &str, reason: &str) -> Result<(), StorageError> {
        self.with("close review work", |c| {
            execute(
                c,
                "UPDATE review_batches SET finished=? WHERE request=? AND finished IS NULL",
                [reason, key],
            )?;
            Ok(())
        })
    }
    pub(crate) fn clear_inspection(&self, key: &str, url: &str) -> Result<(), StorageError> {
        self.with("clear handled source", |c| {
            execute(
                c,
                "UPDATE review_tracking SET phase='scheduled',detail=NULL
                 WHERE request=? AND phase='inspect' AND detail=? AND stopped IS NULL",
                params![key, url],
            )?;
            Ok(())
        })
    }
    pub(crate) fn review_inspected(&self, key: &str, op: &str) -> Result<bool, StorageError> {
        self.with("manual review",|c|exists(c,"SELECT 1 FROM review_actions WHERE request=? AND operation=? AND kind='inspected' AND outcome='recorded'",params![key,op]))
    }
    pub(crate) fn review_action_by_key(&self, op: &str) -> Result<Option<Action>, StorageError> {
        self.with("review action receipt", |c| {
            query_one(
                c,
                "SELECT * FROM review_actions WHERE operation=?",
                [op],
                action,
            )
        })
    }
    pub(crate) fn uncertain_actions(&self, key: &str) -> Result<Vec<Action>, StorageError> {
        self.with("uncertain review actions", |c| {
            query_all(
                c,
                "SELECT * FROM review_actions WHERE request=? AND outcome='unknown' ORDER BY id
                 LIMIT 16",
                [key],
                action,
            )
        })
    }
    pub(crate) fn log_review(
        &self,
        key: &str,
        op: &str,
        kind: &str,
        head: &str,
        now: i64,
        outcome: &str,
    ) -> Result<bool, StorageError> {
        self.with("claim review action", |c| {
            Ok(execute(
                c,
                "INSERT INTO review_actions(request,operation,kind,head,at,outcome)
                 VALUES(?,?,?,?,?,?) ON CONFLICT(operation) DO NOTHING",
                params![key, op, kind, head, now, outcome],
            )? == 1)
        })
    }
    pub(crate) fn review_result(
        &self,
        op: &str,
        outcome: &str,
        reference: &str,
    ) -> Result<(), StorageError> {
        self.with("settle review action", |c| {
            execute(
                c,
                "UPDATE review_actions SET outcome=?,reference=? WHERE operation=? AND
                 outcome='unknown'",
                [outcome, reference, op],
            )?;
            Ok(())
        })
    }
    pub(crate) fn review_activity(
        &self,
        key: &str,
        before: i64,
    ) -> Result<Vec<Action>, StorageError> {
        self.with("review history", |c| {
            query_all(
                c,
                "SELECT * FROM review_actions WHERE request=? AND id<? ORDER BY id DESC LIMIT 11",
                params![key, before],
                action,
            )
        })
    }
    pub(crate) fn review_watches(
        &self,
        key: Option<&str>,
        now: i64,
        orgs: &[String],
    ) -> Result<Vec<Value>, StorageError> {
        self.with("PR watches", |c| {
            query_all(
                c,
                "SELECT r.repo,r.number,r.state,r.dispatched,w.*,
                     (SELECT identifier FROM desktop_missions WHERE issue=w.issue) AS identifier
                 FROM review_tracking w JOIN
                 review_requests r ON r.operation=w.request WHERE (w.request=?1 OR (?1 IS NULL
                 AND w.stopped IS NULL AND r.state='delivered'))
                 AND (?2='[]' OR substr(r.repo,1,instr(r.repo,'/')-1) COLLATE NOCASE IN (SELECT value FROM json_each(?2)))
                 ORDER BY r.id DESC LIMIT 40",
                params![key,json!(orgs).to_string()],
                |r| {
                    let due: i64 = r.get("due")?;
                    let expected = if due == 0 {
                        r.get::<_, Option<i64>>("dispatched")?.unwrap_or(now)
                    } else {
                        due
                    };
                    let phase: String = r.get("phase")?;
                    let stopped: Option<String> = r.get("stopped")?;
                    let state = if let Some(ref stop) = stopped {
                        stop
                    } else if !self.review_followup.get() {
                        "disabled"
                    } else if r.get::<_, String>("state")? != "delivered" {
                        "waiting"
                    } else if now > expected + 300000 {
                        "stalled"
                    } else if phase == "waiting" {
                        "scheduled"
                    } else {
                        &phase
                    };
                    Ok(json!({
                        "repo":r.get::<_,String>("repo")?,
                        "number":r.get::<_,i64>("number")?,
                        "issue":r.get::<_,String>("issue")?,
                        "identifier":r.get::<_,Option<String>>("identifier")?,
                        "request":r.get::<_,String>("request")?,
                        "head":r.get::<_,String>("head")?,
                        "phase":state,
                        "detail":r.get::<_,Option<String>>("detail")?,
                        "attempted":r.get::<_,Option<i64>>("attempted")?,
                        "observed":r.get::<_,Option<i64>>("observed")?,
                        "due":due,
                        "stopped":stopped
                    }))
                },
            )
        })
    }
}

pub(super) fn owned(c: &Connection, repo: &str, number: i64) -> Res<bool> {
    Ok(query_value::<i64>(
        c,
        "SELECT 1 FROM review_requests r JOIN review_tracking w ON
                 r.operation=w.request WHERE r.repo=lower(?) AND r.number=? AND r.state IN
                 ('reserved','unknown','delivered') LIMIT 1",
        params![repo, number],
    )?
    .is_some())
}
pub(super) fn claimed(c: &Connection, e: &OwnerEvent) -> Res<bool> {
    if !matches!(
        e.kind,
        EventKind::Feedback | EventKind::Red | EventKind::Conflict
    ) {
        return Ok(false);
    }
    owned(
        c,
        e.text("repo"),
        e.body["number"].as_i64().unwrap_or_default(),
    )
}
impl Storage {
    pub(crate) fn delegated_event(&self, e: &OwnerEvent) -> Result<bool, StorageError> {
        self.with("event delegation", |c| claimed(c, e))
    }
    fn old_route(&self, ask: &str) -> Result<bool, StorageError> {
        self.with("assigned GitHub event", |c| {
            let Some(e) = query_one(
                c,
                "SELECT e.* FROM source_deliveries d JOIN source_events s ON d.event=s.id JOIN
                 owner_events e ON s.generation=e.id WHERE d.ask=? AND s.source='github'",
                [ask],
                event_row,
            )?
            else {
                return Ok(false);
            };
            claimed(c, &e)
        })
    }
}
