//! A decision links already escalated questions. It conveys no authority to
//! answer them. Membership and revisions are checked in the writer snapshot.
use super::exchange::{Actor, actor, actor_label};
use super::shows::question_seen;
use super::socket::{CallError, CallResult};
use crate::ids::ulid;
use crate::json::{js_stringify, sha256_hex};
use crate::peer::caller::Caller;
use crate::storage::db::board_rows::{Grouping, QuestionInfo};
use crate::storage::db::{
    Decision, DesktopWatch, Member, QuestionFrom, QuestionRecord, QuestionStatus, Registration,
    Storage, StorageError, ThreadState,
};
use crate::time::{iso_string, now_ms};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub(super) const GUIDE: &str = r#"For related owner choices on the same mission, escalate first. Read each open item with `fleet context --question <id>` for its current seen token. Link 2-10 in order with one command: fleet question --group '{"request":"unique-id","title":"Shared rule","members":[{"id":"...","seen":"...","mode":"single","reason":"..."},{"id":"...","seen":"...","mode":"text"}]}'. Use a fresh request id for each new group. Include cost when waiting has a known consequence and comparison per member when useful. For two visual alternatives on a single-choice member, use fleet question --group-file <path> with the same JSON and a renders array on that member, one {"key":"...","png":"..."} per option (base64 static PNG, 300 KiB each). A single question may be grouped only with this pair. Use mode multiple with min/max for checkboxes. Inside this JSON only, write an apostrophe as \u0027, since the shell quotes hold the whole object. Every other flag (`--text`, `--recommend-text`) takes plain text that the owner reads as typed: write the apostrophe itself, as in --recommend-text "It's ready.". When replacing an invalidated group, include its id as replaces from the question's decisions and keep unchanged members. Never group a plan or an authorization."#;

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
    sources: &BTreeMap<String, QuestionInfo>,
    members: impl Iterator<Item = &'a str>,
    watches: &[DesktopWatch],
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

/// The escalated questions and what ranks them, read once.
pub(super) struct Facts {
    questions: Vec<QuestionRecord>,
    groups: BTreeMap<String, Grouping>,
    sources: BTreeMap<String, QuestionInfo>,
    watches: Vec<DesktopWatch>,
}

/// One queue entry: an ordinary question, or a whole group at the place of
/// its first escalated member.
pub(super) struct Entry<'a> {
    pub question: &'a QuestionRecord,
    pub group: Option<&'a Grouping>,
    pub members: Vec<&'a str>,
    pub info: Option<&'a QuestionInfo>,
    pub waiting: Vec<String>,
    pub deadline: Option<i64>,
    pub priority: u8,
    pub reason: &'static str,
}

impl Entry<'_> {
    pub fn id(&self) -> &str {
        self.group.map_or(&self.question.id, |g| &g.id)
    }
}

impl Facts {
    pub fn load(db: &Storage) -> Result<Self, StorageError> {
        Self::of(db, db.escalated_questions()?, true)
    }

    fn of(
        db: &Storage,
        questions: Vec<QuestionRecord>,
        ranked: bool,
    ) -> Result<Self, StorageError> {
        let mut ids: Vec<_> = questions.iter().map(|q| q.id.as_str()).collect();
        let groups = db.memberships(&ids)?;
        if ranked {
            ids.extend(
                groups
                    .values()
                    .flat_map(|g| g.members.iter().map(|(id, _)| id.as_str())),
            );
        }
        let sources = db.question_info(&ids)?;
        let watches = if ranked {
            db.desktop_watches()?
        } else {
            vec![]
        };
        Ok(Self {
            questions,
            groups,
            sources,
            watches,
        })
    }

    /// Every entry in queue order. Groups collapse here, before any cut.
    pub fn ranked(&self, at: i64) -> Vec<Entry<'_>> {
        let mut rows = Vec::new();
        let mut added = HashSet::new();
        for q in &self.questions {
            let group = self.groups.get(&q.id);
            if !added.insert(group.map_or(&q.id, |g| &g.id)) {
                continue;
            }
            let members = group.map_or_else(
                || vec![q.id.as_str()],
                |g| g.members.iter().map(|(id, _)| id.as_str()).collect(),
            );
            let (waiting, deadline) =
                waiting_on(&self.sources, members.iter().copied(), &self.watches);
            let (priority, reason) =
                if deadline.is_some_and(|due| due <= at.saturating_add(3_600_000)) {
                    (0, "deadline")
                } else if !waiting.is_empty() {
                    (1, "blocked")
                } else {
                    (2, "escalated")
                };
            rows.push(Entry {
                question: q,
                group,
                members,
                info: self.sources.get(&q.id),
                waiting,
                deadline,
                priority,
                reason,
            });
        }
        rows.sort_by(|a, b| {
            (a.priority, &a.question.created_at, a.id()).cmp(&(
                b.priority,
                &b.question.created_at,
                b.id(),
            ))
        });
        rows
    }

    /// An individual question as the board shows it.
    fn view(&self, q: &QuestionRecord) -> Value {
        let asker = match &q.from {
            QuestionFrom::Agent(name) => name.clone(),
            QuestionFrom::Thread(id) => self
                .sources
                .get(&q.id)
                .and_then(|s| s.label.clone())
                .unwrap_or_else(|| id.clone()),
        };
        super::board::question_fields(q, asker, self.groups.contains_key(&q.id))
    }

    /// The current `seen` digest of an escalated question.
    pub fn seen(&self, id: &str) -> Option<String> {
        self.escalated(id).map(question_seen)
    }

    fn escalated(&self, id: &str) -> Option<&QuestionRecord> {
        self.questions.iter().find(|q| q.id == id)
    }

    /// Whether the desktop editor opens this entry. These are the membership
    /// rules of `submission::detail`, applied to every member without its images.
    pub fn editable(&self, db: &Storage, entry: &Entry<'_>) -> Result<bool, StorageError> {
        let Some(g) = entry.group else {
            return Ok(eligible(db, entry.question)?.is_some());
        };
        for (id, seen) in &g.members {
            let Some(q) = self.escalated(id) else {
                return Ok(false);
            };
            if eligible(db, q)?.as_ref() != Some(&g.root) || question_seen(q) != *seen {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Collapse before paging, keeping ordinary questions in the same queue.
pub fn index(db: &Storage, at: i64) -> Result<Value, StorageError> {
    Ok(question_views(db, Some(at), 0)?.1)
}

/// The open questions that `threads` asked the owner, by thread, oldest first.
pub(super) fn questions_of(
    db: &Storage,
    threads: &HashSet<&str>,
) -> Result<BTreeMap<String, Vec<Value>>, StorageError> {
    let mut questions = db.escalated_questions()?;
    questions.retain(|q| source(q).is_some_and(|id| threads.contains(id)));
    let facts = Facts::of(db, questions, false)?;
    let mut views = BTreeMap::<String, Vec<Value>>::new();
    for q in &facts.questions {
        if let Some(thread) = source(q) {
            views.entry(thread.into()).or_default().push(facts.view(q));
        }
    }
    Ok(views)
}

/// Topics use individual questions even when the desktop queue collapses a group.
pub(super) fn question_views(
    db: &Storage,
    at: Option<i64>,
    take: usize,
) -> Result<(Value, Value), StorageError> {
    let ranked = at.is_some();
    let read = db.reuse("question facts", format!("{ranked} {take}"), || {
        let mut questions = db.escalated_questions()?;
        let total = questions.len();
        if !ranked {
            questions.truncate(take);
        }
        Ok::<_, StorageError>((total, Facts::of(db, questions, ranked)?))
    })?;
    let (total, facts) = &*read;
    let topics: Vec<_> = facts
        .questions
        .iter()
        .take(take)
        .map(|q| {
            let item = facts.view(q);
            if at.is_none() {
                return item;
            }
            json!({"id":q.id,"from":q.from,"text":item["text"],"asker":item["asker"],
                "options":[],"status":q.status,"createdAt":q.created_at,"escalatedAt":q.escalated_at})
        })
        .collect();
    let rows = at.map_or_else(Vec::new, |at| facts.ranked(at));
    let decisions: Vec<_> = rows
        .iter()
        .take(100)
        .map(|entry| {
            let mut item = facts.view(entry.question);
            item["members"] = json!(entry.members);
            item["actionable"] = json!(entry.info.is_some_and(|s| s.actionable));
            item["priority"] = json!(entry.priority);
            item["priorityReason"] = json!(entry.reason);
            item["deadline"] = json!(entry.deadline);
            if let Some(g) = entry.group {
                item["id"] = json!(g.id);
                item["text"] = json!(g.title);
                item["options"] = json!([]);
                item["recommended"] = Value::Null;
                item["recommendedText"] = Value::Null;
            }
            item
        })
        .collect();
    let omitted = total - topics.len();
    let more = rows.len() - decisions.len();
    Ok((
        json!({"items":topics,"more":omitted}),
        json!({"items":decisions,"more":more}),
    ))
}

mod submission;
pub(super) use submission::open_revision;
pub use submission::{read, submit};
