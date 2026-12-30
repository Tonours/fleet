use super::*;
use crate::daemon::orders::amendments;
use crate::storage::db::QuestionAnswer;
use serde::Serialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    epoch: String,
    id: Option<String>,
    operation: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    epoch: String,
    id: String,
    revision: String,
    operation: String,
    answers: Vec<Answer>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    id: String,
    keys: Vec<String>,
    text: Option<String>,
}

struct Detail {
    view: Value,
    rows: Vec<(Member, QuestionRecord)>,
}

fn detail(db: &Storage, id: &str) -> CallResult<Detail> {
    let mut previous = None;
    let mut successor = None;
    let mut active = true;
    let mut scope = None;
    let (title, cost, members) = if let Some(g) = db.decision(id)? {
        active = g.active;
        scope = Some(g.root);
        previous = g.definition.replaces;
        successor = db.successor(id)?;
        (g.definition.title, g.definition.cost, g.definition.members)
    } else {
        let Some(q) = db.question(id)? else {
            return Ok(Detail {
                view: json!({"version":1,"id":id,"state":"conflict","questions":[]}),
                rows: vec![],
            });
        };
        // Reopening the same digest clears escalation. An old editor must
        // still see a conflict, even if another actor settled the new opening.
        if (q.escalated_at.is_none() && q.opened == 0)
            || source(&q).is_none()
            || db.is_plan_question(id)?
            || db.question_chain(id)?.as_deref() != source(&q)
        {
            return Err(invalid());
        }
        if let Some(g) = db.membership(id)? {
            if g.active {
                active = false;
                successor = Some(g.id);
            } else {
                previous = Some(g.id);
            }
        }
        let m = Member {
            id: id.into(),
            seen: question_seen(&q),
            mode: if q.options.is_empty() {
                "text"
            } else {
                "single"
            }
            .into(),
            min: None,
            max: None,
            reason: None,
            comparison: None,
            renders: None,
        };
        ("Décision".to_string(), None, vec![m])
    };
    let mut questions = Vec::new();
    let mut rows = Vec::new();
    for m in members {
        let Some(q) = db.question(&m.id)? else {
            active = false;
            questions.push(json!({"id":m.id,"status":"missing"}));
            continue;
        };
        let mission = eligible(db, &q)?;
        let seen = question_seen(&q);
        active &= mission.is_some() && (scope.is_none() || scope == mission) && m.seen == seen;
        let mut item = json!({"id":q.id,"canReview":mission.is_some(),"seen":seen,"opened":q.opened,"status":q.status,"asker":db.asker_label(&q.from)?,
            "thread":source(&q),"project":q.project,"text":q.escalation.as_ref().unwrap_or(&q.text),"options":q.options,
            "recommended":q.recommended,"recommendedText":q.recommended_text,"answer":q.answer,"by":q.answered_by,
            "mode":m.mode,"min":m.min,"max":m.max,"reason":m.reason,"comparison":m.comparison});
        if let Some(pair) = &m.renders {
            item["renders"] = json!(pair.each_ref().map(|r| json!({
                "key":r.key,"png":r.png,"digest":sha256_hex(&r.png)
            })));
        }
        questions.push(item);
        rows.push((m, q));
    }
    let mut view = json!({"version":1,"id":id,"state":if active{"open"}else{"conflict"},"title":title,"cost":cost,"questions":questions,"replaces":previous,"successor":successor});
    // Only explicit predecessors are eligible for local draft recovery.
    let mut ancestors = Vec::new();
    let mut prior = previous;
    while let Some(id) = prior {
        prior = db.decision(&id)?.and_then(|g| g.definition.replaces);
        ancestors.push(id);
        if ancestors.len() == 10 {
            break;
        }
    }
    view["ancestors"] = json!(ancestors);
    if active {
        let ids: Vec<_> = rows.iter().map(|(m, _)| m.id.as_str()).collect();
        let (waiting, deadline) = waiting_on(
            &db.question_info(&ids)?,
            ids.into_iter(),
            &db.desktop_watches()?,
        );
        view["waiting"] = json!(waiting);
        view["deadline"] = json!(deadline);
    } else {
        view = conflict(view);
    }
    view["revision"] = json!(sha256_hex(&js_stringify(&view)));
    Ok(Detail { view, rows })
}

// A conflict can include superseded questions. Keep only the keys and
// digests needed to reconcile a draft, even when only the revision changed.
fn conflict(mut view: Value) -> Value {
    view["state"] = json!("conflict");
    if let Some(items) = view.get_mut("questions").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(pair) = item.get_mut("renders").and_then(Value::as_array_mut) {
                for render in pair {
                    if let Some(fields) = render.as_object_mut() {
                        fields.remove("png");
                    }
                }
            }
        }
    }
    view
}

/// The revision the editor shows for this decision, when it is still open.
pub(in crate::daemon) fn open_revision(db: &Storage, id: &str) -> CallResult<Option<String>> {
    let view = detail(db, id)?.view;
    Ok((view["state"] == "open")
        .then(|| view["revision"].as_str().map(str::to_owned))
        .flatten())
}

pub fn read(db: &Storage, input: Option<Value>) -> CallResult<Value> {
    let req: Read = serde_json::from_value(input.unwrap_or_default()).map_err(|_| invalid())?;
    db.read_snapshot(|| {
        if db.journal_epoch()? != req.epoch {
            return Err(invalid());
        }
        match (req.id, req.operation) {
            (Some(id), None) => Ok(detail(db, &id)?.view),
            (None, Some(op)) => Ok(db.receipt(&op)?.map_or_else(
                || json!({"version":1,"state":"absent","operation":op}),
                |(_, receipt)| receipt,
            )),
            _ => Err(invalid()),
        }
    })
}

fn render(
    m: &Member,
    q: &QuestionRecord,
    a: &Answer,
    at: &str,
) -> CallResult<(QuestionAnswer, String)> {
    if a.id != q.id || a.text.as_deref().is_some_and(|s| !bounded(s, 4096)) {
        return Err(invalid());
    }
    let mut keys = HashSet::new();
    let mut lines = Vec::new();
    for key in &a.keys {
        let Some(o) = q.options.iter().find(|o| o.key == *key) else {
            return Err(invalid());
        };
        if !keys.insert(key) {
            return Err(invalid());
        }
        lines.push(format!("[{}] {}", o.key, o.label));
    }
    let multi = m.mode == "multiple";
    if multi {
        if !(m.min.ok_or_else(invalid)?..=m.max.ok_or_else(invalid)?).contains(&keys.len()) {
            return Err(invalid());
        }
    } else if keys.len() > 1 || (m.mode == "text" && !keys.is_empty()) {
        return Err(invalid());
    }
    if let Some(note) = &a.text {
        lines.push(note.clone())
    }
    let rendered = lines.join("\n");
    let key = if multi { None } else { a.keys.first().cloned() };
    let text = if multi {
        Some(rendered.clone())
    } else {
        a.text.clone()
    };
    super::super::asks::check_answer(q, "desktop-answer", key.as_deref(), text.as_deref())?;
    Ok((
        QuestionAnswer {
            key,
            text,
            at: at.into(),
        },
        rendered,
    ))
}

#[derive(Default)]
struct Delivery {
    ids: Vec<String>,
    payload: String,
}

const CHANGED: &str = "decision changed during commit";

/// Only fresh commits invoke the same post-commit hook as a legacy answer.
/// The sweep also finds every outstanding delivery after a crash.
pub fn submit(
    db: &Storage,
    input: Option<Value>,
    after: impl Fn(&str, &QuestionRecord) -> CallResult<()>,
) -> CallResult<Value> {
    let req: Submit = serde_json::from_value(input.unwrap_or_default()).map_err(|_| invalid())?;
    if !bounded(&req.operation, 100)
        || !bounded(&req.id, 128)
        || !(1..=10).contains(&req.answers.len())
    {
        return Err(invalid());
    }
    let digest = sha256_hex(&js_stringify(&json!(req)));
    let mut hooks = Vec::new();
    let result = db.snapshot(true, || {
        if req.epoch != db.journal_epoch()? {
            return Err(invalid());
        }
        if let Some((saved, receipt)) = db.receipt(&req.operation)? {
            return if saved == digest {
                Ok(receipt)
            } else {
                Err(invalid())
            };
        }
        if db.paused()? {
            return Err(CallError::range("fleet paused"));
        }
        let Detail { view, rows } = detail(db, &req.id)?;
        if view["state"] != "open" || view["revision"] != req.revision {
            return Ok(conflict(view));
        }
        if rows.len() != req.answers.len() {
            return Err(invalid());
        }
        let at = iso_string(now_ms());
        let mut deliveries = BTreeMap::<String, Delivery>::new();
        let mut writes = Vec::new();
        for ((m, q), a) in rows.iter().zip(&req.answers) {
            let (answer, text) = render(m, q, a, &at)?;
            let t = source(q).ok_or_else(invalid)?;
            let batch = deliveries.entry(t.into()).or_default();
            add_line(&mut batch.payload, &q.id, &text)?;
            batch.ids.push(q.id.clone());
            writes.push((&q.id, answer));
        }
        for (id, answer) in writes {
            if !db.answer_member(id, &answer)? {
                return Err(CallError::other(CHANGED));
            }
        }
        for (_, q) in &rows {
            amendments::fits(db, &q.id).map_err(CallError::range)?;
        }
        db.record_receipt(&req.operation, &digest, &req.id, &json!(req.answers), &at)?;
        for (thread, batch) in deliveries {
            db.enqueue_answers(&req.operation, &thread, &batch.ids, &batch.payload)?;
            hooks.push((thread, db.question(&batch.ids[0])?.ok_or_else(invalid)?));
        }
        Ok(db.receipt(&req.operation)?.ok_or_else(invalid)?.1)
    });
    let receipt = match result {
        Err(CallError::Other(s)) if s == CHANGED => {
            return db.read_snapshot(|| Ok(conflict(detail(db, &req.id)?.view)));
        }
        other => other?,
    };
    for (thread, q) in hooks {
        after(&thread, &q)?;
    }
    Ok(receipt)
}
