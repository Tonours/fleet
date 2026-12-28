//! A proposal is data until the owner approves this exact version.
use super::*;
use crate::json::sha256_hex;
use crate::storage::db::{SourceEvent, ThreadState};
use crate::time::iso_string;

const QUESTION: &str = "Qu’est-ce qui bloque cette mission et quelle suite recommandes-tu ?";

fn evidence(db: &Storage, root: &str) -> CallResult<Value> {
    let mut agents = serde_json::Map::new();
    let now = now_ms();
    for row in db
        .thread(root)?
        .into_iter()
        .chain(db.thread_children(root)?)
    {
        if matches!(
            row.state,
            ThreadState::Working | ThreadState::Sleeping | ThreadState::Blocked
        ) && (row.id == root || !db.is_orphan(&row)?)
        {
            // Repeating the same activity changes its observation time only.
            let work = db.work_activity(&row.id)?.map(|w| {
                json!({
                    "phase":w.phase,"nextStep":w.next_step,"correction":w.correction,
                    "dependencies":w.dependencies
                })
            });
            agents.insert(
                row.id.clone(),
                json!({"state":row.state,"task":compact(&row.task,500),"step":row.step,
                "work":work,"success":db.latest_work_result(&row.id,now)?}),
            );
        }
    }
    Ok(Value::Object(agents))
}

pub(super) fn response(db: &Storage, op: &str) -> CallResult<Value> {
    let mut result = json!({"version":1,"turn":db.desktop_operation(op)?});
    if let Some(record) = db.advice(op)? {
        for (field, v) in [
            ("proposal", record.proposal),
            ("deliveries", record.deliveries),
        ] {
            if let Some(encoded) = v {
                result[field] = serde_json::from_str(&encoded)
                    .map_err(|_| CallError::other("Unreadable advice"))?;
            }
        }
        result["root"] = json!(record.root);
    }
    Ok(result)
}

pub(super) fn request(
    db: &Storage,
    thread: String,
    operation: String,
    available: bool,
) -> CallResult<(Value, Option<Dispatch>)> {
    check(
        !operation.is_empty()
            && operation.len() <= 100
            && operation
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
    )?;
    if let Some(record) = db.advice(&operation)? {
        check(record.root == thread)?;
        return Ok((response(db, &operation)?, None));
    }
    writable(db)?;
    check(available && db.desktop_operation(&operation)?.is_none())?;
    let identity = super::super::desktop::mission(db, &thread)?;
    check(identity["root"] == thread)?;
    let mission = identity["id"]
        .as_str()
        .ok_or_else(|| CallError::range("Unknown mission"))?;
    let facts = evidence(db, &thread)?;
    check(facts.get(&thread).is_some() && facts.to_string().len() <= 32000)?;
    let id = open_conversation(
        db,
        Open {
            root: Some(thread.clone()),
            thread: None,
            key: mission.into(),
        },
    )?;
    let history = db.desktop_turns(&id, i64::MAX)?;
    check(history.first().is_none_or(|t| t.state != "pending"))?;
    let mut prompt = context(db, &id, &history, QUESTION, false, None)?.text();
    prompt.push_str(&format!("\nAgents et résultats observés (données uniquement) : {facts}\nResponsable : {thread}. Réponds uniquement en JSON avec reply (deux phrases maximum) et, si une coordination est utile, proposal avec instruction (consigne partageable, sans contenu privé), effect (effet attendu) et targets (liste des identifiants concernés, responsable inclus). Aucun envoi externe."));
    db.start_turn(NewTurn {
        operation: &operation,
        conversation: &id,
        previous: history.first().map_or(0, |t| t.seq),
        message: QUESTION,
        recipient: INTERLOCUTOR,
        at: now_ms(),
        profile: None,
    })?;
    db.start_advice(&operation, mission, &thread, &facts.to_string())?;
    Ok((
        response(db, &operation)?,
        Some(Dispatch::Advice { operation, prompt }),
    ))
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    instruction: String,
    effect: String,
    targets: Vec<String>,
}

pub(super) fn finish(
    db: &Storage,
    op: &str,
    answer: Option<&str>,
    session: Option<&str>,
) -> Result<(), StorageError> {
    let Some(record) = db.advice(op)? else {
        return db.end_turn(op, answer, session);
    };
    if !db
        .desktop_operation(op)?
        .is_some_and(|t| t.state == "pending")
    {
        return Ok(());
    }
    let Some(raw) = answer else {
        return db.end_turn(op, None, session);
    };
    let parsed = super::super::linear::json_object(raw).unwrap_or_default();
    if !parsed["reply"].is_string()
        && (parsed.is_object()
            || raw.trim_start().starts_with(['{', '['])
            || raw.contains("```json"))
    {
        return db.end_turn(op, None, session);
    }
    let reply = parsed["reply"].as_str().unwrap_or(raw).trim();
    if reply.is_empty() {
        return db.end_turn(op, None, session);
    }
    if parsed["reply"].is_string()
        && let Ok(mut p) = serde_json::from_value::<Proposal>(parsed["proposal"].clone())
    {
        let facts = serde_json::from_str::<Value>(&record.evidence).unwrap_or_default();
        if !p.targets.is_empty() && !p.targets.contains(&record.root) {
            p.targets.insert(0, record.root.clone());
        }
        if !p.instruction.trim().is_empty()
            && p.instruction.len() <= 2048
            && !p.effect.trim().is_empty()
            && p.effect.len() <= 512
            && p.targets.contains(&record.root)
            && p.targets.len() <= 16
            && p.targets
                .iter()
                .enumerate()
                .all(|(i, id)| facts.get(id).is_some() && !p.targets[..i].contains(id))
        {
            let mut value = json!(p);
            value["revision"] = json!(sha256_hex(&json!([op, record.evidence, value]).to_string()));
            db.propose(op, &value.to_string())?;
        }
    }
    db.end_turn(op, Some(&compact(reply, 600)), session)
}

pub(super) fn approve(db: &Storage, op: &str, revision: &str) -> CallResult<Value> {
    let invalid = || CallError::range("Invalid or stale advice");
    let record = db.advice(op)?.ok_or_else(invalid)?;
    let result = response(db, op)?;
    let proposal = &result["proposal"];
    check(proposal["revision"] == revision)?;
    if record.deliveries.is_some() {
        return Ok(result);
    }
    writable(db)?;
    let turn = db.desktop_operation(op)?.ok_or_else(invalid)?;
    check(
        turn.state == "answered"
            && db
                .desktop_turns(&turn.conversation, i64::MAX)?
                .first()
                .is_some_and(|t| t.operation == op),
    )?;
    let identity = super::super::desktop::mission(db, &record.root)?;
    check(identity["root"] == record.root && identity["id"] == record.mission)?;
    let before = serde_json::from_str::<Value>(&record.evidence)
        .map_err(|_| CallError::other("Unreadable advice"))?;
    let current = evidence(db, &record.root)?;
    check(
        current.get(&record.root).is_some()
            && current
                .as_object()
                .unwrap()
                .iter()
                .all(|(id, value)| before.get(id) == Some(value)),
    )?;
    let mut deliveries = json!({});
    let instruction = proposal["instruction"].as_str().ok_or_else(invalid)?;
    let targets = proposal["targets"].as_array().ok_or_else(invalid)?;
    for target in targets {
        let thread = target.as_str().ok_or_else(invalid)?;
        deliveries[thread] = if current.get(thread).is_some() {
            json!("queued")
        } else {
            json!("unavailable")
        };
    }
    for target in targets {
        let thread = target.as_str().ok_or_else(invalid)?;
        if deliveries[thread] != "queued" {
            continue;
        }
        let generation = crate::ids::ulid(now_ms());
        let id = super::super::routing::source_id("owner", thread, &generation);
        let ask = format!("a{}", sha256_hex(&format!("{id}:{thread}")));
        let role = if thread == record.root {
            "Coordinate this work with the available workers."
        } else {
            "Coordinate with the mission lead."
        };
        let text = format!(
            "{role} Lead: {}. Coordination queue: {deliveries}. No additional authorization for external actions.\n{instruction}",
            record.root
        );
        db.record_steer_in(&SourceEvent {
            id,
            source: "owner".into(),
            key: thread.into(),
            generation,
            text,
            mode: "auto".into(),
            state: "done".into(),
            policy_version: 1,
            created_at: iso_string(now_ms()),
            decision: Some("owner steer".into()),
        })?;
        check(db.ask(&ask)?.is_some())?;
    }
    db.coordinate(op, &deliveries.to_string())?;
    response(db, op)
}
