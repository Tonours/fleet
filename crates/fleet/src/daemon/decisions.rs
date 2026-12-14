//! A decision links already escalated questions. It conveys no authority to
//! answer them. Membership and revisions are checked in the writer snapshot.
use super::exchange::{Actor, actor, actor_label};
use super::shows::question_seen;
use super::socket::{CallError, CallResult};
use crate::ids::ulid;
use crate::json::{js_stringify, sha256_hex};
use crate::peer::caller::Caller;
use crate::storage::db::{
    Decision, Member, QuestionFrom, QuestionRecord, QuestionStatus, Registration, Storage,
    StorageError, ThreadState,
};
use crate::time::{iso_string, now_ms};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub(super) const GUIDE: &str = r#"For related owner choices on the same mission, escalate first. Read each open item with `fleet context --question <id>` for its current seen token. Link 2-10 in order with one command: fleet question --group '{"request":"unique-id","title":"Shared rule","members":[{"id":"...","seen":"...","mode":"single","reason":"..."},{"id":"...","seen":"...","mode":"text"}]}'. Use a fresh request id for each new group. Include cost when waiting has a known consequence and comparison per member when useful. For two visual alternatives on a single-choice member, use fleet question --group-file <path> with the same JSON and a renders array on that member, one {"key":"...","png":"..."} per option (base64 static PNG, 300 KiB each). A single question may be grouped only with this pair. Use mode multiple with min/max for checkboxes. Escape apostrophes as \u0027. When replacing an invalidated group, include its id as replaces from the question's decisions and keep unchanged members. Never group a plan or an authorization."#;

fn bounded(s: &str, n: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= n && !s.contains('\0')
}
fn invalid() -> CallError {
    CallError::range("invalid decision or ineligible question")
}

fn source(q: &QuestionRecord) -> Option<&str> {
    match &q.from {
        QuestionFrom::Thread(id) => Some(id),
        _ => None,
    }
}

fn root(db: &Storage, q: &QuestionRecord) -> Result<Option<String>, StorageError> {
    let Some(id) = source(q) else { return Ok(None) };
    let Some(t) = db.thread(id)? else {
        return Ok(None);
    };
    if matches!(t.state, ThreadState::Failed | ThreadState::Resolved)
        || db.is_plan_question(&q.id)?
        || db.question_chain(&q.id)?.as_deref() != Some(id)
    {
        return Ok(None);
    }
    Ok(Some(if db.has_open_coordinator(&t)? {
        t.parent.unwrap_or(t.id)
    } else {
        t.id
    }))
}

fn eligible(db: &Storage, q: &QuestionRecord) -> Result<Option<String>, StorageError> {
    if q.status != QuestionStatus::Open || q.escalated_at.is_none() {
        return Ok(None);
    }
    root(db, q)
}

fn summary(db: &Storage, g: &Decision) -> Result<Value, StorageError> {
    let mut members = vec![];
    for m in &g.definition.members {
        members.push(json!({"id":m.id,"status":db.question(&m.id)?.map(|q|q.status.to_string()).unwrap_or_else(||"missing".into())}));
    }
    Ok(json!({"id":g.id,"state":if g.active{"open"}else{"closed"},"members":members}))
}

// Send the grouping instructions when they apply. The session handoff has a fixed memory budget.
pub(super) fn annotate(
    db: &Storage,
    q: &QuestionRecord,
    view: &mut Value,
) -> Result<(), StorageError> {
    if eligible(db, q)?.is_some() {
        view["grouping"] = json!(GUIDE);
    }
    view["seen"] = json!(question_seen(q));
    view["decisions"] = json!(context(db, q)?);
    Ok(())
}

pub(super) fn context(db: &Storage, q: &QuestionRecord) -> Result<Vec<Value>, StorageError> {
    let last = db.membership(&q.id)?;
    let mut groups = Vec::new();
    if let Some(g) = &last {
        groups.push(summary(db, g)?);
    }
    if let Some(root) = root(db, q)? {
        for g in db.predecessors(&root)? {
            if last.as_ref().is_none_or(|old| g.id != old.id) && db.successor(&g.id)?.is_none() {
                groups.push(summary(db, &g)?);
            }
        }
    }
    Ok(groups)
}

fn add_line(payload: &mut String, id: &str, text: &str) -> CallResult<()> {
    if payload.is_empty() {
        payload.push_str(
            "Fleet: owner answers. Read each question with fleet context --question <id>.\n",
        );
    }
    payload.push_str(&format!("{id}: {text}\n"));
    if payload.len() > 30 * 1024
        || payload.encode_utf16().count() > 7800
        || text.chars().count() > 4096
    {
        return Err(CallError::range("answers too long for one delivery"));
    }
    Ok(())
}

fn minimum(q: &QuestionRecord, m: &Member) -> CallResult<String> {
    if m.reason.as_ref().is_some_and(|s| !bounded(s, 500))
        || m.comparison.as_ref().is_some_and(|s| !bounded(s, 2000))
    {
        return Err(invalid());
    }
    if m.mode == "multiple" {
        let (Some(min), Some(max)) = (m.min, m.max) else {
            return Err(invalid());
        };
        if min == 0 || min > max || max > q.options.len() {
            return Err(invalid());
        }
        let mut choices: Vec<_> = q
            .options
            .iter()
            .map(|o| format!("[{}] {}", o.key, o.label))
            .collect();
        choices.sort_by_key(|s| s.encode_utf16().count());
        return Ok(choices[..min].join("\n"));
    }
    if m.min.is_some()
        || m.max.is_some()
        || !matches!(
            (m.mode.as_str(), q.options.is_empty()),
            ("single", false) | ("text", true)
        )
    {
        return Err(invalid());
    }
    // A single-choice item also accepts an explicit free-text alternative.
    Ok("x".into())
}

pub fn register(db: &Storage, caller: &Caller, input: Option<Value>) -> CallResult<Value> {
    let d: Registration =
        serde_json::from_value(input.unwrap_or_default()).map_err(|_| invalid())?;
    let visual = d.members.iter().filter(|m| m.renders.is_some()).count();
    if (!(2..=10).contains(&d.members.len()) && !(d.members.len() == 1 && visual == 1))
        || visual > 1
        || !bounded(&d.request, 128)
        || !bounded(&d.title, 200)
        || d.cost.as_ref().is_some_and(|s| !bounded(s, 500))
        || d.replaces.as_ref().is_some_and(|s| !bounded(s, 128))
    {
        return Err(invalid());
    }
    db.snapshot(true, || {
        let who = actor(db, caller, "group-questions", "can group questions")?;
        if matches!(who, Actor::Specialist { .. }) {
            return Err(CallError::refused("cannot group these questions"));
        }
        let actor = actor_label(&who);
        let digest = sha256_hex(&js_stringify(&json!(d)));
        if let Some((id, saved)) = db.registration(&actor, &d.request)? {
            if saved != digest {
                return Err(CallError::range(
                    "group request id already used with different content",
                ));
            }
            let state = if db.decision(&id)?.is_some_and(|g| g.active) {
                "open"
            } else {
                "closed"
            };
            return Ok(json!({"id":id, "state":state}));
        }
        if db.paused()? {
            return Err(CallError::range("fleet paused"));
        }
        let mut ids = HashSet::new();
        let mut threads = Vec::new();
        let mut payloads = BTreeMap::new();
        let mut mission = None;
        for m in &d.members {
            if !ids.insert(&m.id)
                || !bounded(&m.id, 128)
                || db.membership(&m.id)?.is_some_and(|g| g.active)
            {
                return Err(invalid());
            }
            let q = db.question(&m.id)?.ok_or_else(invalid)?;
            let root = eligible(db, &q)?.ok_or_else(invalid)?;
            if matches!(&who,Actor::Coordinator{thread,..} if *thread != root) {
                return Err(CallError::refused("outside this coordinator's mission"));
            }
            if question_seen(&q) != m.seen || mission.get_or_insert(root.clone()) != &root {
                return Err(invalid());
            }
            if let Some(pair) = &m.renders {
                if m.mode != "single" || q.options.len() != 2 || pair[0].key == pair[1].key {
                    return Err(invalid());
                }
                for render in pair {
                    if !q.options.iter().any(|o| o.key == render.key) {
                        return Err(invalid());
                    }
                    super::proofs::decode_png(&render.png).map_err(|_| invalid())?;
                }
            }
            let thread = source(&q).ok_or_else(invalid)?.to_owned();
            add_line(
                payloads.entry(thread.clone()).or_default(),
                &q.id,
                &minimum(&q, m)?,
            )?;
            threads.push(thread);
        }
        let root = mission.ok_or_else(invalid)?;
        if let Some(old) = &d.replaces {
            let g = db.decision(old)?.ok_or_else(invalid)?;
            if g.active
                || g.root != root
                || db.successor(old)?.is_some()
                || !g
                    .definition
                    .members
                    .iter()
                    .any(|a| d.members.iter().any(|b| a.id == b.id && a.seen == b.seen))
            {
                return Err(invalid());
            }
        }
        let g = Decision {
            id: format!("group:{}", ulid(now_ms())),
            root,
            active: true,
            definition: d,
        };
        db.insert_group(&g, &actor, &digest, &threads)?;
        Ok(json!({"id":g.id,"state":"open"}))
    })
}

// The revision includes the facts, not the clock-dependent urgency band.
fn waiting_on<'a>(
    sources: &BTreeMap<String, crate::storage::db::board_rows::QuestionInfo>,
    members: impl Iterator<Item = &'a str>,
    watches: &[crate::storage::db::DesktopWatch],
) -> (Vec<String>, Option<i64>) {
    let mut waiting = Vec::new();
    let mut deadline = None;
    for member in members {
        if let Some(info) = sources.get(member)
            && let Some(t) = info.blocked.as_deref()
        {
            if !waiting.iter().any(|id| id == t) {
                waiting.push(t.to_owned());
            }
            deadline = watches
                .iter()
                .filter(|w| {
                    (w.thread == t || info.coordinator.as_deref() == Some(w.thread.as_str()))
                        && w.state == "active"
                        && w.source.is_some()
                        && w.action.is_some()
                })
                .filter_map(|w| w.deadline)
                .chain(deadline)
                .min();
        }
    }
    (waiting, deadline)
}

/// Collapse before paging, keeping ordinary questions in the same queue.
pub fn index(db: &Storage, at: i64) -> Result<Value, StorageError> {
    Ok(question_views(db, Some(at), 0)?.1)
}

/// Topics use individual questions even when the desktop queue collapses a group.
pub(super) fn question_views(
    db: &Storage,
    at: Option<i64>,
    take: usize,
) -> Result<(Value, Value), StorageError> {
    let mut questions = db.escalated_questions()?;
    let total = questions.len();
    if at.is_none() {
        questions.truncate(take);
    }
    let mut ids: Vec<_> = questions.iter().map(|q| q.id.as_str()).collect();
    let groups = db.memberships(&ids)?;
    if at.is_some() {
        ids.extend(
            groups
                .values()
                .filter(|g| g.active)
                .flat_map(|g| g.definition.members.iter().map(|m| m.id.as_str())),
        );
    }
    let sources = db.question_info(&ids)?;
    let watches = if at.is_some() {
        db.desktop_watches()?
    } else {
        vec![]
    };
    let mut topics = Vec::new();
    let mut rows = Vec::new();
    let mut added = HashSet::new();
    for q in &questions {
        let group = groups.get(&q.id).filter(|g| g.active);
        let info = sources.get(&q.id);
        let asker = match &q.from {
            QuestionFrom::Agent(name) => name.clone(),
            QuestionFrom::Thread(id) => info
                .and_then(|s| s.label.clone())
                .unwrap_or_else(|| id.clone()),
        };
        let mut item = super::board::question_fields(q, asker, group.is_some());
        if topics.len() < take {
            if at.is_none() {
                topics.push(item);
                continue;
            }
            topics.push(json!({"id":q.id,"from":q.from,"text":item["text"],"asker":item["asker"],
                "options":[],"status":q.status,"createdAt":q.created_at,"escalatedAt":q.escalated_at}));
        }
        let Some(at) = at else { continue };
        let id = group.as_ref().map_or(&q.id, |g| &g.id);
        if !added.insert(id.clone()) {
            continue;
        }
        let members = match &group {
            Some(g) => g
                .definition
                .members
                .iter()
                .map(|m| m.id.clone())
                .collect::<Vec<_>>(),
            None => vec![q.id.clone()],
        };
        let (waiting, deadline) =
            waiting_on(&sources, members.iter().map(String::as_str), &watches);
        let (priority, reason) = if deadline.is_some_and(|due| due <= at.saturating_add(3_600_000))
        {
            (0, "deadline")
        } else if !waiting.is_empty() {
            (1, "blocked")
        } else {
            (2, "escalated")
        };
        item["members"] = json!(members);
        item["actionable"] = json!(info.is_some_and(|s| s.actionable));
        item["priority"] = json!(priority);
        item["priorityReason"] = json!(reason);
        item["deadline"] = json!(deadline);
        if let Some(g) = &group {
            item["id"] = json!(g.id);
            item["text"] = json!(g.definition.title);
            item["options"] = json!([]);
            item["recommended"] = Value::Null;
            item["recommendedText"] = Value::Null;
        }
        rows.push(((priority, q.created_at.clone(), id.clone()), item));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let more = rows.len().saturating_sub(100);
    let omitted = total - topics.len();
    Ok((
        json!({"items":topics,"more":omitted}),
        json!({"items":rows.into_iter().take(100).map(|(_,q)|q).collect::<Vec<_>>(),"more":more}),
    ))
}

mod submission;
pub use submission::{read, submit};
